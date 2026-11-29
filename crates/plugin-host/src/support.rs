//! Which of rekindle's clients a plugin works on: desktop, Android and iOS.
//!
//! A plugin's manifest may name the clients it is written for
//! (`platforms`). The release channel's listing carries the project's own
//! table, from running each plugin on each client, and its answer wins over
//! the manifest's. The store's cards show the result as a line of badges.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// The clients, in the order the store names them.
pub const PLATFORMS: [&str; 3] = ["desktop", "android", "ios"];

/// How well a plugin works on one client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Works {
    Yes,
    /// Some of what it adds is missing there.
    Partly,
    No,
}

/// Each client's answer, by its name in [`PLATFORMS`]. A client with no
/// answer isn't in the map.
pub type Platforms = BTreeMap<String, Works>;

/// Check a manifest's `platforms`: names from [`PLATFORMS`], each once.
pub fn validate(declared: &[String]) -> Result<()> {
    for (i, p) in declared.iter().enumerate() {
        if !PLATFORMS.contains(&p.as_str()) {
            bail!(
                "unknown platform `{p}` in `platforms` (expected {})",
                PLATFORMS.join(", ")
            );
        }
        if declared[..i].contains(p) {
            bail!("`platforms` lists `{p}` twice");
        }
    }
    Ok(())
}

/// Check a table's answers name only [`PLATFORMS`].
pub fn validate_table(table: &Platforms) -> Result<()> {
    for p in table.keys() {
        if !PLATFORMS.contains(&p.as_str()) {
            bail!("unknown platform `{p}` (expected {})", PLATFORMS.join(", "));
        }
    }
    Ok(())
}

/// What a manifest's `platforms` says: the clients it names work, the
/// others don't. Nothing when it names none.
pub fn declared(platforms: &[String]) -> Platforms {
    if platforms.is_empty() {
        return Platforms::new();
    }
    PLATFORMS
        .iter()
        .map(|p| {
            let works = if platforms.iter().any(|d| d == p) {
                Works::Yes
            } else {
                Works::No
            };
            ((*p).to_string(), works)
        })
        .collect()
}

/// `table`'s answers, and `declared`'s for the clients `table` has none
/// for.
pub fn merge(table: &Platforms, declared: &Platforms) -> Platforms {
    let mut out = declared.clone();
    out.extend(table.iter().map(|(p, w)| (p.clone(), *w)));
    out
}

/// The client a build of `platform` (`rekindle_release::builds::PLATFORMS`)
/// is: Windows, Linux and macOS builds are desktop.
pub fn of_build(platform: &str) -> Option<&'static str> {
    match platform {
        "windows" | "linux" | "macos" => Some("desktop"),
        "android" => Some("android"),
        "ios" => Some("ios"),
        _ => None,
    }
}

/// A client's name as the store shows it.
fn name(platform: &str) -> &str {
    match platform {
        "desktop" => "Desktop",
        "android" => "Android",
        "ios" => "iOS",
        other => other,
    }
}

/// The badges for `p`: each client it works on, with "partly" after one
/// it partly works on, as `Desktop · Android (partly)`. `None` when
/// nothing is known about any client.
pub fn badges(p: &Platforms) -> Option<String> {
    if p.is_empty() {
        return None;
    }
    let shown: Vec<String> = PLATFORMS
        .iter()
        .filter_map(|c| match p.get(*c)? {
            Works::Yes => Some(name(c).to_string()),
            Works::Partly => Some(format!("{} (partly)", name(c))),
            Works::No => None,
        })
        .collect();
    if shown.is_empty() {
        return Some("No client yet".into());
    }
    Some(shown.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_wins_over_the_manifest() {
        let declared = declared(&["desktop".into(), "ios".into()]);
        assert_eq!(declared["android"], Works::No);
        let table = Platforms::from([("ios".to_string(), Works::Partly)]);
        let p = merge(&table, &declared);
        assert_eq!(badges(&p).unwrap(), "Desktop · iOS (partly)");
    }

    #[test]
    fn nothing_known_shows_no_badges() {
        assert_eq!(badges(&declared(&[])), None);
        assert_eq!(
            badges(&Platforms::from([("desktop".to_string(), Works::No)])).unwrap(),
            "No client yet"
        );
    }

    #[test]
    fn a_manifest_names_known_clients_once() {
        assert!(validate(&["desktop".into(), "android".into()]).is_ok());
        assert!(validate(&["windows".into()]).is_err());
        assert!(validate(&["ios".into(), "ios".into()]).is_err());
    }
}
