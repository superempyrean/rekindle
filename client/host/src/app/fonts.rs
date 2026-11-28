//! A theme's fonts on a phone.
//!
//! The phone's host resolves the font a text node asks for from its own
//! table of the client's families, so a `fontFamily` cell naming another
//! family draws in the client's font. On iOS, rekindle registers the
//! theme's font files with Core Text and answers the host's
//! `+[UIFont fontWithName:size:]` for the client's primary and code
//! families with the theme's faces, a bold face for the bold weights when
//! the theme has one. Android isn't drawn yet.

use std::collections::BTreeMap;

/// The theme's families by the role the client's family plays: `primary`
/// (`gg sans`) and `code` (`gg mono`), each with its font files.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Faces {
    pub(crate) primary: Option<String>,
    pub(crate) code: Option<String>,
}

/// Use `faces` from now on, registering the files in `files` (family,
/// bytes) the first time each is seen. True if the platform draws them.
pub(crate) fn set(faces: &Faces, files: &[(String, std::sync::Arc<[u8]>)]) -> bool {
    imp::set(faces, files)
}

/// The theme's faces from its font tokens' values.
pub(crate) fn faces(values: &BTreeMap<String, String>) -> Faces {
    Faces {
        primary: values
            .get("font-primary")
            .or_else(|| values.get("font-headline"))
            .cloned(),
        code: values.get("font-code").cloned(),
    }
}

#[cfg(not(target_os = "ios"))]
mod imp {
    pub(super) fn set(_: &super::Faces, _: &[(String, std::sync::Arc<[u8]>)]) -> bool {
        false
    }
}

#[cfg(target_os = "ios")]
mod imp {
    use std::collections::{BTreeMap, BTreeSet};
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Id = *mut c_void;
    type Sel = *const c_void;
    type CfRef = *const c_void;

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn object_getClass(obj: Id) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn class_getClassMethod(cls: Id, sel: Sel) -> *mut c_void;
        fn method_setImplementation(m: *mut c_void, imp: *const c_void) -> *const c_void;
        fn objc_msgSend();
        fn CFDataCreate(alloc: CfRef, bytes: *const u8, len: isize) -> CfRef;
        fn CGDataProviderCreateWithCFData(data: CfRef) -> CfRef;
        fn CGFontCreateWithDataProvider(provider: CfRef) -> CfRef;
        fn CTFontManagerRegisterGraphicsFont(font: CfRef, error: *mut CfRef) -> bool;
        fn CGFontCopyPostScriptName(font: CfRef) -> CfRef;
        fn CFStringGetCString(s: CfRef, buf: *mut c_char, len: isize, encoding: u32) -> bool;
    }

    /// The registered faces by family, PostScript names.
    static REGISTERED: Mutex<BTreeMap<String, Vec<String>>> = Mutex::new(BTreeMap::new());
    /// The client's family prefix (lowercase, `ggsans`) to the theme's
    /// PostScript name that answers it.
    static ANSWER: Mutex<Vec<(&'static str, Vec<String>)>> = Mutex::new(Vec::new());
    /// Names the host asked for, logged once each.
    static ASKED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sel(name: &CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// Register one font file. Its PostScript name.
    fn register(bytes: &[u8]) -> Option<String> {
        unsafe {
            let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            if data.is_null() {
                return None;
            }
            let font = CGFontCreateWithDataProvider(CGDataProviderCreateWithCFData(data));
            if font.is_null() {
                return None;
            }
            let mut err: CfRef = std::ptr::null();
            CTFontManagerRegisterGraphicsFont(font, &raw mut err);
            let ps = CGFontCopyPostScriptName(font);
            let mut buf = [0 as c_char; 256];
            if ps.is_null() || !CFStringGetCString(ps, buf.as_mut_ptr(), 256, 0x0800_0100) {
                return None;
            }
            Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        }
    }

    type FontWithName = unsafe extern "C" fn(Id, Sel, Id, f64) -> Id;

    unsafe fn nsstring(s: &str) -> Id {
        let send: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let c = CString::new(s).unwrap_or_default();
        unsafe {
            send(
                objc_getClass(c"NSString".as_ptr()),
                sel(c"stringWithUTF8String:"),
                c.as_ptr(),
            )
        }
    }

    unsafe fn utf8(s: Id) -> String {
        if s.is_null() {
            return String::new();
        }
        let send: unsafe extern "C" fn(Id, Sel) -> *const c_char =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let p = unsafe { send(s, sel(c"UTF8String")) };
        if p.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    /// `+[UIFont fontWithName:size:]`, answering the client's families
    /// with the theme's faces.
    unsafe extern "C" fn font_with_name(cls: Id, cmd: Sel, name: Id, size: f64) -> Id {
        let original: FontWithName =
            unsafe { std::mem::transmute(ORIGINAL.load(Ordering::SeqCst)) };
        let asked = unsafe { utf8(name) };
        {
            let mut seen = lock(&ASKED);
            if seen.len() < 64 && seen.insert(asked.clone()) {
                super::super::log(&format!("fonts: the host asks for {asked:?}"));
            }
        }
        let key = asked.to_ascii_lowercase().replace([' ', '-'], "");
        let bold = key.contains("bold");
        let answer = lock(&ANSWER)
            .iter()
            .find(|(prefix, _)| key.starts_with(prefix))
            .map(|(_, faces)| {
                // A bold face for the client's bold weights, when the theme
                // has one.
                faces
                    .iter()
                    .find(|f| f.to_ascii_lowercase().contains("bold") == bold)
                    .unwrap_or(&faces[0])
                    .clone()
            });
        if let Some(ps) = answer {
            let font = unsafe { original(cls, cmd, nsstring(&ps), size) };
            if !font.is_null() {
                return font;
            }
        }
        unsafe { original(cls, cmd, name, size) }
    }

    fn swizzle() -> bool {
        if ORIGINAL.load(Ordering::SeqCst) != 0 {
            return true;
        }
        unsafe {
            let class = objc_getClass(c"UIFont".as_ptr());
            if class.is_null() {
                return false;
            }
            let m = class_getClassMethod(class, sel(c"fontWithName:size:"));
            if m.is_null() {
                return false;
            }
            let _ = object_getClass;
            let old = method_setImplementation(m, font_with_name as *const c_void);
            ORIGINAL.store(old as usize, Ordering::SeqCst);
        }
        super::super::log("fonts: answering +[UIFont fontWithName:size:]");
        true
    }

    pub(super) fn set(faces: &super::Faces, files: &[(String, std::sync::Arc<[u8]>)]) -> bool {
        if !swizzle() {
            return false;
        }
        let mut registered = lock(&REGISTERED);
        for (family, bytes) in files {
            let names = registered.entry(family.clone()).or_default();
            if let Some(ps) = register(bytes)
                && !names.contains(&ps)
            {
                super::super::log(&format!("fonts: registered {family} as {ps}"));
                names.push(ps);
            }
        }
        // An installed family the theme names, by its own name, when the
        // theme brings no file for it.
        let face = |family: &Option<String>| -> Option<Vec<String>> {
            let f = family.as_ref()?;
            Some(
                registered
                    .get(f)
                    .filter(|n| !n.is_empty())
                    .cloned()
                    .unwrap_or_else(|| vec![f.clone()]),
            )
        };
        let mut answer = Vec::new();
        if let Some(ps) = face(&faces.code) {
            answer.push(("ggmono", ps));
        }
        if let Some(ps) = face(&faces.primary) {
            answer.push(("ggsans", ps));
        }
        *lock(&ANSWER) = answer;
        true
    }
}
