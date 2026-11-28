//! Client events, delivered to [`Plugin::on_event`](crate::Plugin::on_event)
//! one host tick at a time.
//!
//! Each kind needs a capability: client structure and the user's own state
//! need `read-client`, other people `read-users`, message content
//! `read-messages`, and the cursor `pointer`. The plugin receives every kind
//! it has the capability for, until [`subscribe`] narrows that to a list.
//!
//! [`intercept`] runs a closure on the events of a kind before the client
//! processes them, and [`on_request`] and [`on_response`] on the client's
//! REST requests on a route and on their responses.

pub use crate::raw::rekindle::plugin::events::{
    ConnectionState, DeletedMessage, Event, EventKind, EventPatch, GuildLeftReason, ReactionChange,
    RelationshipChange, SelectionChange,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use crate::raw::rekindle::plugin::host_events as raw;
pub use raw::SubscribeError;
/// What an [`intercept`] closure returns.
pub use rekindle_plugin_api::exports::rekindle::plugin::event_filter::Verdict;
/// A REST request and its response, as [`on_request`] and [`on_response`]
/// closures see them, and what they return.
pub use rekindle_plugin_api::exports::rekindle::plugin::http_filter::{
    HttpRequest, HttpResponse, RequestVerdict, ResponseVerdict,
};

/// Delivers only these kinds from now on. Returns the kinds that were
/// refused, each with the reason.
pub fn subscribe(kinds: &[EventKind]) -> Vec<(EventKind, SubscribeError)> {
    refused(raw::subscribe(kinds))
}

/// A closure on an intercepted event, on the plugin's state.
type Filter = Rc<dyn Fn(&mut dyn Any, &Event) -> Option<Verdict>>;
/// A closure on a request or a response of a route.
type Rest<T, V> = Rc<dyn Fn(&mut dyn Any, &T, &Route) -> Option<V>>;

thread_local! {
    static FILTERS: RefCell<Vec<(EventKind, Filter)>> = const { RefCell::new(Vec::new()) };
    static ROUTES: RefCell<Vec<Routed>> = const { RefCell::new(Vec::new()) };
}

/// A route pattern and its closures.
struct Routed {
    pattern: String,
    method: Option<String>,
    segments: Vec<String>,
    rest: bool,
    request: Option<Rest<HttpRequest, RequestVerdict>>,
    response: Option<Rest<HttpResponse, ResponseVerdict>>,
}

impl Routed {
    fn parse(pattern: &str) -> Option<Routed> {
        let s = pattern.trim();
        let (method, path) = match s.split_once(' ') {
            Some((m, p)) => (Some(m.to_ascii_uppercase()), p.trim()),
            None => (None, s),
        };
        let mut segments: Vec<String> = path
            .strip_prefix('/')?
            .split('/')
            .map(String::from)
            .collect();
        let rest = segments.last().is_some_and(|l| l == "*");
        if rest {
            segments.pop();
        }
        Some(Routed {
            pattern: s.to_string(),
            method,
            segments,
            rest,
            request: None,
            response: None,
        })
    }

    /// The route a request of `method` on `path` is, if it matches.
    fn route(&self, method: &str, path: &str) -> Option<Route> {
        if self
            .method
            .as_deref()
            .is_some_and(|m| !m.eq_ignore_ascii_case(method))
        {
            return None;
        }
        let path = path.split(['?', '#']).next().unwrap_or("");
        let got: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if got.len() < self.segments.len() || (!self.rest && got.len() != self.segments.len()) {
            return None;
        }
        let mut params = Vec::new();
        for (want, got) in self.segments.iter().zip(&got) {
            match want.strip_prefix(':') {
                Some(name) => params.push((name.to_string(), (*got).to_string())),
                None if want == got => {}
                None => return None,
            }
        }
        Some(Route {
            pattern: self.pattern.clone(),
            params,
        })
    }
}

/// The route a request matched: its pattern, and what each `:name`
/// segment matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The pattern, as given.
    pub pattern: String,
    /// Each `:name` without its colon, and the segment it matched.
    pub params: Vec<(String, String)>,
}

impl Route {
    /// What the segment `:name` matched.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// The kind each event is intercepted and subscribed under. `None` for
/// `dropped`, which always arrives.
pub fn kind_of(event: &Event) -> Option<EventKind> {
    use EventKind as K;
    Some(match event {
        Event::SelectionChanged(_) => K::SelectionChanged,
        Event::Connection(_) => K::Connection,
        Event::Window(_) => K::Window,
        Event::ReadState(_) => K::ReadState,
        Event::GuildJoined(_) | Event::GuildUpdated(_) | Event::GuildLeft(_) => K::Guild,
        Event::ChannelCreated(_) | Event::ChannelUpdated(_) | Event::ChannelDeleted(_) => {
            K::Channel
        }
        Event::RoleUpdated(_) | Event::RoleDeleted(_) => K::Role,
        Event::EmojiUpdated(_) => K::Emoji,
        Event::MyVoice(_) | Event::MyVoiceLeft => K::MyVoice,
        Event::MyPresence(_) => K::MyPresence,
        Event::MySettings(_) => K::MySettings,
        Event::ReplyStarted(_) | Event::EditStarted(_) => K::Composer,
        Event::Hook(_) => K::Hook,
        Event::AccountSwitched(_) => K::Account,
        Event::Presence(_) => K::Presence,
        Event::Typing(_) => K::Typing,
        Event::VoiceState(_) | Event::VoiceLeft(_) => K::VoiceState,
        Event::Speaking(_) => K::Speaking,
        Event::MemberJoined(_) | Event::MemberUpdated(_) | Event::MemberLeft(_) => K::Member,
        Event::Relationship(_) => K::Relationship,
        Event::MessageCreated(_)
        | Event::MessageEdited(_)
        | Event::MessageDeleted(_)
        | Event::MessagesBulkDeleted(_) => K::Message,
        Event::Reaction(_) | Event::ReactionsCleared(_) => K::Reaction,
        Event::PollVote(_) => K::PollVote,
        Event::Pins(_) => K::Pins,
        Event::Raw(_) => K::Raw,
        Event::PointerMoved(_) => K::Pointer,
        Event::PresenceSent(_) | Event::VoiceStateSent(_) => K::Outgoing,
        Event::Dropped(_) => return None,
    })
}

/// Runs `f` on each event of `kind` before the client processes it (needs
/// `intercept`, and the kind's own capability). `f` returns
/// [`Verdict::Pass`], `Drop` (the client never sees the event), `Replace`
/// with an event of the same kind, or `Patch`. It runs on the client's hot
/// path with the render budget, and over the budget the event passes. A
/// later closure for the same kind replaces the earlier one.
///
/// ```no_run
/// # use rekindle_sdk::prelude::*;
/// # use rekindle_sdk::events::Verdict;
/// struct Mute {
///     word: String,
/// }
///
/// # fn start() {
/// events::intercept(EventKind::Message, |s: &mut Mute, ev| match ev {
///     Event::MessageCreated(m) if m.content.contains(&s.word) => Verdict::Drop,
///     _ => Verdict::Pass,
/// })
/// .ok();
/// # }
/// ```
pub fn intercept<P: 'static>(
    kind: EventKind,
    f: impl Fn(&mut P, &Event) -> Verdict + 'static,
) -> Result<(), SubscribeError> {
    let f: Filter = Rc::new(move |p, ev| Some(f(p.downcast_mut::<P>()?, ev)));
    FILTERS.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|(k, _)| *k != kind);
        m.push((kind, f));
    });
    let refused = refused(raw::intercept(&filtered_kinds()));
    match refused.into_iter().find(|(k, _)| *k == kind) {
        Some((_, e)) => {
            FILTERS.with(|m| m.borrow_mut().retain(|(k, _)| *k != kind));
            Err(e)
        }
        None => Ok(()),
    }
}

/// Stops running the closure on events of `kind`.
pub fn stop_intercepting(kind: EventKind) {
    FILTERS.with(|m| m.borrow_mut().retain(|(k, _)| *k != kind));
    raw::intercept(&filtered_kinds());
}

fn filtered_kinds() -> Vec<EventKind> {
    FILTERS.with(|m| m.borrow().iter().map(|(k, _)| *k).collect())
}

/// The kinds whose REST routes the host knows.
const ROUTABLE: [EventKind; 11] = [
    EventKind::Message,
    EventKind::Reaction,
    EventKind::PollVote,
    EventKind::Pins,
    EventKind::Typing,
    EventKind::Member,
    EventKind::Relationship,
    EventKind::Guild,
    EventKind::Channel,
    EventKind::Role,
    EventKind::Emoji,
];

/// Runs `f` on each REST request the client is about to send on a route
/// that matches `pattern`, such as `"POST /channels/:id/messages"` (needs
/// `intercept-http`, and the capability of the route's kind). A `:name`
/// segment matches any one segment, and [`Route::param`] has what it
/// matched. A trailing `*` matches the rest of the path, and the query is
/// ignored. The request carries the method, the path and the body, never
/// the headers. `f` returns [`RequestVerdict::Pass`], `Drop` (the client
/// sees a failed request) or `Replace` with another JSON body. Requests on
/// other routes never reach the plugin.
pub fn on_request<P: 'static>(
    pattern: &str,
    f: impl Fn(&mut P, &HttpRequest, &Route) -> RequestVerdict + 'static,
) -> Result<(), RouteError> {
    let f: Rest<HttpRequest, RequestVerdict> =
        Rc::new(move |p, req, route| Some(f(p.downcast_mut::<P>()?, req, route)));
    route(pattern, |r| r.request = Some(f))
}

/// Runs `f` on the response to each request on a route that matches
/// `pattern`, before the client reads it. `f` returns
/// [`ResponseVerdict::Pass`] or `Replace` with another JSON body, and the
/// status stays. Snowflakes in Discord's JSON are strings: a plugin that
/// turns one into a number loses its last digits.
///
/// ```no_run
/// # use rekindle_sdk::prelude::*;
/// # use rekindle_sdk::events::ResponseVerdict;
/// # struct P;
/// # fn start() {
/// events::on_response("GET /users/:id/profile", |_: &mut P, res, route| {
///     rekindle_sdk::info!("the profile of {:?}: {}", route.param("id"), res.status);
///     ResponseVerdict::Pass
/// })
/// .ok();
/// # }
/// ```
pub fn on_response<P: 'static>(
    pattern: &str,
    f: impl Fn(&mut P, &HttpResponse, &Route) -> ResponseVerdict + 'static,
) -> Result<(), RouteError> {
    let f: Rest<HttpResponse, ResponseVerdict> =
        Rc::new(move |p, res, route| Some(f(p.downcast_mut::<P>()?, res, route)));
    route(pattern, |r| r.response = Some(f))
}

/// Why [`on_request`] or [`on_response`] didn't take a route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    /// The pattern isn't one.
    Pattern(String),
    /// No kind with REST routes was granted: the manifest needs
    /// `intercept-http` and the capability of the route's kind.
    NotGranted,
    /// The plugin has more patterns than the host takes.
    Limit,
}

fn route(pattern: &str, set: impl FnOnce(&mut Routed)) -> Result<(), RouteError> {
    let mut parsed = Routed::parse(pattern).ok_or_else(|| RouteError::Pattern(pattern.into()))?;
    let patterns = ROUTES.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(r) = m.iter_mut().find(|r| r.pattern == parsed.pattern) {
            set(r);
        } else {
            set(&mut parsed);
            m.push(parsed);
        }
        m.iter().map(|r| r.pattern.clone()).collect::<Vec<_>>()
    });
    if refused(raw::intercept_http(&ROUTABLE)).len() == ROUTABLE.len() {
        return Err(RouteError::NotGranted);
    }
    raw::intercept_http_routes(&patterns).map_err(|i| {
        let bad = patterns.get(i as usize).cloned().unwrap_or_default();
        ROUTES.with(|m| m.borrow_mut().retain(|r| r.pattern != bad));
        if bad == pattern.trim() {
            RouteError::Pattern(bad)
        } else {
            RouteError::Limit
        }
    })
}

/// The verdict of the closure for `event`'s kind, if there is one.
pub(crate) fn filter(state: &mut dyn Any, event: &Event) -> Option<Verdict> {
    let kind = kind_of(event)?;
    let f = FILTERS.with(|m| {
        m.borrow()
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, f)| f.clone())
    })?;
    f(state, event)
}

/// The verdict of the closure for the route of `req`, if there is one.
pub(crate) fn request(state: &mut dyn Any, req: &HttpRequest) -> Option<RequestVerdict> {
    let (f, route) = ROUTES.with(|m| {
        m.borrow().iter().find_map(|r| {
            let f = r.request.clone()?;
            Some((f, r.route(&req.method, &req.path)?))
        })
    })?;
    f(state, req, &route)
}

/// The verdict of the closure for the route of `res`, if there is one.
pub(crate) fn response(state: &mut dyn Any, res: &HttpResponse) -> Option<ResponseVerdict> {
    let (f, route) = ROUTES.with(|m| {
        m.borrow().iter().find_map(|r| {
            let f = r.response.clone()?;
            Some((f, r.route(&res.method, &res.path)?))
        })
    })?;
    f(state, res, &route)
}

/// Forget every closure, as when the plugin deactivates.
pub(crate) fn reset() {
    FILTERS.with(|m| m.borrow_mut().clear());
    ROUTES.with(|m| m.borrow_mut().clear());
}

/// The JSON body of a request or a response, parsed. `None` without a body,
/// or when it isn't JSON.
#[cfg(feature = "serde")]
pub fn json(body: Option<&str>) -> Option<serde_json::Value> {
    serde_json::from_str(body?).ok()
}

fn refused(
    results: Vec<(EventKind, Result<(), SubscribeError>)>,
) -> Vec<(EventKind, SubscribeError)> {
    results
        .into_iter()
        .filter_map(|(k, r)| r.err().map(|e| (k, e)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_matches_its_method_and_segments_and_names_them() {
        let r = Routed::parse("GET /users/:id/profile").unwrap();
        let got = r
            .route("get", "/users/12/profile?with_mutual_guilds=true")
            .unwrap();
        assert_eq!(got.param("id"), Some("12"));
        assert!(r.route("POST", "/users/12/profile").is_none());
        assert!(r.route("GET", "/users/12").is_none());
        let rest = Routed::parse("/channels/:c/*").unwrap();
        assert!(rest.route("PATCH", "/channels/1/messages/2").is_some());
        assert!(Routed::parse("users").is_none());
    }
}
