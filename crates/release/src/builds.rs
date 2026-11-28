//! The client builds rekindle has been checked against, as the release
//! channel's `builds` section lists them, one entry per platform and build.
//!
//! A build is named the way the client names itself: on Windows, the
//! release in the client's crash-report tag
//! (`0.1.0-dev.20261123093910.gb71ec80`), and on Android and iOS, the
//! version code (`356207`). A build that isn't listed still runs rekindle.
//! rekindle's settings say it hasn't been checked.

use std::collections::BTreeSet;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// The platforms a [`SupportedBuild`] can name.
pub const PLATFORMS: &[&str] = &["windows", "linux", "macos", "android", "ios"];

/// One build of the client, on one platform, that rekindle was checked
/// against.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SupportedBuild {
    /// One of [`PLATFORMS`].
    pub platform: String,
    pub build: String,
}

impl SupportedBuild {
    pub fn new(platform: impl Into<String>, build: impl Into<String>) -> Self {
        Self {
            platform: platform.into(),
            build: build.into(),
        }
    }

    /// `<platform>=<build>`, as `rekindle channel build --build` takes it.
    pub fn parse(arg: &str) -> Result<Self> {
        let Some((platform, build)) = arg.split_once('=') else {
            bail!(
                "a build is `<platform>=<build>`, such as `windows=0.1.0-dev.20261123093910.gb71ec80`"
            );
        };
        let b = Self::new(platform.trim(), build.trim());
        b.validate()?;
        Ok(b)
    }

    /// A known platform, and a build of printable ASCII without spaces, at
    /// most 128 bytes.
    pub fn validate(&self) -> Result<()> {
        if !PLATFORMS.contains(&self.platform.as_str()) {
            bail!(
                "unknown platform `{}`; it is one of {}",
                self.platform,
                PLATFORMS.join(", ")
            );
        }
        let plain = self.build.bytes().all(|b| b.is_ascii_graphic());
        if self.build.is_empty() || self.build.len() > 128 || !plain {
            bail!(
                "build `{}` must be 1 to 128 printable characters without spaces",
                self.build
            );
        }
        Ok(())
    }
}

/// Check every entry, and that none is listed twice.
pub fn validate(builds: &[SupportedBuild]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for b in builds {
        b.validate()?;
        if !seen.insert(b) {
            bail!("the channel lists {} build {} twice", b.platform, b.build);
        }
    }
    Ok(())
}

/// Whether `builds` lists `build` for `platform`.
pub fn is_supported(builds: &[SupportedBuild], platform: &str, build: &str) -> bool {
    builds
        .iter()
        .any(|b| b.platform == platform && b.build == build)
}

/// `new` added to `old`, sorted, each entry once.
pub fn merged(old: &[SupportedBuild], new: &[SupportedBuild]) -> Vec<SupportedBuild> {
    let all: BTreeSet<&SupportedBuild> = old.iter().chain(new).collect();
    all.into_iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_parses_from_platform_and_build() {
        let b = SupportedBuild::parse("windows=0.1.0-dev.20261123093910.gb71ec80").unwrap();
        assert_eq!(
            b,
            SupportedBuild::new("windows", "0.1.0-dev.20261123093910.gb71ec80")
        );
        for bad in ["windows", "beos=1", "android=", "ios=35 6207", "=1"] {
            assert!(SupportedBuild::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_listed_build_is_supported_on_its_platform_only() {
        let list = [
            SupportedBuild::new("windows", "2208"),
            SupportedBuild::new("android", "356207"),
        ];
        assert!(is_supported(&list, "windows", "2208"));
        assert!(!is_supported(&list, "android", "2208"));
        assert!(!is_supported(&list, "windows", "2209"));
    }

    #[test]
    fn a_build_listed_twice_is_refused() {
        let b = SupportedBuild::new("ios", "1");
        assert!(validate(&[b.clone(), SupportedBuild::new("android", "1")]).is_ok());
        assert!(validate(&[b.clone(), b]).is_err());
    }

    #[test]
    fn merging_keeps_each_build_once() {
        let old = [
            SupportedBuild::new("windows", "a"),
            SupportedBuild::new("ios", "1"),
        ];
        let new = [
            SupportedBuild::new("windows", "a"),
            SupportedBuild::new("windows", "b"),
        ];
        let m = merged(&old, &new);
        assert_eq!(m.len(), 3);
        validate(&m).unwrap();
    }
}
