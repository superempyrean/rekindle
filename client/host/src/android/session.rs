//! "Share my activity" on the guest's own path (`presence.set-activity-sharing`).
//!
//! The guest keeps the user's boolean settings in its session entity. Its
//! settings screen changes one with a small function that takes `cx` (gpui's
//! `&mut App`), the session's `&Entity`, the value and the setting's kind,
//! and updates the session with a closure that applies the change and queues
//! the save. That function is the anchor [`SET_BOOL`]. It calls the
//! session's update through a GOT slot, the same slot each of the guest's
//! session updates goes through, so rekindle swaps that slot. A change the
//! plugin asks for waits until the guest's thread next comes through it,
//! and is then made with that call's `cx` and entity, before the guest's
//! own update runs. Nothing is kept from one call to the next.
//!
//! The kind is the setting's index in the guest's table of setting names,
//! found by name (`status.show_current_game`) in the mapped library.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The anchor of the guest's function that changes one boolean setting.
pub(crate) const SET_BOOL: &str = "session_set_bool";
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

/// Swap the session update's slot and find the setting's kind. `setter` is
/// the live address [`SET_BOOL`] resolved to, `image` the library's mapped
/// segments.
pub(crate) fn install(setter: usize, image: &[Segment]) -> anyhow::Result<usize> {
    let slot = update_slot(setter)?;
    let kind = kind_of(image, SHOW_CURRENT_GAME)
        .ok_or_else(|| anyhow::anyhow!("no setting named status.show_current_game"))?;
    // SAFETY: `update_slot` read the slot's address from the setter's own
    // `call [rip+disp]`: a mapped, aligned GOT entry.
    let original = unsafe { std::ptr::read_volatile(slot as *const usize) };
    if !image.iter().any(|s| s.exec && s.contains(original)) {
        anyhow::bail!("the session update slot at {slot:#x} holds {original:#x}, not code");
    }
    UPDATE.store(original, Ordering::SeqCst);
    SETTER.store(setter, Ordering::SeqCst);
    KIND.store(kind, Ordering::SeqCst);
    // SAFETY: the slot holds the session update, whose ABI `hooked_update`
    // has. The swap stays for the life of the process.
    let swap =
        unsafe { rekindle_hook::SlotSwap::install(slot, hooked_update as *const () as usize)? };
    std::mem::forget(swap);
    Ok(kind)
}

/// The GOT slot the setter calls the session update through: the first
/// `call [rip+disp32]` after the `lea rcx, [rip+disp32]` that loads its
/// closure's vtable.
fn update_slot(setter: usize) -> anyhow::Result<usize> {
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
    Ok((setter + at + 6).wrapping_add_signed(disp as isize))
}

/// One `PT_LOAD` segment of the mapped library.
#[derive(Clone, Copy)]
pub(crate) struct Segment {
    pub(crate) start: usize,
    pub(crate) len: usize,
    pub(crate) exec: bool,
    pub(crate) write: bool,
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

/// Turn "Share my activity" on or off: made on the guest's thread at its
/// next session update.
pub(crate) fn set_activity_sharing(share: bool) -> Result<(), String> {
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
            super::log(&format!(
                "session: show_current_game set to {share} (kind {kind})"
            ));
        }
    }
    // SAFETY: the original was stored before the swap went live.
    let update = unsafe { std::mem::transmute::<usize, UpdateFn>(UPDATE.load(Ordering::SeqCst)) };
    unsafe { update(cx, entity, f, vtable, caller) }
}
