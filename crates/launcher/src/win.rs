//! The few Windows pieces an installer needs, called directly: message
//! boxes, the "open file" dialog, the per-user Add/Remove Programs entry,
//! and starting a program through Explorer.
//!
//! Nothing here starts anything automatically: no Run key, no scheduled
//! task, no service. The uninstall entry is how Windows lists the program
//! so the user can remove it.

use std::path::{Path, PathBuf};

use anyhow::Result;

/// The per-user uninstall entry's key, under `HKEY_CURRENT_USER`.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\rekindle";

/// The uninstall entry of the install this program works on: [`UNINSTALL_KEY`]
/// for the usual install, none for one `$REKINDLE_INSTALL_ROOT` moves. A
/// scratch or test install then leaves the real install's entry alone.
pub fn uninstall_key() -> Option<&'static str> {
    uninstall_key_for(std::env::var_os(rekindle_install::ROOT_ENV).as_deref())
}

/// [`uninstall_key`], given `$REKINDLE_INSTALL_ROOT`.
pub fn uninstall_key_for(root_override: Option<&std::ffi::OsStr>) -> Option<&'static str> {
    match root_override {
        Some(r) if !r.is_empty() => None,
        _ => Some(UNINSTALL_KEY),
    }
}

/// The `DisplayVersion` to write to an uninstall entry that shows `shown`
/// (`None` if there is no entry), for an install whose current version is
/// `current`. `None` if there is nothing to write: no entry, no current
/// version, or the entry shows it already.
pub fn version_to_show<'a>(shown: Option<&str>, current: Option<&'a str>) -> Option<&'a str> {
    match (shown, current) {
        (Some(s), Some(c)) if s != c => Some(c),
        _ => None,
    }
}

/// The `ShowWindow` command for a window opened the usual way.
pub const SW_SHOWNORMAL: i32 = 1;

/// The button a message box was closed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Cancel,
}

/// The icon of a message box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Info,
    Warning,
    Error,
}

/// What the uninstall entry says.
pub struct UninstallEntry<'a> {
    pub version: &'a str,
    pub root: &'a Path,
    pub exe: &'a Path,
    pub size_kb: u32,
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
mod imp {
    use super::{Answer, Icon, Path, PathBuf, Result, UninstallEntry};
    use std::ffi::c_void;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    use anyhow::{Context, bail};

    type Hkey = *mut c_void;
    /// A COM interface pointer: a pointer to the object's vtable pointer.
    type Obj = *mut *const usize;

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);

    const CLSID_SHELL_WINDOWS: Guid = Guid(
        0x9ba0_5972,
        0xf6a8,
        0x11cf,
        [0xa4, 0x42, 0x00, 0xa0, 0xc9, 0x0a, 0x8f, 0x39],
    );
    const IID_ISHELL_WINDOWS: Guid = Guid(
        0x85cb_6900,
        0x4d95,
        0x11cf,
        [0x96, 0x0c, 0x00, 0x80, 0xc7, 0xf4, 0xee, 0x85],
    );
    const IID_ISERVICE_PROVIDER: Guid = Guid(
        0x6d51_40c1,
        0x7436,
        0x11ce,
        [0x80, 0x34, 0x00, 0xaa, 0x00, 0x60, 0x09, 0xfa],
    );
    const SID_STOP_LEVEL_BROWSER: Guid = Guid(
        0x4c96_be40,
        0x915c,
        0x11cf,
        [0x99, 0xd3, 0x00, 0xaa, 0x00, 0x4a, 0xe8, 0x37],
    );
    const IID_ISHELL_BROWSER: Guid = Guid(0x0002_14e2, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_IDISPATCH: Guid = Guid(0x0002_0400, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_ISHELL_FOLDER_VIEW_DUAL: Guid = Guid(
        0xe7a1_af80,
        0x4d96,
        0x11cf,
        [0x96, 0x0c, 0x00, 0x80, 0xc7, 0xf4, 0xee, 0x85],
    );
    const IID_ISHELL_DISPATCH2: Guid = Guid(
        0xa4c6_892c,
        0x3ba9,
        0x11d2,
        [0x9d, 0xea, 0x00, 0xc0, 0x4f, 0xb1, 0x61, 0x62],
    );
    const CLSID_SHELL_LINK: Guid = Guid(0x0002_1401, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_ISHELL_LINK_W: Guid = Guid(0x0002_14f9, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_IPERSIST_FILE: Guid = Guid(0x0000_010b, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
    const CLSCTX_INPROC_SERVER: u32 = 0x1;

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_LOCAL_SERVER: u32 = 0x4;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const MB_YESNO: u32 = 0x4;
    const MB_YESNOCANCEL: u32 = 0x3;
    const MB_ICONQUESTION: u32 = 0x20;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    const IDYES: i32 = 6;
    const IDNO: i32 = 7;
    const OFN_NOCHANGEDIR: u32 = 0x8;
    const OFN_PATHMUSTEXIST: u32 = 0x800;
    const OFN_FILEMUSTEXIST: u32 = 0x1000;
    const OFN_EXPLORER: u32 = 0x8_0000;
    const KEY_WRITE: u32 = 0x2_0006;
    const KEY_READ: u32 = 0x2_0019;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;
    const PROCESS_IMAGE_LOAD_POLICY: i32 = 10;
    const PREFER_SYSTEM32_IMAGES: u32 = 0x4;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessMitigationPolicy(
            process: *mut c_void,
            policy: i32,
            buffer: *mut u32,
            size: usize,
        ) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            ctx: u32,
            iid: *const Guid,
            out: *mut Obj,
        ) -> i32;
    }
    #[link(name = "oleaut32")]
    unsafe extern "system" {
        fn SysAllocString(s: *const u16) -> *mut u16;
        fn SysFreeString(s: *mut u16);
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegCreateKeyExW(
            key: Hkey,
            sub: *const u16,
            r: u32,
            class: *const u16,
            opts: u32,
            sam: u32,
            sec: *mut c_void,
            out: *mut Hkey,
            disp: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: Hkey,
            name: *const u16,
            r: u32,
            kind: u32,
            data: *const u8,
            len: u32,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
        fn RegDeleteTreeW(key: Hkey, sub: *const u16) -> i32;
        fn RegOpenKeyExW(key: Hkey, sub: *const u16, opts: u32, sam: u32, out: *mut Hkey) -> i32;
        fn RegDeleteValueW(key: Hkey, name: *const u16) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            name: *const u16,
            r: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            len: *mut u32,
        ) -> i32;
    }
    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }

    /// `s` as a NUL-terminated UTF-16 string.
    fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain([0]).collect()
    }

    fn hkcu() -> Hkey {
        // HKEY_CURRENT_USER is ((HKEY)(LONG)0x80000001): sign-extended.
        0x8000_0001u32 as i32 as isize as Hkey
    }

    /// Join COM on this thread as a single-threaded apartment.
    fn co_initialize() {
        // SAFETY: the reserved argument must be null, and is. The result is
        // ignored: COM is either initialized here now or was already.
        unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
    }

    /// Write to the terminal that started this windowed program, unless its
    /// output already goes somewhere (a pipe, a file). `--check` and the
    /// other command-line uses print to it.
    pub fn attach_console() {
        // SAFETY: both calls take only a constant and touch no memory of ours.
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }

    fn message(title: &str, text: &str, kind: u32) -> i32 {
        let (t, c) = (wide(text), wide(title));
        // SAFETY: `t` and `c` are NUL-terminated and outlive the call; a null
        // owner window is allowed.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                t.as_ptr(),
                c.as_ptr(),
                kind | MB_SETFOREGROUND,
            )
        }
    }

    /// A message box with an OK button.
    pub fn tell(title: &str, text: &str, icon: Icon) {
        let icon = match icon {
            Icon::Info => 0x40,
            Icon::Warning => 0x30,
            Icon::Error => 0x10,
        };
        message(title, text, icon);
    }

    /// A question with Yes and No buttons, and Cancel if `cancel`.
    pub fn ask(title: &str, text: &str, cancel: bool) -> Answer {
        let buttons = if cancel { MB_YESNOCANCEL } else { MB_YESNO };
        match message(title, text, MB_ICONQUESTION | buttons) {
            IDYES => Answer::Yes,
            IDNO => Answer::No,
            _ => Answer::Cancel,
        }
    }

    #[repr(C)]
    struct OpenFileNameW {
        struct_size: u32,
        owner: *mut c_void,
        instance: *mut c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_cust_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        def_ext: *const u16,
        cust_data: isize,
        hook: *mut c_void,
        template_name: *const u16,
        reserved_ptr: *mut c_void,
        reserved: u32,
        flags_ex: u32,
    }

    /// The "open file" dialog for a program (`*.exe`). `None` if the user
    /// cancelled.
    pub fn pick_program(title: &str) -> Option<PathBuf> {
        let filter: Vec<u16> = "Programs (*.exe)"
            .encode_utf16()
            .chain([0])
            .chain("*.exe".encode_utf16())
            .chain([0, 0])
            .collect();
        let title = wide(title);
        let mut file = vec![0u16; 4096];
        let mut ofn = OpenFileNameW {
            struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            owner: std::ptr::null_mut(),
            instance: std::ptr::null_mut(),
            filter: filter.as_ptr(),
            custom_filter: std::ptr::null_mut(),
            max_cust_filter: 0,
            filter_index: 1,
            file: file.as_mut_ptr(),
            max_file: file.len() as u32,
            file_title: std::ptr::null_mut(),
            max_file_title: 0,
            initial_dir: std::ptr::null(),
            title: title.as_ptr(),
            flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            file_offset: 0,
            file_extension: 0,
            def_ext: std::ptr::null(),
            cust_data: 0,
            hook: std::ptr::null_mut(),
            template_name: std::ptr::null(),
            reserved_ptr: std::ptr::null_mut(),
            reserved: 0,
            flags_ex: 0,
        };
        co_initialize();
        // SAFETY: every pointer in `ofn` points into a buffer that outlives
        // the call; the dialog writes at most `max_file` units into `file`.
        if unsafe { GetOpenFileNameW(&raw mut ofn) } == 0 {
            return None;
        }
        let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        Some(PathBuf::from(std::ffi::OsString::from_wide(&file[..len])))
    }

    fn check(hr: i32, what: &str) -> Result<()> {
        if hr < 0 {
            bail!("{what} failed ({:#x})", hr as u32);
        }
        Ok(())
    }

    fn set_value(key: Hkey, name: &str, kind: u32, data: &[u8]) -> Result<()> {
        let n = wide(name);
        // SAFETY: `key` is open for writing, `n` is NUL-terminated, and
        // `data` holds `data.len()` bytes; all outlive the call.
        let rc =
            unsafe { RegSetValueExW(key, n.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
        if rc != 0 {
            bail!("writing registry value {name} failed ({rc})");
        }
        Ok(())
    }

    fn set_str(key: Hkey, name: &str, value: &str) -> Result<()> {
        let w: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
        set_value(key, name, REG_SZ, &w)
    }

    fn set_dword(key: Hkey, name: &str, value: u32) -> Result<()> {
        set_value(key, name, REG_DWORD, &value.to_le_bytes())
    }

    /// Write the Add/Remove Programs entry at `key` (normally [`UNINSTALL_KEY`]).
    ///
    /// [`UNINSTALL_KEY`]: super::UNINSTALL_KEY
    pub fn write_uninstall_entry(key: &str, e: &UninstallEntry) -> Result<()> {
        let sub = wide(key);
        let mut h: Hkey = std::ptr::null_mut();
        // SAFETY: `sub` is NUL-terminated and outlives the call, `h` is an
        // out-pointer, and the optional arguments are null.
        let rc = unsafe {
            RegCreateKeyExW(
                hkcu(),
                sub.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null_mut(),
                &raw mut h,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            bail!("creating the uninstall entry failed ({rc})");
        }
        let exe = e.exe.display().to_string();
        let result = (|| {
            set_str(h, "DisplayName", "rekindle")?;
            set_str(h, "DisplayVersion", e.version)?;
            set_str(h, "Publisher", "rekindle")?;
            set_str(h, "InstallLocation", &e.root.display().to_string())?;
            set_str(h, "DisplayIcon", &exe)?;
            set_str(h, "UninstallString", &format!("\"{exe}\" --uninstall"))?;
            set_dword(h, "NoModify", 1)?;
            set_dword(h, "NoRepair", 1)?;
            set_dword(h, "EstimatedSize", e.size_kb)
        })();
        // SAFETY: `h` was opened above and is closed once.
        unsafe { RegCloseKey(h) };
        result
    }

    /// The `DisplayVersion` of the entry at `key`, if the entry exists.
    pub fn uninstall_entry_version(key: &str) -> Option<String> {
        let sub = wide(key);
        let name = wide("DisplayVersion");
        let mut h: Hkey = std::ptr::null_mut();
        let mut buf = [0u16; 128];
        let mut len = std::mem::size_of_val(&buf) as u32;
        let mut kind = 0u32;
        // SAFETY: `sub` and `name` are NUL-terminated and outlive the calls;
        // the query writes at most `len` bytes into `buf`; `h` is closed if
        // it opened.
        let rc = unsafe {
            if RegOpenKeyExW(hkcu(), sub.as_ptr(), 0, KEY_READ, &raw mut h) != 0 {
                return None;
            }
            let rc = RegQueryValueExW(
                h,
                name.as_ptr(),
                std::ptr::null_mut(),
                &raw mut kind,
                buf.as_mut_ptr().cast(),
                &raw mut len,
            );
            RegCloseKey(h);
            rc
        };
        if rc != 0 || kind != REG_SZ {
            return None;
        }
        let units = &buf[..(len as usize / 2).min(buf.len())];
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    /// Set the `DisplayVersion` of the existing entry at `key`.
    pub fn set_uninstall_entry_version(key: &str, version: &str) -> Result<()> {
        let sub = wide(key);
        let mut h: Hkey = std::ptr::null_mut();
        // SAFETY: `sub` is NUL-terminated and outlives the call; `h` is an
        // out-pointer, closed below.
        let rc = unsafe { RegOpenKeyExW(hkcu(), sub.as_ptr(), 0, KEY_WRITE, &raw mut h) };
        if rc != 0 {
            bail!("opening the uninstall entry failed ({rc})");
        }
        let result = set_str(h, "DisplayVersion", version);
        // SAFETY: `h` was opened above and is closed once.
        unsafe { RegCloseKey(h) };
        result
    }

    /// Whether the entry at `key` exists.
    pub fn uninstall_entry_exists(key: &str) -> bool {
        let sub = wide(key);
        let mut h: Hkey = std::ptr::null_mut();
        // SAFETY: `sub` is NUL-terminated and outlives the call; `h` is an
        // out-pointer, closed below if the key opened.
        unsafe {
            let rc = RegOpenKeyExW(hkcu(), sub.as_ptr(), 0, KEY_READ, &raw mut h);
            if rc == 0 {
                RegCloseKey(h);
            }
            rc == 0
        }
    }

    /// Remove the entry at `key`, if it exists.
    pub fn remove_uninstall_entry(key: &str) {
        let sub = wide(key);
        // SAFETY: `sub` is NUL-terminated and outlives the call. A missing key
        // is the result wanted, so the status is ignored.
        unsafe { RegDeleteTreeW(hkcu(), sub.as_ptr()) };
    }

    /// Whether this process loads DLLs from System32 before a program's own
    /// directory (`PreferSystem32Images`). It is inherited from the process
    /// that started this one: browsers run with it, so a setup opened from
    /// the browser's downloads has it, and so does every client it starts.
    pub fn prefers_system32() -> bool {
        let mut policy = 0u32;
        // SAFETY: the image load policy is one `u32`, and `policy` is one.
        let ok = unsafe {
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                PROCESS_IMAGE_LOAD_POLICY,
                &raw mut policy,
                std::mem::size_of::<u32>(),
            )
        };
        ok != 0 && policy & PREFER_SYSTEM32_IMAGES != 0
    }

    /// A COM interface this module holds one reference to, released on drop.
    struct Com(Obj);

    impl Com {
        /// Call `get` with an out-pointer for an interface, and take the
        /// reference it returns. `what` names the call in an error.
        fn take(what: &str, get: impl FnOnce(*mut Obj) -> i32) -> Result<Com> {
            let mut obj: Obj = std::ptr::null_mut();
            check(get(&raw mut obj), what)?;
            if obj.is_null() {
                bail!("{what} returned nothing");
            }
            Ok(Com(obj))
        }

        /// The method at `index` of the interface's vtable.
        ///
        /// # Safety
        ///
        /// The interface's vtable has a method of type `T` at `index`.
        unsafe fn method<T: Copy>(&self, index: usize) -> T {
            // SAFETY: `self.0` is a live interface pointer, so it points at
            // the object's vtable pointer, and the caller vouches for the
            // slot's type.
            unsafe { std::mem::transmute_copy::<usize, T>(&*(*self.0).add(index)) }
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            type Release = unsafe extern "system" fn(Obj) -> u32;
            // SAFETY: `IUnknown::Release` is slot 2 of every COM vtable, and
            // `Com` owns the one reference it releases.
            unsafe { self.method::<Release>(2)(self.0) };
        }
    }

    /// A `BSTR`, freed on drop.
    struct Bstr(*mut u16);

    impl Bstr {
        fn new(s: &[u16]) -> Bstr {
            // SAFETY: `s` is NUL-terminated (from `wide`).
            Bstr(unsafe { SysAllocString(s.as_ptr()) })
        }
    }

    impl Drop for Bstr {
        fn drop(&mut self) {
            // SAFETY: `self.0` came from `SysAllocString` and is freed once.
            unsafe { SysFreeString(self.0) };
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Variant {
        vt: u16,
        reserved: [u16; 3],
        value: [usize; 2],
    }

    impl Variant {
        const EMPTY: Variant = Variant {
            vt: 0,
            reserved: [0; 3],
            value: [0; 2],
        };
        const VT_I4: u16 = 3;
        const VT_BSTR: u16 = 8;

        fn bstr(s: &Bstr) -> Variant {
            Variant {
                vt: Self::VT_BSTR,
                reserved: [0; 3],
                value: [s.0 as usize, 0],
            }
        }

        fn int(i: i32) -> Variant {
            Variant {
                vt: Self::VT_I4,
                reserved: [0; 3],
                value: [i as u32 as usize, 0],
            }
        }
    }

    /// Start `program` with `args` through the desktop's Explorer, as if the
    /// user had opened it there: it doesn't inherit this process's
    /// mitigations (see [`prefers_system32`]). `show` is a `ShowWindow`
    /// command. Returns once Explorer has been asked; there is no handle to
    /// wait on.
    pub fn start_through_explorer(program: &Path, args: &str, show: i32) -> Result<()> {
        type Qi = unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> i32;
        type FindWindowSw = unsafe extern "system" fn(
            Obj,
            *const Variant,
            *const Variant,
            i32,
            *mut i32,
            i32,
            *mut Obj,
        ) -> i32;
        type QueryService =
            unsafe extern "system" fn(Obj, *const Guid, *const Guid, *mut Obj) -> i32;
        type QueryActiveShellView = unsafe extern "system" fn(Obj, *mut Obj) -> i32;
        type GetItemObject = unsafe extern "system" fn(Obj, u32, *const Guid, *mut Obj) -> i32;
        type GetApplication = unsafe extern "system" fn(Obj, *mut Obj) -> i32;
        type ShellExecute =
            unsafe extern "system" fn(Obj, *mut u16, Variant, Variant, Variant, Variant) -> i32;
        const SWC_DESKTOP: i32 = 8;
        const SWFO_NEEDDISPATCH: i32 = 1;
        const SVGIO_BACKGROUND: u32 = 0;

        let file = Bstr::new(&wide(program));
        let args = Bstr::new(&wide(args));
        let dir = Bstr::new(&wide(program.parent().unwrap_or(Path::new("."))));
        co_initialize();
        // The vtable slots below are the documented ones of each interface:
        // IShellWindows, IServiceProvider, IShellBrowser, IShellView,
        // IShellFolderViewDual and IShellDispatch2. Every out-pointer is a
        // local the call fills.
        let windows = Com::take("finding Explorer", |out| {
            // SAFETY: the CLSID and IID are ShellWindows' and IShellWindows'.
            unsafe {
                CoCreateInstance(
                    &CLSID_SHELL_WINDOWS,
                    std::ptr::null_mut(),
                    CLSCTX_LOCAL_SERVER,
                    &IID_ISHELL_WINDOWS,
                    out,
                )
            }
        })?;
        let mut hwnd = 0i32;
        let mut desktop: Obj = std::ptr::null_mut();
        // SAFETY: `FindWindowSW` is slot 15 of IShellWindows.
        let hr = unsafe {
            windows.method::<FindWindowSw>(15)(
                windows.0,
                &Variant::EMPTY,
                &Variant::EMPTY,
                SWC_DESKTOP,
                &raw mut hwnd,
                SWFO_NEEDDISPATCH,
                &raw mut desktop,
            )
        };
        check(hr, "finding the desktop")?;
        if desktop.is_null() {
            bail!("Explorer isn't running");
        }
        let desktop = Com(desktop);
        let services = Com::take("IServiceProvider", |out| {
            // SAFETY: `QueryInterface` is slot 0 of every interface.
            unsafe { desktop.method::<Qi>(0)(desktop.0, &IID_ISERVICE_PROVIDER, out) }
        })?;
        let browser = Com::take("IShellBrowser", |out| {
            // SAFETY: `QueryService` is slot 3 of IServiceProvider.
            unsafe {
                services.method::<QueryService>(3)(
                    services.0,
                    &SID_STOP_LEVEL_BROWSER,
                    &IID_ISHELL_BROWSER,
                    out,
                )
            }
        })?;
        let view = Com::take("IShellBrowser::QueryActiveShellView", |out| {
            // SAFETY: `QueryActiveShellView` is slot 15 of IShellBrowser.
            unsafe { browser.method::<QueryActiveShellView>(15)(browser.0, out) }
        })?;
        let background = Com::take("IShellView::GetItemObject", |out| {
            // SAFETY: `GetItemObject` is slot 15 of IShellView.
            unsafe {
                view.method::<GetItemObject>(15)(view.0, SVGIO_BACKGROUND, &IID_IDISPATCH, out)
            }
        })?;
        let folder = Com::take("IShellFolderViewDual", |out| {
            // SAFETY: `QueryInterface` is slot 0 of every interface.
            unsafe { background.method::<Qi>(0)(background.0, &IID_ISHELL_FOLDER_VIEW_DUAL, out) }
        })?;
        let app = Com::take("IShellFolderViewDual::get_Application", |out| {
            // SAFETY: `get_Application` is slot 7 of IShellFolderViewDual.
            unsafe { folder.method::<GetApplication>(7)(folder.0, out) }
        })?;
        let shell = Com::take("IShellDispatch2", |out| {
            // SAFETY: `QueryInterface` is slot 0 of every interface.
            unsafe { app.method::<Qi>(0)(app.0, &IID_ISHELL_DISPATCH2, out) }
        })?;
        // SAFETY: `ShellExecute` is slot 31 of IShellDispatch2. The strings
        // are BSTRs that outlive the call.
        let hr = unsafe {
            shell.method::<ShellExecute>(31)(
                shell.0,
                file.0,
                Variant::bstr(&args),
                Variant::bstr(&dir),
                Variant::EMPTY,
                Variant::int(show),
            )
        };
        check(hr, "IShellDispatch2::ShellExecute")
    }

    /// The per-user Start Menu `Programs` folder, where a shortcut goes.
    pub fn start_menu_programs() -> Option<PathBuf> {
        std::env::var_os("APPDATA")
            .filter(|a| !a.is_empty())
            .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs"))
    }

    /// Write a `.lnk` shortcut at `link` that runs `target` with `args`, its
    /// icon taken from `icon` (the target itself, normally). The parent
    /// directory is created. Used for the client's shortcut when rekindle
    /// loads by injection and so is in the launch path.
    pub fn create_shortcut(
        link: &Path,
        target: &Path,
        args: &str,
        description: &str,
        icon: &Path,
    ) -> Result<()> {
        type SetString = unsafe extern "system" fn(Obj, *const u16) -> i32;
        type SetIcon = unsafe extern "system" fn(Obj, *const u16, i32) -> i32;
        type Qi = unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> i32;
        type Save = unsafe extern "system" fn(Obj, *const u16, i32) -> i32;
        // IShellLinkW slots: SetPath 20, SetArguments 11, SetDescription 7,
        // SetWorkingDirectory 9, SetIconLocation 17. IPersistFile::Save 6.
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        co_initialize();
        let shell_link = Com::take("creating a shell link", |out| {
            // SAFETY: the CLSID and IID are ShellLink's and IShellLinkW's.
            unsafe {
                CoCreateInstance(
                    &CLSID_SHELL_LINK,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ISHELL_LINK_W,
                    out,
                )
            }
        })?;
        let target_w = wide(target);
        let args_w = wide(args);
        let desc_w = wide(description);
        let icon_w = wide(icon);
        let dir_w = wide(target.parent().unwrap_or(Path::new(".")));
        // SAFETY: each is a documented IShellLinkW slot taking one
        // NUL-terminated string that outlives the call.
        unsafe {
            check(
                shell_link.method::<SetString>(20)(shell_link.0, target_w.as_ptr()),
                "IShellLinkW::SetPath",
            )?;
            check(
                shell_link.method::<SetString>(11)(shell_link.0, args_w.as_ptr()),
                "IShellLinkW::SetArguments",
            )?;
            check(
                shell_link.method::<SetString>(7)(shell_link.0, desc_w.as_ptr()),
                "IShellLinkW::SetDescription",
            )?;
            check(
                shell_link.method::<SetString>(9)(shell_link.0, dir_w.as_ptr()),
                "IShellLinkW::SetWorkingDirectory",
            )?;
            check(
                shell_link.method::<SetIcon>(17)(shell_link.0, icon_w.as_ptr(), 0),
                "IShellLinkW::SetIconLocation",
            )?;
        }
        let persist = Com::take("IPersistFile", |out| {
            // SAFETY: `QueryInterface` is slot 0 of every interface.
            unsafe { shell_link.method::<Qi>(0)(shell_link.0, &IID_IPERSIST_FILE, out) }
        })?;
        let link_w = wide(link);
        // SAFETY: `Save` is slot 6 of IPersistFile; `link_w` is a
        // NUL-terminated path that outlives the call, remembered (TRUE).
        let hr = unsafe { persist.method::<Save>(6)(persist.0, link_w.as_ptr(), 1) };
        check(hr, "IPersistFile::Save")
    }

    /// The per-user "run at login" key.
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// rekindle's value name under it.
    const RUN_VALUE: &str = "rekindle";

    /// Turn starting the client at login on or off, by writing or removing
    /// rekindle's value under the per-user `Run` key. `command` is what runs.
    pub fn set_run_on_login(on: bool, command: &str) -> Result<()> {
        let sub = wide(RUN_KEY);
        let mut h: Hkey = std::ptr::null_mut();
        // SAFETY: `sub` is NUL-terminated and outlives the call; `h` is an
        // out-pointer, closed below.
        let rc = unsafe {
            RegCreateKeyExW(
                hkcu(),
                sub.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null_mut(),
                &raw mut h,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            bail!("opening the Run key failed ({rc})");
        }
        let result = if on {
            set_str(h, RUN_VALUE, command)
        } else {
            let name = wide(RUN_VALUE);
            // SAFETY: `h` is open for writing; a missing value is the goal.
            unsafe { RegDeleteValueW(h, name.as_ptr()) };
            Ok(())
        };
        // SAFETY: `h` was opened above and is closed once.
        unsafe { RegCloseKey(h) };
        result
    }

    /// Whether rekindle's "run at login" value is set.
    pub fn runs_on_login() -> bool {
        let sub = wide(RUN_KEY);
        let name = wide(RUN_VALUE);
        let mut h: Hkey = std::ptr::null_mut();
        // SAFETY: NUL-terminated strings that outlive the calls; `h` closed if
        // opened; the value's data is not read, only its presence.
        unsafe {
            if RegOpenKeyExW(hkcu(), sub.as_ptr(), 0, KEY_READ, &raw mut h) != 0 {
                return false;
            }
            let rc = RegQueryValueExW(
                h,
                name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            RegCloseKey(h);
            rc == 0
        }
    }
}

#[cfg(not(windows))]
pub use other::*;

#[cfg(not(windows))]
mod other {
    use anyhow::bail;

    use super::{Answer, Icon, Path, PathBuf, Result, UninstallEntry};

    pub fn attach_console() {}

    pub fn tell(title: &str, text: &str, _icon: Icon) {
        eprintln!("{title}: {text}");
    }

    pub fn ask(title: &str, text: &str, _cancel: bool) -> Answer {
        eprintln!("{title}: {text} (no dialogs on this platform: answering no)");
        Answer::No
    }

    pub fn pick_program(_title: &str) -> Option<PathBuf> {
        None
    }

    pub fn write_uninstall_entry(_key: &str, _e: &UninstallEntry) -> Result<()> {
        bail!("the uninstall entry is Windows-only")
    }

    pub fn uninstall_entry_version(_key: &str) -> Option<String> {
        None
    }

    pub fn set_uninstall_entry_version(_key: &str, _version: &str) -> Result<()> {
        bail!("the uninstall entry is Windows-only")
    }

    pub fn uninstall_entry_exists(_key: &str) -> bool {
        false
    }

    pub fn remove_uninstall_entry(_key: &str) {}

    pub fn prefers_system32() -> bool {
        false
    }

    pub fn start_through_explorer(_program: &Path, _args: &str, _show: i32) -> Result<()> {
        bail!("Explorer is Windows-only")
    }

    pub fn start_menu_programs() -> Option<PathBuf> {
        None
    }

    pub fn create_shortcut(
        _link: &Path,
        _target: &Path,
        _args: &str,
        _description: &str,
        _icon: &Path,
    ) -> Result<()> {
        bail!("shortcuts are Windows-only")
    }

    pub fn set_run_on_login(_on: bool, _command: &str) -> Result<()> {
        bail!("the Run key is Windows-only")
    }

    pub fn runs_on_login() -> bool {
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Run under a parent with `PreferSystem32Images` (a browser): the
    /// program Explorer starts doesn't have it. Ignored by default, since it
    /// needs that parent; the program it starts is hidden.
    #[test]
    #[ignore = "needs a parent that prefers System32 images"]
    fn a_program_started_through_explorer_drops_the_system32_preference() {
        const SW_HIDE: i32 = 0;
        assert!(
            prefers_system32(),
            "run this under a parent that prefers System32 images"
        );
        let out =
            std::env::temp_dir().join(format!("rekindle-explorer-test-{}", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let script = format!(
            "-NoProfile -Command \"(Get-ProcessMitigation -Id $PID).ImageLoad.PreferSystem32 | Out-File -Encoding ascii '{}'\"",
            out.display()
        );
        let ps = Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
        start_through_explorer(ps, &script, SW_HIDE).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let got = loop {
            if let Ok(s) = std::fs::read_to_string(&out)
                && !s.trim().is_empty()
            {
                break s;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the program Explorer started didn't write {}",
                out.display()
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let _ = std::fs::remove_file(&out);
        assert_eq!(got.trim(), "OFF");
    }
}

#[cfg(test)]
mod uninstall_key_tests {
    use std::ffi::OsStr;

    use super::{UNINSTALL_KEY, uninstall_key_for, version_to_show};

    #[test]
    fn the_entry_shows_the_current_version() {
        assert_eq!(
            version_to_show(Some("0.1.9"), Some("0.1.13")),
            Some("0.1.13")
        );
        assert_eq!(version_to_show(Some("0.1.13"), Some("0.1.13")), None);
        assert_eq!(version_to_show(None, Some("0.1.13")), None);
        assert_eq!(version_to_show(Some("0.1.9"), None), None);
    }

    #[test]
    fn only_the_usual_install_writes_the_uninstall_entry() {
        assert_eq!(uninstall_key_for(None), Some(UNINSTALL_KEY));
        assert_eq!(uninstall_key_for(Some(OsStr::new(""))), Some(UNINSTALL_KEY));
        assert_eq!(
            uninstall_key_for(Some(OsStr::new(r"C:\scratch\root"))),
            None
        );
    }
}
