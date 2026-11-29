//! Classes in an Android app's dex files, found by the shape of a method.
//!
//! The app's own classes are renamed in every build, so the host finds one
//! by a method it declares or calls: its return type and parameter types,
//! which the renaming leaves alone when they are the platform's types. A
//! method's id names its class, so a call from another class names the same
//! class as the declaration.

use std::collections::BTreeSet;

/// One dex file.
pub(crate) struct Dex<'a> {
    b: &'a [u8],
}

impl<'a> Dex<'a> {
    /// `None` when `b` isn't a dex file.
    pub(crate) fn new(b: &'a [u8]) -> Option<Self> {
        (b.len() >= 0x70 && b.starts_with(b"dex\n")).then_some(Dex { b })
    }

    fn u16(&self, o: usize) -> Option<u16> {
        Some(u16::from_le_bytes(self.b.get(o..o + 2)?.try_into().ok()?))
    }

    fn u32(&self, o: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.b.get(o..o + 4)?.try_into().ok()?))
    }

    /// A header pair: the count and the offset of a table.
    fn table(&self, at: usize) -> Option<(usize, usize)> {
        Some((self.u32(at)? as usize, self.u32(at + 4)? as usize))
    }

    /// String `i`. Descriptors are ASCII, so its MUTF-8 is read as UTF-8.
    fn string(&self, i: usize) -> Option<&'a str> {
        let (n, off) = self.table(0x38)?;
        if i >= n {
            return None;
        }
        let mut o = self.u32(off + 4 * i)? as usize;
        // The length in UTF-16 units, a ULEB128.
        while *self.b.get(o)? & 0x80 != 0 {
            o += 1;
        }
        o += 1;
        let end = o + self.b.get(o..)?.iter().position(|&c| c == 0)?;
        std::str::from_utf8(&self.b[o..end]).ok()
    }

    /// The descriptor of type `i`: `Landroid/graphics/Typeface;`, `I`.
    fn type_name(&self, i: usize) -> Option<&'a str> {
        let (n, off) = self.table(0x40)?;
        if i >= n {
            return None;
        }
        self.string(self.u32(off + 4 * i)? as usize)
    }

    /// Proto `i`: its return type and parameter types, as descriptors.
    fn proto(&self, i: usize) -> Option<(&'a str, Vec<&'a str>)> {
        let (n, off) = self.table(0x48)?;
        if i >= n {
            return None;
        }
        let at = off + 12 * i;
        let ret = self.type_name(self.u32(at + 4)? as usize)?;
        let list = self.u32(at + 8)? as usize;
        let mut params = Vec::new();
        if list != 0 {
            let count = self.u32(list)? as usize;
            for k in 0..count {
                params.push(self.type_name(usize::from(self.u16(list + 4 + 2 * k)?))?);
            }
        }
        Some((ret, params))
    }

    /// The classes, as Java names (`com.example.Foo`), with a method that
    /// returns `ret` and takes `params`, all descriptors. Methods of the
    /// platform's own classes (`android.`, `java.`) are left out.
    pub(crate) fn classes_with_method(&self, ret: &str, params: &[&str]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let Some((protos, _)) = self.table(0x48) else {
            return out;
        };
        let wanted: BTreeSet<usize> = (0..protos)
            .filter(|&i| {
                self.proto(i)
                    .is_some_and(|(r, p)| r == ret && p.as_slice() == params)
            })
            .collect();
        if wanted.is_empty() {
            return out;
        }
        let Some((methods, off)) = self.table(0x58) else {
            return out;
        };
        for i in 0..methods {
            let at = off + 8 * i;
            let (Some(class), Some(proto)) = (self.u16(at), self.u16(at + 2)) else {
                break;
            };
            if !wanted.contains(&usize::from(proto)) {
                continue;
            }
            if let Some(name) = self.type_name(usize::from(class)).and_then(java_name)
                && !name.starts_with("android.")
                && !name.starts_with("java.")
            {
                out.insert(name);
            }
        }
        out
    }
}

/// `Lcom/example/Foo;` as `com.example.Foo`.
fn java_name(descriptor: &str) -> Option<String> {
    let inner = descriptor.strip_prefix('L')?.strip_suffix(';')?;
    Some(inner.replace('/', "."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The font resolver's shape, which `app::fonts` looks for.
    const RET: &str = "Landroid/graphics/Typeface;";
    const PARAMS: [&str; 4] = ["Landroid/content/Context;", "Ljava/lang/String;", "I", "Z"];

    /// A dex file extracted from a build's APK under `H:\phoenix-apk`,
    /// when it is on disk.
    fn extracted(build: &str) -> Option<Vec<u8>> {
        std::fs::read(format!(r"H:\phoenix-apk\{build}\dex\classes.dex")).ok()
    }

    #[test]
    fn the_font_resolver_is_one_class_in_each_build() {
        let mut seen = 0;
        for build in ["357201", "357205", "357206"] {
            let Some(b) = extracted(build) else {
                continue;
            };
            let dex = Dex::new(&b).expect("a dex file");
            let found = dex.classes_with_method(RET, &PARAMS);
            assert_eq!(found.len(), 1, "{build}: {found:?}");
            seen += 1;
        }
        if seen == 0 {
            eprintln!("no extracted dex under H:\\phoenix-apk; skipped");
        }
    }

    #[test]
    fn not_a_dex_is_none() {
        assert!(Dex::new(b"PK\x03\x04").is_none());
        assert_eq!(java_name("Lcom/a/b9;").as_deref(), Some("com.a.b9"));
        assert_eq!(java_name("I"), None);
    }
}
