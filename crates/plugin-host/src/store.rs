//! The store: the community index of the cached release channel, as the
//! user browses it, and downloading a plugin from it or from a link.
//!
//! Listing reads only the cached channel, so it works offline and shows
//! what the last update check accepted. [`download`] contacts the release
//! channel's host and nothing else, and [`fetch_link`] the link the user
//! gave and the hosts it redirects to. Installing goes through the review
//! screen (`review`) like any plugin that isn't first-party.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use semver::Version;

use crate::channel::{self, ChannelPlugin, CommunityPlugin};
use crate::home::Home;
use crate::manifest;
use crate::net::{HttpRequest, Method, NetClient, NetLimits};
use crate::signing::Signature;

/// One plugin in the store.
#[derive(Debug, Clone)]
pub struct Item {
    pub entry: CommunityPlugin,
    /// The installed version, if any.
    pub installed: Option<String>,
}

impl Item {
    /// Whether the store has a newer version than the one installed.
    pub fn is_update(&self) -> bool {
        let (Some(installed), Ok(listed)) =
            (&self.installed, Version::parse(&self.entry.plugin.version))
        else {
            return false;
        };
        Version::parse(installed).is_ok_and(|installed| listed > installed)
    }
}

/// What the store lists: the newest version of each community plugin this
/// host can load, in id order. Empty until an update check has accepted a
/// channel.
pub fn list(home: &Home) -> Vec<Item> {
    let Some(c) = home.cached_channel() else {
        return Vec::new();
    };
    let mut installed = installed_versions(home);
    c.store(manifest::rekindle_wit_version())
        .into_iter()
        .map(|entry| Item {
            installed: installed.remove(&entry.plugin.id),
            entry: entry.clone(),
        })
        .collect()
}

/// What the first-party tab lists: the newest version of each of rekindle's
/// own plugins this host can load, in id order, with the installed version.
pub fn first_party(home: &Home) -> Vec<(ChannelPlugin, Option<String>)> {
    let Some(c) = home.cached_channel() else {
        return Vec::new();
    };
    let mut installed = installed_versions(home);
    c.first_party(manifest::rekindle_wit_version())
        .into_iter()
        .map(|p| (p.clone(), installed.remove(&p.id)))
        .collect()
}

/// The version of each installed plugin whose file could be read.
fn installed_versions(home: &Home) -> BTreeMap<String, String> {
    home.installed()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| Some((i.id, i.manifest?.version)))
        .collect()
}

/// A downloaded plugin file: its bytes, and its signature if the channel
/// carries one (first-party plugins).
pub type Download = (Vec<u8>, Option<Signature>);

/// Download the newest version of plugin `id` from the release channel,
/// checked against the cached channel's listing: one of rekindle's own
/// plugins with its signature, or a community plugin. Blocking: run it off
/// the client's UI thread.
pub fn download(home: &Home, id: &str) -> Result<Download> {
    let c = home
        .cached_channel()
        .context("rekindle hasn't checked for updates yet, so there is nothing to install")?;
    let location = home
        .channel_location()?
        .context("no release channel is set")?;
    let wit = manifest::rekindle_wit_version();
    if let Some(entry) = c.latest(id, wit) {
        let (bytes, sig) = channel::fetch_plugin(&location, entry)?;
        return Ok((bytes, Some(sig)));
    }
    let entry = c
        .latest_community(id, wit)
        .with_context(|| format!("{id} isn't listed"))?;
    Ok((channel::fetch_community(&location, entry)?, None))
}

/// The largest plugin or theme a link may give.
pub const MAX_LINK_BYTES: usize = 64 * 1024 * 1024;
/// Redirects a link may take before its file.
const MAX_REDIRECTS: usize = 5;

/// The link the user typed, if it is one to download a plugin from: https,
/// or plain http to the local machine for testing.
pub fn link(text: &str) -> Result<url::Url> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Paste a link to a plugin or a theme first.");
    }
    let u = url::Url::parse(text).with_context(|| format!("{text} isn't a link"))?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if u.scheme() != "https" && !(u.scheme() == "http" && local) {
        bail!("{u}: rekindle downloads plugins over https only");
    }
    Ok(u)
}

/// Download the plugin or theme at `url` with `net`, following up to five
/// redirects, each to a link [`link`] accepts. The request carries no
/// cookie or credential. Blocking: run it off the client's UI thread.
pub fn fetch_link(net: &dyn NetClient, url: &url::Url) -> Result<Vec<u8>> {
    let limits = NetLimits {
        timeout: std::time::Duration::from_mins(1),
        max_request_bytes: 0,
        max_response_bytes: MAX_LINK_BYTES,
    };
    let mut at = url.clone();
    for _ in 0..=MAX_REDIRECTS {
        let req = HttpRequest {
            method: Method::Get,
            url: at.to_string(),
            headers: Vec::new(),
            body: None,
        };
        let resp = net
            .send(&req, &limits)
            .map_err(|e| anyhow::anyhow!("{e}"))
            .with_context(|| format!("downloading {at}"))?;
        match resp.status {
            200 => return Ok(resp.body),
            301 | 302 | 303 | 307 | 308 => {
                let to = resp
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                    .map(|(_, v)| v.as_str())
                    .with_context(|| format!("{at} redirects nowhere"))?;
                let next = at
                    .join(to)
                    .with_context(|| format!("{at} redirects to {to}"))?;
                at = link(next.as_str())?;
            }
            status => bail!("{at} answered {status}"),
        }
    }
    bail!("{url} redirects more than {MAX_REDIRECTS} times")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::MockNet;

    #[test]
    fn a_link_is_https() {
        assert!(link("https://example.com/p.wasm").is_ok());
        assert!(link("http://example.com/p.wasm").is_err());
        assert!(link("http://127.0.0.1:8080/p.wasm").is_ok());
        assert!(link("file:///C:/p.wasm").is_err());
        assert!(link("  ").is_err());
    }

    #[test]
    fn a_link_follows_its_redirects() {
        let net = MockNet::new();
        net.route_with_headers(
            Method::Get,
            "https://example.com/releases/p.wasm",
            302,
            vec![("Location".into(), "https://cdn.example.net/p.wasm".into())],
            Vec::new(),
        );
        net.route(
            Method::Get,
            "https://cdn.example.net/p.wasm",
            200,
            b"wasm".to_vec(),
        );
        let url = link("https://example.com/releases/p.wasm").unwrap();
        assert_eq!(fetch_link(&net, &url).unwrap(), b"wasm");
        net.route_with_headers(
            Method::Get,
            "https://example.com/plain",
            302,
            vec![("Location".into(), "http://example.com/p.wasm".into())],
            Vec::new(),
        );
        let url = link("https://example.com/plain").unwrap();
        assert!(fetch_link(&net, &url).is_err());
    }
}
