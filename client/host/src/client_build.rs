//! The client build a phone host runs in, named the way the release
//! channel's `builds` section lists it.
//!
//! On Android a build is its version code, the `versionCode` attribute of
//! the base APK's binary manifest. On iOS it is the app bundle's
//! `CFBundleVersion`. Both are read once, when the runtime reports the
//! build to rekindle's settings.

#[cfg(any(target_os = "android", test))]
pub(crate) use manifest::version_code;

/// The platform a build of this host is, as `rekindle_release::builds`
/// names it.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) const PLATFORM: &str = if cfg!(target_os = "ios") {
    "ios"
} else {
    "android"
};

/// The running client's build, or `None` when it can't be read.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn running() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        let manifest = crate::android::apk::manifest()?;
        version_code(&manifest).map(|c| c.to_string())
    }
    #[cfg(target_os = "ios")]
    {
        ios::bundle_version()
    }
}

#[cfg(any(target_os = "android", test))]
mod manifest {
    /// `android:versionCode`'s resource id.
    pub(super) const VERSION_CODE: u32 = 0x0101_021b;
    pub(super) const XML: u16 = 0x0003;
    pub(super) const RESOURCE_MAP: u16 = 0x0180;
    pub(super) const START_ELEMENT: u16 = 0x0102;
    /// `TYPE_INT_DEC` and `TYPE_INT_HEX`.
    const INT_TYPES: [u8; 2] = [0x10, 0x11];

    /// The `versionCode` of a binary (AXML) `AndroidManifest.xml`: the
    /// attribute of its first element whose name maps to `android:versionCode`
    /// in the resource map. `None` when the manifest has none.
    pub(crate) fn version_code(axml: &[u8]) -> Option<u32> {
        let u16_at = |o: usize| Some(u16::from_le_bytes(axml.get(o..o + 2)?.try_into().ok()?));
        let u32_at = |o: usize| Some(u32::from_le_bytes(axml.get(o..o + 4)?.try_into().ok()?));
        if u16_at(0)? != XML {
            return None;
        }
        let mut map: Vec<u32> = Vec::new();
        let mut at = usize::from(u16_at(2)?);
        while at + 8 <= axml.len() {
            let kind = u16_at(at)?;
            let header = usize::from(u16_at(at + 2)?);
            let size = u32_at(at + 4)? as usize;
            if size < 8 {
                return None;
            }
            match kind {
                RESOURCE_MAP => {
                    map = (at + header..at + size)
                        .step_by(4)
                        .map(u32_at)
                        .collect::<Option<_>>()?;
                }
                START_ELEMENT => {
                    // The element's fields follow its 16-byte node header: the
                    // namespace and name, then where its attributes start, how
                    // big each is and how many there are.
                    let body = at + header;
                    let start = usize::from(u16_at(body + 8)?);
                    let each = usize::from(u16_at(body + 10)?);
                    let count = usize::from(u16_at(body + 12)?);
                    for i in 0..count {
                        let a = body + start + i * each;
                        let name = u32_at(a + 4)? as usize;
                        let kind = *axml.get(a + 15)?;
                        if map.get(name) == Some(&VERSION_CODE) && INT_TYPES.contains(&kind) {
                            return u32_at(a + 16);
                        }
                    }
                    // Only the manifest element carries it.
                    return None;
                }
                _ => {}
            }
            at += size;
        }
        None
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use std::ffi::{CStr, c_char, c_void};

    type Id = *mut c_void;
    type Sel = *const c_void;

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }

    /// `[[NSBundle mainBundle] objectForInfoDictionaryKey:@"CFBundleVersion"]`.
    pub(super) fn bundle_version() -> Option<String> {
        // SAFETY: each send's signature is the method's, and every object
        // is checked for nil before it is used.
        unsafe {
            let send0: unsafe extern "C" fn(Id, Sel) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let send1: unsafe extern "C" fn(Id, Sel, *const c_void) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let text: unsafe extern "C" fn(Id, Sel) -> *const c_char =
                std::mem::transmute(objc_msgSend as *const ());
            let sel = |name: &CStr| sel_registerName(name.as_ptr());
            let bundle = send0(objc_getClass(c"NSBundle".as_ptr()), sel(c"mainBundle"));
            let key = send1(
                objc_getClass(c"NSString".as_ptr()),
                sel(c"stringWithUTF8String:"),
                c"CFBundleVersion".as_ptr().cast(),
            );
            if bundle.is_null() || key.is_null() {
                return None;
            }
            let value = send1(bundle, sel(c"objectForInfoDictionaryKey:"), key.cast());
            if value.is_null() {
                return None;
            }
            let p = text(value, sel(c"UTF8String"));
            (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::manifest::{RESOURCE_MAP, START_ELEMENT, VERSION_CODE, XML};
    use super::version_code;

    /// A manifest with a string pool, a resource map naming string 1
    /// `versionCode`, and a `<manifest>` element with two attributes.
    fn manifest(code: u32) -> Vec<u8> {
        // A chunk: its type, header size and total size, then `rest`, which
        // holds the rest of the header and the body.
        let chunk = |b: &mut Vec<u8>, kind: u16, header: u16, rest: &[u8]| {
            b.extend(kind.to_le_bytes());
            b.extend(header.to_le_bytes());
            b.extend((8 + rest.len() as u32).to_le_bytes());
            b.extend(rest);
        };
        let mut file = Vec::new();
        chunk(&mut file, 0x0001, 28, &[0; 20]);
        let map: Vec<u8> = [0x0101_021cu32, VERSION_CODE]
            .iter()
            .flat_map(|id| id.to_le_bytes())
            .collect();
        chunk(&mut file, RESOURCE_MAP, 8, &map);
        let mut el = vec![0u8; 8]; // line number, comment
        el.extend(u32::MAX.to_le_bytes()); // namespace
        el.extend(5u32.to_le_bytes()); // name
        el.extend(20u16.to_le_bytes()); // attributes start
        el.extend(20u16.to_le_bytes()); // attribute size
        el.extend(2u16.to_le_bytes()); // attribute count
        el.extend([0; 6]);
        for (name, kind, data) in [(0u32, 0x03u8, 7u32), (1, 0x10, code)] {
            el.extend(u32::MAX.to_le_bytes());
            el.extend(name.to_le_bytes());
            el.extend(u32::MAX.to_le_bytes());
            el.extend(8u16.to_le_bytes());
            el.push(0);
            el.push(kind);
            el.extend(data.to_le_bytes());
        }
        chunk(&mut file, START_ELEMENT, 16, &el);
        let mut b = Vec::new();
        chunk(&mut b, XML, 8, &file);
        b
    }

    #[test]
    fn the_version_code_is_the_manifest_attribute_the_map_names() {
        assert_eq!(version_code(&manifest(357_206)), Some(357_206));
        assert_eq!(version_code(b"not a manifest"), None);
        let mut cut = manifest(1);
        cut.truncate(cut.len() - 6);
        assert_eq!(version_code(&cut), None);
    }

    /// The manifests of builds extracted under `H:\phoenix-apk`, when they
    /// are on disk.
    #[test]
    fn each_build_on_disk_reads_its_own_version_code() {
        let mut seen = 0;
        for build in ["357201", "357205", "357206"] {
            let Ok(b) = std::fs::read(format!(r"H:\phoenix-apk\{build}\AndroidManifest.xml"))
            else {
                continue;
            };
            assert_eq!(
                version_code(&b).map(|c| c.to_string()).as_deref(),
                Some(build)
            );
            seen += 1;
        }
        if seen == 0 {
            eprintln!("no extracted manifest under H:\\phoenix-apk; skipped");
        }
    }
}
