//! REST requests: the client's requests to Discord run past the
//! `http-filter`s before they are sent, and their responses before the
//! client reads them (design doc §22).
//!
//! A plugin sees a request only on a route whose kind it registered with
//! `host-events.intercept-http` and can read. The record carries no
//! headers, and routes whose bodies or paths carry credentials (`/auth`,
//! `/users/@me`, billing, `oauth2`, webhooks, interactions) have no kind, so
//! no plugin ever sees them.

use super::Runtime;
use crate::api;
use crate::bindings::ex::http_filter as hf;
use crate::model;

/// The largest body a plugin sees or may send back, in bytes.
pub const MAX_BODY: usize = 256 * 1024;
/// How many `http-filter` calls a plugin gets a minute, requests and
/// responses together. Past it, traffic passes without calling it.
pub const CALLS_PER_MINUTE: usize = 300;

/// A request the client is about to send, as the backend sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestRequest {
    /// Unique per request, so a response can be paired with it.
    pub id: u64,
    pub method: String,
    /// The path below `/api/v{n}`, with the query.
    pub path: String,
    pub body: Option<String>,
}

/// What the backend does with a request after the filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestOutcome {
    /// Send it with this body.
    Send(Option<String>),
    /// Don't send it; the client sees a failed request.
    Drop,
}

/// Route patterns one plugin may register.
pub(super) const MAX_ROUTES: usize = 64;

/// A pattern of `host-events.intercept-http-routes`:
/// `GET /users/:id/profile`, `/channels/:c/messages/*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutePattern {
    method: Option<String>,
    segments: Vec<String>,
    /// A trailing `*`: the rest of the path.
    rest: bool,
}

impl RoutePattern {
    /// `None` for a pattern that isn't one.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.len() > 256 {
            return None;
        }
        let (method, path) = match s.split_once(' ') {
            Some((m, p)) => (Some(m.to_ascii_uppercase()), p.trim()),
            None => (None, s),
        };
        if method
            .as_deref()
            .is_some_and(|m| !matches!(m, "GET" | "POST" | "PATCH" | "PUT" | "DELETE"))
        {
            return None;
        }
        let path = path.strip_prefix('/')?;
        let mut segments: Vec<String> = path.split('/').map(str::to_string).collect();
        let rest = segments.last().is_some_and(|l| l == "*");
        if rest {
            segments.pop();
        }
        let ok = segments.iter().all(|seg| {
            !seg.is_empty()
                && seg != "*"
                && seg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '-' | '_' | '.' | ':'))
        });
        ok.then_some(Self {
            method,
            segments,
            rest,
        })
    }

    /// Whether a request of `method` on `path` (below the API version, the
    /// query ignored) matches.
    pub fn matches(&self, method: &str, path: &str) -> bool {
        if self
            .method
            .as_deref()
            .is_some_and(|m| !m.eq_ignore_ascii_case(method))
        {
            return false;
        }
        let path = path.split(['?', '#']).next().unwrap_or("");
        let got: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if got.len() < self.segments.len() || (!self.rest && got.len() != self.segments.len()) {
            return false;
        }
        self.segments
            .iter()
            .zip(&got)
            .all(|(want, got)| want.starts_with(':') || want == got)
    }
}

/// The kinds whose routes the host knows.
pub(super) fn routable(kind: api::EventKind) -> bool {
    use api::EventKind as K;
    matches!(
        kind,
        K::Message
            | K::Reaction
            | K::PollVote
            | K::Pins
            | K::Typing
            | K::Member
            | K::Relationship
            | K::Guild
            | K::Channel
            | K::Role
            | K::Emoji
    )
}

/// What a REST route is about, from its path below the API version. `None`
/// for every route not listed in the design doc's table, which includes
/// every route that carries credentials.
#[must_use]
pub fn route_kind(path: &str) -> Option<api::EventKind> {
    use api::EventKind as K;
    let path = path.split(['?', '#']).next().unwrap_or("");
    let seg: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let id = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match seg.as_slice() {
        ["channels", c, rest @ ..] if id(c) => match rest {
            [] => Some(K::Channel),
            ["messages", "pins", ..] | ["pins", ..] => Some(K::Pins),
            ["messages", m, "reactions", ..] if id(m) => Some(K::Reaction),
            ["messages", ..] => Some(K::Message),
            ["polls", ..] => Some(K::PollVote),
            ["typing"] => Some(K::Typing),
            _ => None,
        },
        ["guilds", g, rest @ ..] if id(g) => match rest {
            [] => Some(K::Guild),
            ["channels"] => Some(K::Channel),
            ["members", ..] => Some(K::Member),
            ["roles", ..] => Some(K::Role),
            ["emojis", ..] => Some(K::Emoji),
            _ => None,
        },
        ["users", "@me", "relationships", ..] => Some(K::Relationship),
        ["users", u, "profile"] if id(u) => Some(K::Member),
        _ => None,
    }
}

/// The path below the API version, with the query, of a request to
/// Discord's API: `/channels/1/messages?limit=50` for
/// `https://discord.com/api/v9/channels/1/messages?limit=50`. `None` for a
/// URL on another host, or outside `/api/v{n}`.
#[must_use]
pub fn api_path(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    if host != "discord.com" && !host.ends_with(".discord.com") {
        return None;
    }
    let below = path.strip_prefix("/api/v")?;
    let digits = below.bytes().take_while(u8::is_ascii_digit).count();
    let path = &below[digits..];
    (digits > 0 && path.starts_with('/')).then_some(path)
}

/// A body a plugin may see: present, UTF-8 by construction, within
/// [`MAX_BODY`].
fn visible(body: Option<&String>) -> bool {
    body.is_none_or(|b| b.len() <= MAX_BODY)
}

/// A replacement body the host accepts: JSON within [`MAX_BODY`].
fn acceptable(body: &str) -> bool {
    body.len() <= MAX_BODY && serde_json::from_str::<serde_json::Value>(body).is_ok()
}

impl Runtime {
    /// Run a request past every `http-filter` that sees its route, before
    /// the client sends it. Plugins see it in load order, each getting the
    /// body the one before returned; the first `drop` ends it.
    pub fn filter_request(&mut self, req: &RestRequest) -> RequestOutcome {
        let Some(kind) = route_kind(&req.path) else {
            return RequestOutcome::Send(req.body.clone());
        };
        let mut body = req.body.clone();
        for idx in 0..self.plugins.len() {
            if !self.http_filters(idx, kind)
                || !self.routes_match(idx, req)
                || !visible(body.as_ref())
                || !self.take_http_call(idx)
            {
                continue;
            }
            let record = hf::HttpRequest {
                id: req.id,
                method: req.method.clone(),
                path: req.path.clone(),
                kind,
                body: body.clone(),
            };
            let fuel = self.config.limits.fuel_per_render;
            let verdict = self.call_with_fuel(idx, fuel, |h, store| match &h.http {
                Some(f) => f.call_on_request(store, &record),
                None => Ok(hf::RequestVerdict::Pass),
            });
            match verdict {
                Some(hf::RequestVerdict::Drop) => return RequestOutcome::Drop,
                Some(hf::RequestVerdict::Replace(new)) if acceptable(&new) => body = Some(new),
                Some(hf::RequestVerdict::Replace(_)) => self.http_warn(idx, "request"),
                Some(hf::RequestVerdict::Pass) | None => {}
            }
        }
        RequestOutcome::Send(body)
    }

    /// Run the response to `req` past every `http-filter` that sees its
    /// route, before the client reads it. Returns the body the client reads.
    pub fn filter_response(
        &mut self,
        req: &RestRequest,
        status: u16,
        body: Option<String>,
    ) -> Option<String> {
        let Some(kind) = route_kind(&req.path) else {
            return body;
        };
        let mut body = body;
        for idx in 0..self.plugins.len() {
            if !self.http_filters(idx, kind)
                || !self.routes_match(idx, req)
                || !visible(body.as_ref())
                || !self.take_http_call(idx)
            {
                continue;
            }
            let record = hf::HttpResponse {
                id: req.id,
                method: req.method.clone(),
                path: req.path.clone(),
                kind,
                status,
                body: body.clone(),
            };
            let fuel = self.config.limits.fuel_per_render;
            let verdict = self.call_with_fuel(idx, fuel, |h, store| match &h.http {
                Some(f) => f.call_on_response(store, &record),
                None => Ok(hf::ResponseVerdict::Pass),
            });
            match verdict {
                Some(hf::ResponseVerdict::Replace(new)) if acceptable(&new) => body = Some(new),
                Some(hf::ResponseVerdict::Replace(_)) => self.http_warn(idx, "response"),
                Some(hf::ResponseVerdict::Pass) | None => {}
            }
        }
        body
    }

    /// Whether any active plugin's `http-filter` sees requests on routes of
    /// `kind`. A backend checks this before building the record.
    pub fn filters_http(&self, kind: api::EventKind) -> bool {
        (0..self.plugins.len()).any(|idx| self.http_filters(idx, kind))
    }

    /// Whether plugin `idx` is active, exports `http-filter`, registered
    /// `kind` and can still read it.
    fn http_filters(&self, idx: usize, kind: api::EventKind) -> bool {
        let p = &self.plugins[idx];
        let st = p.store.data();
        p.status == super::Status::Active
            && p.hooks.http.is_some()
            && st.http_intercepts.contains(&(kind as u8))
            && st.grants.has(super::convert::kind_capability(kind))
    }

    /// Whether `req` is on one of the routes plugin `idx` narrowed its
    /// `http-filter` to, if it narrowed it.
    fn routes_match(&self, idx: usize, req: &RestRequest) -> bool {
        let routes = &self.plugins[idx].store.data().http_routes;
        routes.is_empty() || routes.iter().any(|r| r.matches(&req.method, &req.path))
    }

    /// Count one `http-filter` call against plugin `idx`'s rate.
    fn take_http_call(&mut self, idx: usize) -> bool {
        let st = self.plugins[idx].store.data_mut();
        let now = st.now();
        st.rates.http.take(now, CALLS_PER_MINUTE, 60_000)
    }

    fn http_warn(&mut self, idx: usize, what: &str) {
        let id = self.plugins[idx].manifest.id.clone();
        let msg = format!(
            "http-filter replaced a {what} body with one that isn't JSON or is over {} KiB; \
             passing the original",
            MAX_BODY / 1024
        );
        self.host_log(&id, model::LogLevel::Warn, &msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::EventKind as K;

    #[test]
    fn routes_map_to_kinds() {
        assert_eq!(
            route_kind("/channels/1/messages?limit=50"),
            Some(K::Message)
        );
        assert_eq!(route_kind("/channels/1/messages/2"), Some(K::Message));
        assert_eq!(
            route_kind("/channels/1/messages/2/reactions/%F0%9F%91%8D/@me"),
            Some(K::Reaction)
        );
        assert_eq!(route_kind("/channels/1/messages/pins/2"), Some(K::Pins));
        assert_eq!(route_kind("/channels/1/pins"), Some(K::Pins));
        assert_eq!(route_kind("/channels/1/typing"), Some(K::Typing));
        assert_eq!(
            route_kind("/channels/1/polls/2/answers/1"),
            Some(K::PollVote)
        );
        assert_eq!(route_kind("/channels/1"), Some(K::Channel));
        assert_eq!(route_kind("/guilds/3"), Some(K::Guild));
        assert_eq!(route_kind("/guilds/3/channels"), Some(K::Channel));
        assert_eq!(route_kind("/guilds/3/members/4"), Some(K::Member));
        assert_eq!(route_kind("/guilds/3/roles"), Some(K::Role));
        assert_eq!(route_kind("/guilds/3/emojis/5"), Some(K::Emoji));
        assert_eq!(
            route_kind("/users/@me/relationships/6"),
            Some(K::Relationship)
        );
    }

    #[test]
    fn a_profile_is_about_a_member() {
        assert_eq!(
            route_kind("/users/80351110224678912/profile?with_mutual_guilds=true"),
            Some(K::Member)
        );
        assert_eq!(route_kind("/users/@me/profile"), None);
        assert_eq!(route_kind("/users/1"), None);
    }

    #[test]
    fn api_paths_come_from_discord_urls_only() {
        assert_eq!(
            api_path("https://discord.com/api/v9/channels/1/messages?limit=50"),
            Some("/channels/1/messages?limit=50")
        );
        assert_eq!(
            api_path("https://canary.discord.com/api/v10/users/2/profile"),
            Some("/users/2/profile")
        );
        assert_eq!(api_path("https://discord.com.evil.test/api/v9/x"), None);
        assert_eq!(api_path("https://cdn.discordapp.com/api/v9/x"), None);
        assert_eq!(api_path("http://discord.com/api/v9/channels/1"), None);
        assert_eq!(api_path("https://discord.com/api/channels/1"), None);
        assert_eq!(api_path("https://discord.com/app"), None);
    }

    #[test]
    fn routes_that_carry_credentials_have_no_kind() {
        for path in [
            "/auth/login",
            "/auth/mfa/totp",
            "/users/@me",
            "/users/@me/mfa/totp/enable",
            "/users/@me/billing/payment-sources",
            "/oauth2/authorize?client_id=1",
            "/webhooks/1/secret-token",
            "/webhooks/1/secret-token/messages/2",
            "/interactions/1/secret-token/callback",
            "/channels/not-an-id/messages",
            "/guilds/3/bans/4",
        ] {
            assert_eq!(route_kind(path), None, "{path}");
        }
    }

    #[test]
    fn replacements_must_be_json_within_the_limit() {
        assert!(acceptable(r#"{"content":"hi"}"#));
        assert!(acceptable("[]"));
        assert!(!acceptable("not json"));
        let big = format!("\"{}\"", "a".repeat(MAX_BODY));
        assert!(!acceptable(&big));
        assert!(visible(None));
        assert!(!visible(Some(&"a".repeat(MAX_BODY + 1))));
    }

    #[test]
    fn route_patterns_match_method_segments_and_rest() {
        let p = RoutePattern::parse("GET /users/:id/profile").unwrap();
        assert!(p.matches("GET", "/users/42/profile?with_mutual_guilds=true"));
        assert!(p.matches("get", "/users/42/profile"));
        assert!(!p.matches("PATCH", "/users/42/profile"));
        assert!(!p.matches("GET", "/users/42/profile/extra"));
        let any = RoutePattern::parse("/channels/:c/messages/*").unwrap();
        assert!(any.matches("POST", "/channels/1/messages"));
        assert!(any.matches("DELETE", "/channels/1/messages/2/reactions/x/@me"));
        assert!(!any.matches("GET", "/channels/1/pins"));
        for bad in [
            "users/1",
            "FETCH /users",
            "/users//profile",
            "/a/*/b",
            "/a b",
        ] {
            assert_eq!(RoutePattern::parse(bad), None, "{bad}");
        }
    }
}
