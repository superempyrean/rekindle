//! Loading the host into a client whose own loader never maps a shim.
//!
//! The side-load path ([`crate::launch`]) relies on the client resolving
//! `dwmapi` from beside its exe. A client built with `DependentLoadFlags`
//! `0x800` resolves every import from `System32`, so a `dwmapi.dll` beside it
//! is never mapped and rekindle would never load. [`prefers_system32_only`]
//! reads that flag out of the client's own PE, and [`crate::state::LoadMode`]
//! records it at install.
//!
//! For such a client the launcher is in the launch path. It starts the client
//! itself, suspended, writes the host's path into it, and queues
//! `LoadLibraryW` on the main thread before the client's code runs
//! ([`start`]). The host's own initializer does the rest. There is no shim
//! beside the client, and nothing to place.
//!
//! The host is the version folder's [`INJECT_HOST_DLL`], else its
//! [`HOST_DLL`] ([`host_in`]). Its environment names the folder
//! ([`rekindle_install::env::HOST_DIR`]), where it finds its logic library
//! and the plugins the version ships.
//!
//! - [`open`] starts the client with the host loaded, for the user.
//! - [`check`] does the same off the desktop, reads the host's one-line
//!   report through the handshake file ([`rekindle_install::env::HANDSHAKE`]),
//!   and ends the client, so a version can be proven before it is kept, the
//!   way the shim's check does.
//! - If the host cannot be loaded at all, the caller starts the client stock
//!   (no host, no plugins): a bad version never keeps the user from opening
//!   the client.
//!
//! On Linux and macOS the client's own loader maps the host, named by
//! `LD_PRELOAD` or `DYLD_INSERT_LIBRARIES` (`preload`); on macOS, into the
//! copy [`crate::macos::prepare`] makes.

use std::path::Path;
use std::time::{Duration, Instant};

use rekindle_install::{HOST_DLL, INJECT_HOST_DLL};

/// The flag in a client's PE that makes its loader resolve imports only from
/// `System32` (`IMAGE_DEPENDENT_LOAD_FLAG_SYSTEM32`).
pub const SYSTEM32_ONLY: u16 = 0x0800;

/// Read `client`'s `DependentLoadFlags`, or `None` if it has no load config or
/// can't be read as a PE.
pub fn dependent_load_flags_of(client: &Path) -> Option<u16> {
    let bytes = std::fs::read(client).ok()?;
    dependent_load_flags(&bytes)
}

/// Whether `client`'s loader resolves imports only from `System32`, so a shim
/// beside it would never be mapped. A client that can't be read is assumed
/// not to (the shim path is the safe default).
pub fn prefers_system32_only(client: &Path) -> bool {
    dependent_load_flags_of(client).is_some_and(|f| f & SYSTEM32_ONLY != 0)
}

/// `DependentLoadFlags` from a PE image's bytes, or `None` if the image has no
/// load-config directory or is malformed. Parses just enough of the headers to
/// reach `IMAGE_LOAD_CONFIG_DIRECTORY64::DependentLoadFlags`.
pub fn dependent_load_flags(bytes: &[u8]) -> Option<u16> {
    // Data directory 10 is the load config.
    const LOAD_CONFIG: usize = 10;
    let u16_at = |o: usize| {
        bytes
            .get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let u32_at = |o: usize| {
        bytes
            .get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    if u16_at(0)? != 0x5a4d {
        return None; // not "MZ"
    }
    let pe = u32_at(0x3c)?;
    if bytes.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let file_header = pe + 4;
    let sections = u16_at(file_header + 2)? as usize;
    let opt_size = u16_at(file_header + 16)? as usize;
    let opt = file_header + 20;
    // PE32+ (0x20b) puts the data directories at optional-header offset 0x70;
    // PE32 (0x10b) at 0x60. Only the 64-bit client matters here.
    let (dir_base, load_cfg_width) = match u16_at(opt)? {
        0x20b => (0x70, 0x50usize),
        0x10b => (0x60, 0x40usize),
        _ => return None,
    };
    let num_dirs = u32_at(opt + dir_base - 4)?;
    if num_dirs <= LOAD_CONFIG {
        return None;
    }
    let entry = opt + dir_base + LOAD_CONFIG * 8;
    let cfg_rva = u32_at(entry)?;
    let cfg_size = u32_at(entry + 4)?;
    if cfg_rva == 0 || cfg_size == 0 {
        return None;
    }
    // The section table follows the optional header.
    let section_table = opt + opt_size;
    let cfg_off = rva_to_offset(bytes, cfg_rva, section_table, sections)?;
    // DependentLoadFlags sits at 0x4e in the 64-bit load config, 0x4a in the
    // 32-bit one. Its own `Size` field (the first DWORD) must reach it.
    let (flags_off, min_size) = if load_cfg_width == 0x50 {
        (0x4e, 0x50)
    } else {
        (0x4a, 0x4c)
    };
    let size = u32_at(cfg_off)?;
    if size < min_size {
        return Some(0);
    }
    u16_at(cfg_off + flags_off)
}

/// Map an image RVA to a file offset through the section headers.
fn rva_to_offset(bytes: &[u8], rva: usize, section_table: usize, sections: usize) -> Option<usize> {
    for i in 0..sections {
        let h = section_table + i * 40;
        let virt_size = u32_le(bytes, h + 8)?;
        let virt_addr = u32_le(bytes, h + 12)?;
        let raw_size = u32_le(bytes, h + 16)?;
        let raw_ptr = u32_le(bytes, h + 20)?;
        let span = virt_size.max(raw_size);
        if rva >= virt_addr && rva < virt_addr + span {
            return Some(raw_ptr + (rva - virt_addr));
        }
    }
    None
}

fn u32_le(bytes: &[u8], o: usize) -> Option<usize> {
    bytes
        .get(o..o + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// The host library in a version's folder, the file [`start`] loads: the
/// injected host ([`INJECT_HOST_DLL`]) if the folder holds one, else the one
/// the shim loads ([`HOST_DLL`]). A folder can hold both, so one version
/// serves a shim client and an injected one.
pub fn host_in(version_dir: &Path) -> std::path::PathBuf {
    let injected = version_dir.join(INJECT_HOST_DLL);
    if injected.is_file() {
        injected
    } else {
        version_dir.join(HOST_DLL)
    }
}

/// How long a wait for the host's report lasts.
#[derive(Debug, Clone, Copy)]
pub struct Wait {
    /// The whole wait. The first launch after a client update resolves cold,
    /// which took 85 to 370 s on the test machine. A check that ends the
    /// client before the resolve finishes leaves nothing cached, so the next
    /// check would be cold again.
    pub total: Duration,
    /// The wait once the client shows a window. The injected host resolves
    /// and installs its hooks in its loader callback, before the client's
    /// code runs, so a window means only the logic library is left to load.
    pub after_window: Duration,
}

/// How long [`open`] waits for the host's report, and [`check`] on Windows.
pub const WAIT: Wait = Wait {
    total: Duration::from_mins(10),
    after_window: Duration::from_mins(1),
};

/// Wait for the host's one-line report in `report` while `running` says the
/// client is up, and read what it says. `window` says whether the client
/// shows a window yet, which starts the shorter bound of `wait`.
pub fn await_report(
    report: &Path,
    mut running: impl FnMut() -> bool,
    mut window: impl FnMut() -> bool,
    wait: Wait,
) -> crate::launch::Verdict {
    use crate::launch::Verdict;
    let started = Instant::now();
    let secs = || started.elapsed().as_secs_f32();
    let mut shown: Option<Instant> = None;
    loop {
        if let Ok(text) = std::fs::read_to_string(report)
            && !text.trim().is_empty()
        {
            let text = text.trim().to_string();
            return match rekindle_install::healthy(&text) {
                Ok(()) => Verdict::Up(text),
                Err(e) => Verdict::Refused(format!("{e:#}")),
            };
        }
        if !running() {
            return Verdict::NoReport(format!(
                "the client ended before rekindle reported ({:.1} s)",
                secs()
            ));
        }
        if shown.is_none() && window() {
            shown = Some(Instant::now());
        }
        if let Some(at) = shown
            && at.elapsed() >= wait.after_window
        {
            return Verdict::TimedOut(format!(
                "rekindle didn't report within {:?} of the client's window ({:.1} s)",
                wait.after_window,
                secs()
            ));
        }
        if started.elapsed() >= wait.total {
            return Verdict::TimedOut(format!("rekindle didn't report within {:?}", wait.total));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod parse_tests {
    use super::*;

    #[test]
    fn the_injected_host_is_preferred_to_the_shims() {
        let dir = std::env::temp_dir().join(format!("rekindle-inject-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(host_in(&dir), dir.join(HOST_DLL), "nothing there");
        std::fs::write(dir.join(HOST_DLL), b"MZ").unwrap();
        assert_eq!(host_in(&dir), dir.join(HOST_DLL));
        std::fs::write(dir.join(INJECT_HOST_DLL), b"MZ").unwrap();
        assert_eq!(host_in(&dir), dir.join(INJECT_HOST_DLL));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_non_pe_has_no_flags() {
        assert_eq!(dependent_load_flags(b"not a PE at all"), None);
        assert_eq!(dependent_load_flags(&[]), None);
    }

    /// Build a minimal 64-bit PE with one section and a load-config directory
    /// whose `DependentLoadFlags` is `flags`, and a `Size` of `cfg_size`.
    fn minimal_pe(flags: u16, cfg_size: u32) -> Vec<u8> {
        let mut b = vec![0u8; 0x500];
        let put16 = |b: &mut [u8], o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        let put32 = |b: &mut [u8], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        b[0..2].copy_from_slice(b"MZ");
        put32(&mut b, 0x3c, 0x80); // e_lfanew
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        // File header at 0x84.
        put16(&mut b, 0x86, 1); // NumberOfSections
        put16(&mut b, 0x94, 0xc8); // SizeOfOptionalHeader (fixed + 11 data dirs)
        // Optional header at 0x98.
        put16(&mut b, 0x98, 0x20b); // PE32+
        put32(&mut b, 0x98 + 0x6c, 11); // NumberOfRvaAndSizes
        // Data directory 10 (load config) at 0x98 + 0x70 + 10*8.
        let entry = 0x98 + 0x70 + 10 * 8;
        put32(&mut b, entry, 0x1000); // VirtualAddress
        put32(&mut b, entry + 4, 0x50); // Size of the directory entry
        // Section table at 0x98 + 0xc8 = 0x160.
        let sec = 0x160;
        put32(&mut b, sec + 8, 0x1000); // VirtualSize
        put32(&mut b, sec + 12, 0x1000); // VirtualAddress
        put32(&mut b, sec + 16, 0x1000); // SizeOfRawData
        put32(&mut b, sec + 20, 0x400); // PointerToRawData
        // Load config at file 0x400 (rva 0x1000).
        put32(&mut b, 0x400, cfg_size); // its own Size
        put16(&mut b, 0x400 + 0x4e, flags); // DependentLoadFlags
        b
    }

    #[test]
    fn a_system32_only_image_is_read_from_its_load_config() {
        let b = minimal_pe(SYSTEM32_ONLY, 0x50);
        assert_eq!(dependent_load_flags(&b), Some(SYSTEM32_ONLY));
        assert_eq!(dependent_load_flags(&minimal_pe(0, 0x50)), Some(0));
    }

    #[test]
    fn a_load_config_too_small_for_the_field_reads_zero() {
        // The flag sits at 0x4e; a directory whose `Size` doesn't reach it has
        // no flag set.
        assert_eq!(
            dependent_load_flags(&minimal_pe(SYSTEM32_ONLY, 0x40)),
            Some(0)
        );
    }

    #[test]
    #[ignore = "reads the disposable test client named by REKINDLE_DESKTOP_EXE"]
    fn the_desktop_client_resolves_from_system32_only() {
        let exe = std::env::var("REKINDLE_DESKTOP_EXE").expect("REKINDLE_DESKTOP_EXE");
        let flags = dependent_load_flags_of(Path::new(&exe)).expect("a load config");
        assert_eq!(flags & SYSTEM32_ONLY, SYSTEM32_ONLY, "flags {flags:#x}");
        assert!(prefers_system32_only(Path::new(&exe)));
    }
}

#[cfg(test)]
mod report_tests {
    use super::*;
    use crate::launch::Verdict;

    fn report(name: &str, text: Option<&str>) -> std::path::PathBuf {
        let p =
            std::env::temp_dir().join(format!("rekindle-report-{name}-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&p);
        if let Some(t) = text {
            std::fs::write(&p, t).unwrap();
        }
        p
    }

    const SHORT: Wait = Wait {
        total: Duration::from_millis(200),
        after_window: Duration::from_millis(200),
    };

    #[test]
    fn the_hosts_report_is_read_while_the_client_runs() {
        let p = report("up", Some("rekindle-phoenix-host pid=1 ready=true\n"));
        assert!(
            matches!(await_report(&p, || true, || false, SHORT), Verdict::Up(r) if r.ends_with("ready=true"))
        );
        let p = report(
            "refused",
            Some("rekindle-phoenix-host pid=1 error=hooks:no Window.layout_engine check\n"),
        );
        match await_report(&p, || true, || false, SHORT) {
            Verdict::Refused(why) => assert!(
                why.ends_with("error=hooks:no Window.layout_engine check"),
                "{why}"
            ),
            v => panic!("{v:?}"),
        }
        let p = report("ended", None);
        assert!(
            matches!(await_report(&p, || false, || false, SHORT), Verdict::NoReport(w) if w.contains("ended"))
        );
        assert!(
            matches!(await_report(&p, || true, || false, SHORT), Verdict::TimedOut(w) if w.contains("within"))
        );
        for n in ["up", "refused"] {
            let _ = std::fs::remove_file(report(n, None));
        }
    }

    /// A host that loaded and never reported: the client's window ends the
    /// wait after the shorter bound, long before the whole one.
    #[test]
    fn a_window_without_a_report_ends_the_wait_early() {
        let p = report("silent", None);
        let wait = Wait {
            total: Duration::from_mins(10),
            after_window: Duration::from_millis(200),
        };
        let started = Instant::now();
        let mut polls = 0;
        // The window shows on the third poll.
        let window = || {
            polls += 1;
            polls >= 3
        };
        match await_report(&p, || true, window, wait) {
            Verdict::TimedOut(why) => assert!(why.contains("of the client's window"), "{why}"),
            v => panic!("{v:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, OsString, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use anyhow::{Context, Result, bail};
    use rekindle_install::env;
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE, HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetExitCodeProcess,
        PROCESS_INFORMATION, QueueUserAPC, ResumeThread, STARTF_USESHOWWINDOW, STARTUPINFOW,
        TerminateProcess, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetSystemMetrics, GetWindowThreadProcessId, IsWindowVisible,
        SM_CXVIRTUALSCREEN, SM_XVIRTUALSCREEN, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };

    use super::host_in;
    use crate::launch::Verdict;

    const STILL_ACTIVE: u32 = 259;

    /// Where the window opens.
    #[derive(Clone, Copy)]
    pub enum Show {
        /// Behind the user's windows, without focus. The normal launch.
        NoActivate,
        /// Minimized and unfocused.
        Minimized,
    }

    /// A client the launcher started with the host loaded. Closing it closes
    /// the handles; [`Injected::end`] ends the client first.
    pub struct Injected {
        process: HANDLE,
        thread: HANDLE,
        pid: u32,
    }

    impl Injected {
        pub fn pid(&self) -> u32 {
            self.pid
        }

        /// Whether the client is still running.
        fn running(&self) -> bool {
            let mut code = 0u32;
            // SAFETY: `self.process` is a live process handle; `code` is a
            // local the call fills.
            unsafe { GetExitCodeProcess(self.process, &raw mut code) };
            code == STILL_ACTIVE
        }

        /// End the client (the check's client is ours to close).
        pub fn end(&self) {
            // SAFETY: `self.process` is a live process handle; ending a process
            // that has already exited is a no-op.
            unsafe {
                TerminateProcess(self.process, 0);
                WaitForSingleObject(self.process, 2000);
            }
        }
    }

    impl Drop for Injected {
        fn drop(&mut self) {
            // SAFETY: both handles were opened by `CreateProcessW` and are
            // closed once, here.
            unsafe {
                CloseHandle(self.thread);
                CloseHandle(self.process);
            }
        }
    }

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// The current environment with `overrides` applied, as a
    /// `CREATE_UNICODE_ENVIRONMENT` block (double-NUL terminated). Building it
    /// explicitly keeps the launcher's own environment clean across the
    /// several candidates a check tries.
    fn environment_block(overrides: &[(&str, &OsStr)]) -> Vec<u16> {
        let mut vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        for (k, v) in overrides {
            // Variable names are ASCII and compare case-insensitively.
            vars.retain(|(existing, _)| !existing.to_string_lossy().eq_ignore_ascii_case(k));
            vars.push((OsString::from(k), v.to_os_string()));
        }
        let mut block = Vec::new();
        for (k, v) in vars {
            block.extend(k.encode_wide());
            block.push(u16::from(b'='));
            block.extend(v.encode_wide());
            block.push(0);
        }
        block.push(0);
        block
    }

    /// Start `client` with `host` loaded into it before its own code runs, and
    /// `overrides` in its environment. The host's initializer starts the rest.
    pub fn start(
        client: &Path,
        host: &Path,
        overrides: &[(&str, &OsStr)],
        show: Show,
    ) -> Result<Injected> {
        if !host.is_file() {
            bail!("the host {} is not in the version's folder", host.display());
        }
        let exe_w = wide(client.as_os_str());
        let mut cmd_w = exe_w.clone();
        let dir_w = client.parent().map(|d| wide(d.as_os_str()));
        let host_w = wide(host.as_os_str());
        let mut block = environment_block(overrides);

        let show = match show {
            Show::NoActivate => SW_SHOWNOACTIVATE,
            Show::Minimized => SW_SHOWMINNOACTIVE,
        };
        // SAFETY: `STARTUPINFOW` and `PROCESS_INFORMATION` are plain C structs
        // that an all-zero value is a valid, empty instance of.
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0);
        si.dwFlags = STARTF_USESHOWWINDOW;
        si.wShowWindow = show as u16;
        // SAFETY: as above.
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let dir_ptr = dir_w.as_ref().map_or(std::ptr::null(), Vec::as_ptr);

        // SAFETY: the client is started suspended, the host's path is written
        // into a buffer the client owns, `LoadLibraryW` is queued on its main
        // thread, and only then is the thread resumed. The handles are closed
        // on drop. On any failure the half-started client is ended. Every
        // pointer argument is a local that outlives the call.
        unsafe {
            let ok = CreateProcessW(
                exe_w.as_ptr(),
                cmd_w.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                FALSE,
                CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                block.as_mut_ptr().cast::<c_void>(),
                dir_ptr,
                &raw const si,
                &raw mut pi,
            );
            if ok == 0 {
                return Err(last_error()).with_context(|| format!("starting {}", client.display()));
            }
            let injected = Injected {
                process: pi.hProcess,
                thread: pi.hThread,
                pid: pi.dwProcessId,
            };
            if let Err(e) = queue_load(pi.hProcess, pi.hThread, &host_w) {
                injected.end();
                return Err(e);
            }
            if ResumeThread(pi.hThread) == u32::MAX {
                let e = last_error();
                injected.end();
                return Err(e).context("resuming the client");
            }
            Ok(injected)
        }
    }

    /// Write `host_w` into the suspended process and queue `LoadLibraryW` on
    /// its main thread.
    unsafe fn queue_load(process: HANDLE, thread: HANDLE, host_w: &[u16]) -> Result<()> {
        let bytes = host_w.len() * 2;
        // SAFETY: `process` is a live, suspended process handle.
        let remote = unsafe {
            VirtualAllocEx(
                process,
                std::ptr::null(),
                bytes,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if remote.is_null() {
            return Err(last_error()).context("reserving memory in the client");
        }
        let mut written = 0usize;
        // SAFETY: `remote` holds `bytes` writable bytes in the client, and
        // `host_w` holds `bytes` to copy; `written` is a local the call fills.
        let wrote = unsafe {
            WriteProcessMemory(
                process,
                remote,
                host_w.as_ptr().cast::<c_void>(),
                bytes,
                &raw mut written,
            )
        };
        if wrote == 0 || written != bytes {
            return Err(last_error()).context("writing the host's path into the client");
        }
        // SAFETY: kernel32 is always loaded; the name is NUL-terminated.
        let kernel = unsafe { LoadLibraryW(wide(OsStr::new("kernel32.dll")).as_ptr()) };
        // SAFETY: `kernel` is kernel32's module handle; the name is a valid C
        // string.
        let load = unsafe { GetProcAddress(kernel, c"LoadLibraryW".as_ptr().cast()) };
        let Some(load) = load else {
            bail!("LoadLibraryW not found in kernel32");
        };
        // SAFETY: `LoadLibraryW` takes one pointer argument, which the APC
        // passes as the remote path pointer; both are pointer-sized.
        let apc = unsafe {
            std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(usize),
            >(load)
        };
        // SAFETY: `thread` is the client's suspended main thread; `remote` is
        // the path buffer written above, passed to the queued `LoadLibraryW`.
        if unsafe { QueueUserAPC(Some(apc), thread, remote as usize) } == 0 {
            return Err(last_error()).context("queuing LoadLibraryW in the client");
        }
        Ok(())
    }

    /// Start `client` with the host of `version_dir`, for the user, and wait
    /// for the host's report in `report` ([`super::await_report`]). The
    /// client is left running.
    pub fn open(client: &Path, version_dir: &Path, report: &Path) -> Result<Verdict> {
        let overrides = [
            (env::INSTALLED, OsStr::new("1")),
            (env::HOST_DIR, version_dir.as_os_str()),
            (env::HANDSHAKE, report.as_os_str()),
            ("REKINDLE_DESKTOP_EARLY", OsStr::new("1")),
        ];
        let injected = start(client, &host_in(version_dir), &overrides, Show::NoActivate)?;
        let pid = injected.pid();
        Ok(super::await_report(
            report,
            || injected.running(),
            || windows_of(pid, None),
            super::WAIT,
        ))
    }

    /// Start `client` with the host of `version_dir` off the desktop, read the
    /// host's one-line report, and end the client. Nothing is left running.
    pub fn check(client: &Path, version_dir: &Path) -> Verdict {
        let handshake = crate::launch::temp_path("inject-handshake");
        let home = crate::launch::temp_path("inject-home");
        std::fs::create_dir_all(&home).ok();
        let overrides = [
            (env::HANDSHAKE, handshake.as_os_str()),
            (env::HOST_DIR, version_dir.as_os_str()),
            ("REKINDLE_DESKTOP_EARLY", OsStr::new("1")),
            // An empty home, so the check loads none of the user's plugins.
            ("REKINDLE_HOME", home.as_os_str()),
        ];
        let verdict = match start(client, &host_in(version_dir), &overrides, Show::NoActivate) {
            Ok(injected) => {
                let pid = injected.pid();
                // Keep the check window off every monitor while it is up.
                let verdict = super::await_report(
                    &handshake,
                    || injected.running(),
                    || windows_of(pid, Some(offscreen_x())),
                    super::WAIT,
                );
                injected.end();
                verdict
            }
            Err(e) => Verdict::NoReport(format!("{e:#}")),
        };
        let _ = std::fs::remove_file(&handshake);
        let _ = std::fs::remove_dir_all(&home);
        verdict
    }

    /// A left edge off the left of the virtual screen.
    fn offscreen_x() -> i32 {
        // SAFETY: the metric indices are valid; the call returns a coordinate.
        let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        // SAFETY: as above.
        let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        left - width - 2000
    }

    /// Whether `pid` has a visible top-level window. With `move_to`, every
    /// such window is moved to that left edge without activating it, which
    /// keeps a test client off the user's monitors. Moving a window already
    /// there changes nothing.
    fn windows_of(pid: u32, move_to: Option<i32>) -> bool {
        struct Ctx {
            pid: u32,
            move_to: Option<i32>,
            found: bool,
        }
        unsafe extern "system" fn each(hwnd: *mut c_void, lparam: isize) -> i32 {
            // SAFETY: `lparam` is the `&mut Ctx` the `EnumWindows` call below
            // passed, valid for the duration of the enumeration.
            let ctx = unsafe { &mut *(lparam as *mut Ctx) };
            let mut owner = 0u32;
            // SAFETY: `hwnd` is a window handle the enumeration gave; `owner`
            // is a local the call fills.
            unsafe { GetWindowThreadProcessId(hwnd, &raw mut owner) };
            // SAFETY: `hwnd` is a valid window handle.
            if owner == ctx.pid && unsafe { IsWindowVisible(hwnd) } != 0 {
                ctx.found = true;
                if let Some(x) = ctx.move_to {
                    // SAFETY: as above; the flags leave the size and Z-order
                    // alone and don't activate the window.
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            x,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                        );
                    }
                }
            }
            1 // keep enumerating
        }
        let mut ctx = Ctx {
            pid,
            move_to,
            found: false,
        };
        let ctx_ptr: *mut Ctx = &raw mut ctx;
        // SAFETY: `each` reads `lparam` back as `&mut Ctx`, and `ctx` outlives
        // the synchronous enumeration.
        unsafe { EnumWindows(Some(each), ctx_ptr as isize) };
        ctx.found
    }

    fn last_error() -> anyhow::Error {
        anyhow::Error::new(std::io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub use imp::{Injected, Show, check, open, start};

/// Linux and macOS: the client's own loader maps the host before the
/// client's code runs, named by `LD_PRELOAD` on Linux and
/// `DYLD_INSERT_LIBRARIES` on macOS. On macOS the client must be a copy
/// without the hardened runtime, which ignores `DYLD_INSERT_LIBRARIES`
/// ([`crate::macos`]). Every process the client starts inherits the
/// variable, so the launcher names the client's executable
/// ([`rekindle_install::env::CLIENT_EXE`]) and the host stays idle anywhere
/// else.
#[cfg(unix)]
mod preload {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::process::{Child, Command};
    use std::time::Duration;

    use anyhow::{Context, Result, bail};
    use rekindle_install::env;

    use super::host_in;
    use crate::launch::Verdict;

    /// The variable the platform's loader reads.
    #[cfg(target_os = "macos")]
    pub const PRELOAD: &str = "DYLD_INSERT_LIBRARIES";
    #[cfg(not(target_os = "macos"))]
    pub const PRELOAD: &str = "LD_PRELOAD";

    /// The preload list with `host` first, keeping what the user had. Both
    /// loaders separate entries with `:`.
    fn preload_list(host: &Path, existing: Option<&OsStr>) -> std::ffi::OsString {
        let mut list = host.as_os_str().to_os_string();
        if let Some(rest) = existing.filter(|v| !v.is_empty()) {
            list.push(":");
            list.push(rest);
        }
        list
    }

    /// Start `client` with `host` preloaded and `overrides` in its
    /// environment.
    pub fn start(client: &Path, host: &Path, overrides: &[(&str, &OsStr)]) -> Result<Child> {
        if !host.is_file() {
            bail!("the host {} is not in the version's folder", host.display());
        }
        let host = host.canonicalize().context("the host's path")?;
        let client_abs = client.canonicalize().context("the client's path")?;
        let mut cmd = Command::new(&client_abs);
        cmd.env(
            PRELOAD,
            preload_list(&host, std::env::var_os(PRELOAD).as_deref()),
        );
        cmd.env(env::CLIENT_EXE, &client_abs);
        for (k, v) in overrides {
            cmd.env(k, v);
        }
        cmd.spawn()
            .with_context(|| format!("starting {}", client_abs.display()))
    }

    /// Start `client` with the host of `version_dir`, for the user, and wait
    /// for the host's report in `report` ([`super::await_report`]). The
    /// client is left running.
    pub fn open(client: &Path, version_dir: &Path, report: &Path) -> Result<Verdict> {
        let overrides = [
            (env::INSTALLED, OsStr::new("1")),
            (env::HOST_DIR, version_dir.as_os_str()),
            (env::HANDSHAKE, report.as_os_str()),
        ];
        let mut child = start(client, &host_in(version_dir), &overrides)?;
        Ok(super::await_report(
            report,
            || child.try_wait().ok().flatten().is_none(),
            || false,
            super::WAIT,
        ))
    }

    /// How long [`check`] waits for the host's report. A window doesn't
    /// shorten it, since the preloaded host may resolve after the client's
    /// window opens.
    const CHECK_WAIT: super::Wait = super::Wait {
        total: Duration::from_secs(90),
        after_window: Duration::from_secs(90),
    };

    /// Start `client` with the host of `version_dir`, read the host's
    /// one-line report, and end the client.
    pub fn check(client: &Path, version_dir: &Path) -> Verdict {
        let handshake = crate::launch::temp_path("inject-handshake");
        let home = crate::launch::temp_path("inject-home");
        std::fs::create_dir_all(&home).ok();
        let overrides = [
            (env::HANDSHAKE, handshake.as_os_str()),
            (env::HOST_DIR, version_dir.as_os_str()),
            // An empty home, so the check loads none of the user's plugins.
            ("REKINDLE_HOME", home.as_os_str()),
        ];
        let verdict = match start(client, &host_in(version_dir), &overrides) {
            Ok(mut child) => {
                let verdict = super::await_report(
                    &handshake,
                    || child.try_wait().ok().flatten().is_none(),
                    || false,
                    CHECK_WAIT,
                );
                let _ = child.kill();
                let _ = child.wait();
                verdict
            }
            Err(e) => Verdict::NoReport(format!("{e:#}")),
        };
        let _ = std::fs::remove_file(&handshake);
        let _ = std::fs::remove_dir_all(&home);
        verdict
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_host_goes_first_and_the_users_preloads_stay() {
            let host = Path::new("/opt/rekindle/1.0.0/host.so");
            assert_eq!(preload_list(host, None), host.as_os_str());
            assert_eq!(
                preload_list(host, Some(OsStr::new("/usr/lib/libmine.so"))),
                OsStr::new("/opt/rekindle/1.0.0/host.so:/usr/lib/libmine.so")
            );
        }
    }
}

#[cfg(unix)]
pub use preload::{PRELOAD, check, open, start};

#[cfg(not(any(windows, unix)))]
pub fn open(
    _client: &Path,
    _version_dir: &Path,
    _report: &Path,
) -> anyhow::Result<crate::launch::Verdict> {
    anyhow::bail!("loading the host by injection isn't available on this platform")
}

#[cfg(not(any(windows, unix)))]
pub fn check(_client: &Path, _version_dir: &Path) -> crate::launch::Verdict {
    crate::launch::Verdict::NoReport("injection isn't available on this platform".into())
}
