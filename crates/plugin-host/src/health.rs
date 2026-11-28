//! What the platform found of rekindle's integration points in the client
//! build it runs in, for rekindle's settings ([`crate::manager`]).
//!
//! An integration point is one thing rekindle locates in the client's own
//! code, such as the settings page it draws on or the gateway's handlers.
//! A platform resolves each one by shape when the client starts and
//! reports the results as a [`Health`]. A point is critical when rekindle
//! can't draw its settings or keep plugins running without it.

use serde::{Deserialize, Serialize};

use crate::channel::{SupportedBuild, builds};

/// One integration point, and why it wasn't found if it wasn't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Integration {
    /// What it is, as the user would say it: "the settings page".
    pub name: String,
    pub critical: bool,
    /// `None` when it was found.
    #[serde(default)]
    pub error: Option<String>,
}

impl Integration {
    pub fn found(&self) -> bool {
        self.error.is_none()
    }
}

/// The client build rekindle runs in, and its integration points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// One of `rekindle_release::builds::PLATFORMS`.
    pub platform: String,
    /// The build's name, as the release channel lists it. `None` when the
    /// platform couldn't read it.
    pub build: Option<String>,
    pub integrations: Vec<Integration>,
}

impl Health {
    /// The integration points that weren't found.
    pub fn missing(&self) -> impl Iterator<Item = &Integration> {
        self.integrations.iter().filter(|i| !i.found())
    }

    /// The critical integration points that weren't found.
    pub fn critical_missing(&self) -> Vec<&Integration> {
        self.missing().filter(|i| i.critical).collect()
    }

    /// Whether `listed` has this build. `None` when the build is unknown.
    pub fn supported(&self, listed: &[SupportedBuild]) -> Option<bool> {
        let build = self.build.as_deref()?;
        Some(builds::is_supported(listed, &self.platform, build))
    }

    /// The platform's name as the user knows it.
    pub fn platform_name(&self) -> &str {
        match self.platform.as_str() {
            "windows" => "Windows",
            "linux" => "Linux",
            "macos" => "macOS",
            "android" => "Android",
            "ios" => "iOS",
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str, critical: bool, found: bool) -> Integration {
        Integration {
            name: name.into(),
            critical,
            error: (!found).then(|| "no match".into()),
        }
    }

    #[test]
    fn critical_misses_are_the_critical_points_not_found() {
        let h = Health {
            platform: "windows".into(),
            build: Some("2208".into()),
            integrations: vec![
                point("the settings page", true, false),
                point("the gateway", true, true),
                point("the image fetch", false, false),
            ],
        };
        assert_eq!(h.missing().count(), 2);
        let critical: Vec<&str> = h
            .critical_missing()
            .iter()
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(critical, ["the settings page"]);
    }

    #[test]
    fn an_unknown_build_is_neither_supported_nor_unsupported() {
        let listed = [SupportedBuild::new("windows", "2208")];
        let mut h = Health {
            platform: "windows".into(),
            build: Some("2208".into()),
            integrations: Vec::new(),
        };
        assert_eq!(h.supported(&listed), Some(true));
        h.platform = "android".into();
        assert_eq!(h.supported(&listed), Some(false));
        h.build = None;
        assert_eq!(h.supported(&listed), None);
    }
}
