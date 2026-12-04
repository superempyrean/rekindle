//! Checking the release channel for a newer rekindle: the files the
//! launcher installed, which the next launch of the client loads
//! (`rekindle_release::update`).

use anyhow::{Result, bail};
use rekindle_install::Install;
use rekindle_release::update::{self, Checked, Ran};

/// Check the release channel of the plugin home in `$REKINDLE_HOME` for
/// the install in `$REKINDLE_INSTALL_ROOT` or its default place. Fails when
/// no channel is set.
pub fn run() -> Result<Ran> {
    let install = Install::new(Install::default_root()?);
    let Some(location) = rekindle_plugin_host::home::Home::from_env()?.channel_location()? else {
        bail!("no release channel is set");
    };
    update::run(
        &install,
        &location,
        &rekindle_release::signing::first_party_keys(),
        rekindle_plugin_host::updates::now(),
    )
}

/// [`run`] for rekindle's settings: the version downloaded, or `None` when
/// the channel has nothing newer. Fails when the launcher didn't install
/// rekindle, since then there is no install to update.
pub fn check() -> Result<Option<String>> {
    if !Install::new(Install::default_root()?).is_installed() {
        bail!(
            "this copy of rekindle wasn't installed by its launcher, so there is nothing to update"
        );
    }
    Ok(match run()?.framework {
        Checked::Downloaded(v) => Some(v),
        Checked::UpToDate => None,
    })
}

#[cfg(test)]
mod tests {
    /// What "Check for a newer rekindle" in rekindle's settings runs,
    /// against the scratch install in `REKINDLE_INSTALL_ROOT`, the release
    /// channel in `REKINDLE_CHANNEL` and the plugin home in `REKINDLE_HOME`.
    #[test]
    #[ignore = "updates the install in REKINDLE_INSTALL_ROOT from REKINDLE_CHANNEL"]
    fn a_launcher_install_takes_the_channels_newer_version_live() {
        for var in ["REKINDLE_INSTALL_ROOT", "REKINDLE_CHANNEL", "REKINDLE_HOME"] {
            assert!(std::env::var_os(var).is_some(), "{var} is not set");
        }
        let got = super::check().unwrap();
        eprintln!("check: {got:?}");
        assert!(got.is_some(), "the channel has a newer version");
        // Checked again, it is already pending.
        assert_eq!(super::check().unwrap(), None);
    }
}
