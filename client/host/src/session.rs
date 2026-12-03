//! "Share my activity" on the guest's own path (`presence.set-activity-sharing`).
//!
//! The guest keeps the user's boolean settings in its session entity. Its
//! settings screen changes one with a small function that takes `cx` (gpui's
//! `&mut App`), the session's `&Entity`, the value and the setting's kind,
//! and updates the session with a closure that applies the change and queues
//! the save. That function is the anchor [`SET_BOOL`]. Each of the guest's
//! session updates goes through the update function it calls, so rekindle
//! hooks that function. On `x86_64` the setter calls it through a GOT slot,
//! which rekindle swaps. On AArch64 the setter calls it directly (`bl`),
//! and rekindle detours its entry. A change the plugin asks for waits until
//! the guest's thread next comes through the update, and is then made with
//! that call's `cx` and entity, before the guest's own update runs. Nothing
//! is kept from one call to the next.
//!
//! The kind is the setting's index in the guest's table of setting names,
//! found by name (`status.show_current_game`) in the mapped library.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The anchor of the guest's function that changes one boolean setting.
pub const SET_BOOL: &str = "session_set_bool";
/// The setting "Share my activity" changes, by its name in the guest.
const SHOW_CURRENT_GAME: &[u8] = b"status.show_current_game";
/// The longest setting table [`kind_of`] walks back over.
const MAX_KINDS: usize = 1024;

/// The setter the anchor found.
static SETTER: AtomicUsize = AtomicUsize::new(0);
/// The session update the swapped slot held.
static UPDATE: AtomicUsize = AtomicUsize::new(0);
/// `status.show_current_game`'s kind.
static KIND: AtomicUsize = AtomicUsize::new(usize::MAX);
/// A change waiting for the guest's thread.
static PENDING: Mutex<Option<bool>> = Mutex::new(None);

thread_local! {
    /// Set while rekindle's own change runs, whose update comes through the
    /// hook too.
    static SETTING: Cell<bool> = const { Cell::new(false) };
}

type UpdateFn = unsafe extern "C" fn(usize, usize, usize, usize, usize) -> usize;
type SetFn = unsafe extern "C" fn(usize, usize, u64, u64, usize) -> usize;

/// A `core::panic::Location` for the setter's caller argument, which the
/// guest reads only if the session is already being updated.
#[repr(C)]
struct Location {
    file: *const u8,
    len: usize,
    line: u32,
    col: u32,
}
// SAFETY: points at a static string.
unsafe impl Sync for Location {}
static HERE: Location = Location {
    file: b"rekindle".as_ptr(),
    len: 8,
    line: 1,
    col: 1,
};

/// A detour of the function at `target` to `hook`, returning what calls the
/// original. The platform's own, where it has one.
pub type Detour = fn(target: usize, hook: usize) -> anyhow::Result<usize>;

/// Hook the session update and find the setting's kind. `setter` is the
/// live address [`SET_BOOL`] resolved to, `image` the library's mapped
/// segments, `detour` what hooks the update where the setter calls it
/// directly.
pub fn install(setter: usize, image: &[Segment], detour: Detour) -> anyhow::Result<usize> {
    // `x86_64` swaps a slot instead.
    #[cfg(target_arch = "x86_64")]
    let _ = detour;
    let kind = kind_of(image, SHOW_CURRENT_GAME)
        .ok_or_else(|| anyhow::anyhow!("no setting named status.show_current_game"))?;
    let original = match update_call(setter)? {
        #[cfg(target_arch = "x86_64")]
        Update::Slot(slot) => {
            // SAFETY: `update_call` read the slot's address from the
            // setter's own `call [rip+disp]`: a mapped, aligned GOT entry.
            let original = unsafe { std::ptr::read_volatile(slot as *const usize) };
            if !image.iter().any(|s| s.exec && s.contains(original)) {
                anyhow::bail!("the session update slot at {slot:#x} holds {original:#x}, not code");
            }
            // The guest calls the original through the slot until the swap
            // is live, so it is stored first.
            UPDATE.store(original, Ordering::SeqCst);
            // SAFETY: the slot holds the session update, whose ABI
            // `hooked_update` has. The swap stays for the life of the process.
            let swap = unsafe {
                rekindle_hook::SlotSwap::install(slot, hooked_update as *const () as usize)?
            };
            std::mem::forget(swap);
            original
        }
        #[cfg(target_arch = "aarch64")]
        Update::Call(target) => {
            if !image.iter().any(|s| s.exec && s.contains(target)) {
                anyhow::bail!("the setter calls {target:#x}, outside the library's code");
            }
            let original = detour(target, hooked_update as *const () as usize)?;
            UPDATE.store(original, Ordering::SeqCst);
            original
        }
    };
    if original == 0 {
        anyhow::bail!("the session update's detour gave no original");
    }
    SETTER.store(setter, Ordering::SeqCst);
    KIND.store(kind, Ordering::SeqCst);
    Ok(kind)
}

/// Where the setter's call to the session update goes.
enum Update {
    /// Through this GOT slot.
    #[cfg(target_arch = "x86_64")]
    Slot(usize),
    /// Directly to this function.
    #[cfg(target_arch = "aarch64")]
    Call(usize),
}

/// The GOT slot the setter calls the session update through: the first
/// `call [rip+disp32]` after the `lea rcx, [rip+disp32]` that loads its
/// closure's vtable.
#[cfg(target_arch = "x86_64")]
fn update_call(setter: usize) -> anyhow::Result<Update> {
    // SAFETY: the anchor matched at least this many bytes of code here.
    let code = unsafe { std::slice::from_raw_parts(setter as *const u8, 64) };
    let lea = code
        .windows(3)
        .position(|w| w == [0x48, 0x8d, 0x0d])
        .ok_or_else(|| anyhow::anyhow!("no closure vtable load in the setter"))?;
    let at = lea + 7;
    if code.get(at..at + 2) != Some(&[0xff, 0x15]) {
        anyhow::bail!("no call through a slot after the closure's vtable");
    }
    let disp = i32::from_le_bytes(code[at + 2..at + 6].try_into()?);
    Ok(Update::Slot(
        (setter + at + 6).wrapping_add_signed(disp as isize),
    ))
}

/// The function the setter calls the session update as: the first `bl`
/// after the `add x3, x3, #imm` that completes its closure's vtable.
#[cfg(target_arch = "aarch64")]
fn update_call(setter: usize) -> anyhow::Result<Update> {
    // SAFETY: the anchor matched at least this many bytes of code here.
    let code = unsafe { std::slice::from_raw_parts(setter as *const u8, 80) };
    let insns: Vec<u32> = code
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        .collect();
    let vtable = insns
        .iter()
        .position(|&i| i & 0xffc0_03ff == 0x9100_0063)
        .ok_or_else(|| anyhow::anyhow!("no closure vtable load in the setter"))?;
    let bl = (vtable + 1..insns.len())
        .take(4)
        .find(|&k| insns[k] & 0xfc00_0000 == 0x9400_0000)
        .ok_or_else(|| anyhow::anyhow!("no call after the closure's vtable"))?;
    // imm26, sign-extended, in instructions.
    let imm = ((insns[bl] << 6) as i32 >> 6) as isize * 4;
    Ok(Update::Call((setter + bl * 4).wrapping_add_signed(imm)))
}

/// The live address of the setter in a library whose anchors aren't
/// resolved from its file: every bytes locator of [`SET_BOOL`] in `anchors`
/// matches once in the mapped code, at the function's entry, and all at the
/// same place.
#[cfg(target_os = "ios")]
pub fn find_setter(anchors: &[u8], image: &[Segment]) -> anyhow::Result<usize> {
    let set = rekindle_anchor::AnchorSet::from_json(anchors)?;
    let anchor = set
        .anchors
        .iter()
        .find(|a| a.name == SET_BOOL)
        .ok_or_else(|| anyhow::anyhow!("no anchor {SET_BOOL}"))?;
    let mut at = None;
    for loc in &anchor.locators {
        let rekindle_anchor::Locator::Bytes { pattern } = loc else {
            continue;
        };
        let sig = rekindle_sigmatch::sig::Signature::parse(pattern)?;
        let hits: Vec<usize> = image
            .iter()
            .filter(|s| s.exec)
            .flat_map(|s| sig.scan(s.bytes()).into_iter().map(|o| s.start + o))
            .collect();
        match (hits.as_slice(), at) {
            ([one], None) => at = Some(*one),
            ([one], Some(prev)) if *one == prev => {}
            _ => anyhow::bail!("a locator of {SET_BOOL} matched {} times", hits.len()),
        }
    }
    at.ok_or_else(|| anyhow::anyhow!("{SET_BOOL} has no bytes locator"))
}

/// One segment of the mapped library (an ELF `PT_LOAD` or a Mach-O segment).
#[derive(Clone, Copy)]
pub struct Segment {
    pub start: usize,
    pub len: usize,
    pub exec: bool,
    pub write: bool,
}

impl Segment {
    fn contains(&self, a: usize) -> bool {
        a >= self.start && a < self.start + self.len
    }
    fn bytes(&self) -> &[u8] {
        // SAFETY: a loaded segment is mapped readable for its length.
        unsafe { std::slice::from_raw_parts(self.start as *const u8, self.len) }
    }
}

/// Whether `a` starts a dotted setting name such as `text_and_images.x`.
fn setting_name(image: &[Segment], a: usize) -> bool {
    let Some(seg) = image.iter().find(|s| s.contains(a)) else {
        return false;
    };
    let b = &seg.bytes()[a - seg.start..];
    let lower = |c: &u8| c.is_ascii_lowercase() || *c == b'_';
    let head = b.iter().take_while(|c| lower(c)).count();
    head > 0 && b.get(head) == Some(&b'.') && b.get(head + 1).is_some_and(lower)
}

/// The index of `name` in the guest's table of setting names: a run of
/// pointers to dotted names, each `&str`'s length kept elsewhere.
fn kind_of(image: &[Segment], name: &[u8]) -> Option<usize> {
    const W: usize = size_of::<usize>();
    // The names sit in read-only data, which can share the code's segment.
    for text in image.iter().filter(|s| !s.write) {
        let bytes = text.bytes();
        let mut from = 0;
        while let Some(i) = bytes[from..].windows(name.len()).position(|w| w == name) {
            let at = text.start + from + i;
            from += i + 1;
            for data in image.iter().filter(|s| s.write) {
                let words = data.bytes();
                for (k, w) in words.chunks_exact(W).enumerate() {
                    if usize::from_ne_bytes(w.try_into().ok()?) != at {
                        continue;
                    }
                    let mut first = data.start + k * W;
                    let mut n = 0;
                    while n < MAX_KINDS && first >= data.start + W {
                        // SAFETY: inside `data`, aligned.
                        let prev = unsafe { std::ptr::read((first - W) as *const usize) };
                        if !setting_name(image, prev) {
                            break;
                        }
                        first -= W;
                        n += 1;
                    }
                    return Some(n);
                }
            }
        }
    }
    None
}

/// Answer the plugins' `my-setting` from the client's cache store and
/// `set-activity-sharing` through the setter, from now on. Called before the
/// plugins start, which ask for the feature as they activate. A change made
/// before [`install`] has found the setter fails.
pub fn offer() {
    rekindle_extension::own_settings(rekindle_extension::OwnSettings {
        read: rekindle_extension::cached_setting,
        set_activity_sharing,
    });
}

/// Turn "Share my activity" on or off: made on the guest's thread at its
/// next session update.
fn set_activity_sharing(share: bool) -> Result<(), String> {
    if SETTER.load(Ordering::SeqCst) == 0 {
        return Err("the client's settings setter wasn't found".into());
    }
    *PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(share);
    crate::app::wake();
    Ok(())
}

/// Called by the guest in place of its session update.
unsafe extern "C" fn hooked_update(
    cx: usize,
    entity: usize,
    f: usize,
    vtable: usize,
    caller: usize,
) -> usize {
    if !SETTING.get() {
        let pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(share) = pending {
            // SAFETY: `install` stored the setter the anchor found, which
            // has this ABI.
            let set = unsafe { std::mem::transmute::<usize, SetFn>(SETTER.load(Ordering::SeqCst)) };
            let kind = KIND.load(Ordering::SeqCst) as u64;
            SETTING.set(true);
            // SAFETY: the guest's own `cx` and session entity, on its thread,
            // before its own update leases the session.
            unsafe {
                set(
                    cx,
                    entity,
                    u64::from(share),
                    kind,
                    (&raw const HERE) as usize,
                )
            };
            SETTING.set(false);
            crate::app::log(&format!(
                "session: show_current_game set to {share} (kind {kind})"
            ));
        }
    }
    // A detour goes live before it returns the original, which `install`
    // stores right after.
    let update = loop {
        match UPDATE.load(Ordering::SeqCst) {
            0 => std::hint::spin_loop(),
            u => break u,
        }
    };
    // SAFETY: the original update, whose ABI this hook has.
    let update = unsafe { std::mem::transmute::<usize, UpdateFn>(update) };
    unsafe { update(cx, entity, f, vtable, caller) }
}
