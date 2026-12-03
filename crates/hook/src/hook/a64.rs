//! The AArch64 inline detour for Linux and Android.
//!
//! The first four instructions of the target move to a trampoline, followed
//! by an absolute jump back, and the target's entry becomes `ldr x16, #8;
//! br x16` with the hook's address after it. `x16` is the intra-procedure
//! scratch register, free at a function's entry. A prologue with a
//! PC-relative instruction or a branch in its first four is refused.
//!
//! The patched code page stays readable, writable and executable. Android
//! refuses to make a file-backed page executable again once it has been
//! written (SELinux `execmod`), so the page isn't changed back.

use anyhow::{Result, bail};

use super::{Detour, InlineDetour};

/// The instructions overwritten at the target: `ldr x16, #8`, `br x16` and
/// the 8-byte address.
const STOLEN: usize = 16;
/// `ldr x16, #8`.
const LDR_X16_8: u32 = 0x5800_0050;
/// `br x16`.
const BR_X16: u32 = 0xd61f_0200;

impl Detour for InlineDetour {
    unsafe fn install(&self, target: usize, hook: usize) -> Result<Installed> {
        // SAFETY: forwarded from the caller.
        unsafe { Installed::new(target, hook) }
    }
}

/// An installed hook. Dropping it writes the original bytes back.
#[derive(Debug)]
pub struct Installed {
    target: usize,
    original: [u8; STOLEN],
    /// The trampoline's page, `None` once unhooked.
    trampoline: Option<usize>,
}

/// Whether `insn` reads the PC or branches, so it can't run elsewhere
/// unchanged.
fn pc_relative(insn: u32) -> bool {
    insn & 0x1f00_0000 == 0x1000_0000 // adr, adrp
        || insn & 0x7c00_0000 == 0x1400_0000 // b, bl
        || insn & 0xff00_0010 == 0x5400_0000 // b.cond
        || insn & 0x7e00_0000 == 0x3400_0000 // cbz, cbnz
        || insn & 0x7e00_0000 == 0x3600_0000 // tbz, tbnz
        || insn & 0x3b00_0000 == 0x1800_0000 // ldr (literal), prfm (literal)
        || insn & 0xfe00_0000 == 0xd600_0000 // br, blr, ret
}

/// `ldr x16, #8; br x16; .quad to`.
fn abs_jump(to: usize) -> [u8; STOLEN] {
    let mut b = [0u8; STOLEN];
    b[..4].copy_from_slice(&LDR_X16_8.to_le_bytes());
    b[4..8].copy_from_slice(&BR_X16.to_le_bytes());
    b[8..].copy_from_slice(&(to as u64).to_le_bytes());
    b
}

fn page_size() -> usize {
    // SAFETY: no preconditions.
    let n = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(n).unwrap_or(4096)
}

/// Make the instruction cache see what was written at `addr`.
fn flush(addr: usize, len: usize) {
    unsafe extern "C" {
        fn __clear_cache(start: *mut libc::c_char, end: *mut libc::c_char);
    }
    // SAFETY: the range was just written by this process.
    unsafe { __clear_cache(addr as *mut _, (addr + len) as *mut _) };
}

/// Write `bytes` over the code at `at`, leaving its pages writable.
///
/// # Safety
///
/// `at` is code no thread runs while it is written.
unsafe fn patch(at: usize, bytes: &[u8]) -> Result<()> {
    let page = page_size();
    let start = at & !(page - 1);
    let end = (at + bytes.len()).div_ceil(page) * page;
    let rwx = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
    // SAFETY: whole pages of mapped code.
    if unsafe { libc::mprotect(start as *mut libc::c_void, end - start, rwx) } != 0 {
        bail!(
            "mprotect({start:#x}) failed: {}",
            std::io::Error::last_os_error()
        );
    }
    // SAFETY: writable now; the caller keeps other threads out.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    flush(at, bytes.len());
    Ok(())
}

impl Installed {
    /// # Safety
    ///
    /// As for [`Detour::install`].
    unsafe fn new(target: usize, hook: usize) -> Result<Self> {
        if target == 0 || hook == 0 || target % 4 != 0 {
            bail!("target and hook must be non-null, and the target 4-aligned");
        }
        // SAFETY: the caller guarantees readable code at `target`.
        let code = unsafe { std::slice::from_raw_parts(target as *const u8, STOLEN) };
        for (i, w) in code.chunks_exact(4).enumerate() {
            let insn = u32::from_le_bytes(w.try_into()?);
            if pc_relative(insn) {
                bail!(
                    "instruction {i} at {target:#x} ({insn:#010x}) is PC-relative, not hooking it"
                );
            }
        }
        let mut original = [0u8; STOLEN];
        original.copy_from_slice(code);

        let page = page_size();
        // SAFETY: a fresh anonymous mapping.
        let tramp = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                page,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if tramp == libc::MAP_FAILED {
            bail!("mmap failed: {}", std::io::Error::last_os_error());
        }
        let tramp = tramp as usize;
        // SAFETY: the mapping is a writable page.
        unsafe {
            std::ptr::copy_nonoverlapping(original.as_ptr(), tramp as *mut u8, STOLEN);
            let back = abs_jump(target + STOLEN);
            std::ptr::copy_nonoverlapping(back.as_ptr(), (tramp + STOLEN) as *mut u8, STOLEN);
        }
        // SAFETY: the page mapped above.
        if unsafe {
            libc::mprotect(
                tramp as *mut libc::c_void,
                page,
                libc::PROT_READ | libc::PROT_EXEC,
            )
        } != 0
        {
            let e = std::io::Error::last_os_error();
            // SAFETY: the page mapped above, not yet used.
            unsafe { libc::munmap(tramp as *mut libc::c_void, page) };
            bail!("making the trampoline executable failed: {e}");
        }
        flush(tramp, 2 * STOLEN);
        // SAFETY: the caller guarantees no thread runs the target's entry.
        if let Err(e) = unsafe { patch(target, &abs_jump(hook)) } {
            // SAFETY: the page mapped above, not yet used.
            unsafe { libc::munmap(tramp as *mut libc::c_void, page) };
            return Err(e);
        }
        Ok(Self {
            target,
            original,
            trampoline: Some(tramp),
        })
    }

    /// The address of the moved prologue, followed by a jump back into the
    /// original function: cast it to a function pointer of the target's
    /// signature to call the original. 0 once unhooked.
    pub fn trampoline(&self) -> usize {
        self.trampoline.unwrap_or(0)
    }

    /// Write the original bytes back and free the trampoline. Does nothing
    /// once unhooked.
    pub fn unhook(&mut self) -> Result<()> {
        let Some(tramp) = self.trampoline else {
            return Ok(());
        };
        // SAFETY: `target` is the code `new` patched, and the contract of
        // `Detour::install` holds while the hook is removed.
        unsafe { patch(self.target, &self.original) }?;
        // SAFETY: the trampoline's page, which nothing calls once unhooked.
        unsafe { libc::munmap(tramp as *mut libc::c_void, page_size()) };
        self.trampoline = None;
        Ok(())
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = self.unhook();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_pc_relative_prologues() {
        // adrp x0, 0; bl 0; b.eq 0; cbz x0, 0; tbz w0, #0, 0; ldr x0, #0; ret
        for insn in [
            0x9000_0000,
            0x9400_0000,
            0x5400_0000,
            0xb400_0000,
            0x3600_0000,
            0x5800_0000,
            0xd65f_03c0,
        ] {
            assert!(pc_relative(insn), "{insn:#x}");
        }
        // stp x29, x30, [sp, #-0x20]!; str x19, [sp, #0x10]; mov x29, sp; mov x19, x4
        for insn in [0xa9be_7bfd, 0xf900_0bf3, 0x9100_03fd, 0xaa04_03f3] {
            assert!(!pc_relative(insn), "{insn:#x}");
        }
    }
}
