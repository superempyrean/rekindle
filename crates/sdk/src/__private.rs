//! Glue the `plugin!` macro expands to. Not public API.

use std::any::Any;
use std::cell::{Cell, RefCell};

pub use rekindle_plugin_api::exports::rekindle::plugin::compose_handler::Guest as ComposeHandler;
pub use rekindle_plugin_api::exports::rekindle::plugin::event_filter::Guest as EventFilter;
pub use rekindle_plugin_api::exports::rekindle::plugin::event_handler::Guest as EventHandler;
pub use rekindle_plugin_api::exports::rekindle::plugin::http_filter::Guest as HttpFilter;
pub use rekindle_plugin_api::exports::rekindle::plugin::lifecycle::Guest as Lifecycle;
pub use rekindle_plugin_api::exports::rekindle::plugin::notification_filter::Guest as NotificationFilter;
pub use rekindle_plugin_api::exports::rekindle::plugin::renderer::Guest as Renderer;
pub use rekindle_plugin_api::exports::rekindle::plugin::timer_handler::Guest as TimerHandler;
pub use rekindle_plugin_api::exports::rekindle::plugin::ui_handler::Guest as UiHandler;
pub use rekindle_plugin_api::exports::rekindle::plugin::ui_tree_handler::Guest as UiTreeHandler;

use std::collections::HashMap;
use std::rc::Rc;

use crate::render::{RenderInput, Transform};
use crate::{Capability, Event, Granted, Plugin, SlotClick, SlotEvent, UiEvent};

/// A closure on a slot item.
pub type SlotCallback = Rc<dyn Fn(&mut dyn Any, &SlotClick)>;

thread_local! {
    // Wasm guests are single-threaded and the host never re-enters a plugin
    // while it is running, so a RefCell is enough.
    static STATE: RefCell<Option<Box<dyn Any>>> = const { RefCell::new(None) };
    static HOOKED: Cell<bool> = const { Cell::new(false) };
    /// By slot and item id.
    static SLOTS: RefCell<HashMap<(String, String), SlotCallback>> = RefCell::new(HashMap::new());
    /// Bumped when the user switches account, which swaps the plugin's
    /// storage.
    static ACCOUNT: Cell<u64> = const { Cell::new(0) };
}

/// `f` as a [`SlotCallback`] on plugin state `P`.
pub fn slot_callback<P: 'static>(f: impl Fn(&mut P, &SlotClick) + 'static) -> SlotCallback {
    Rc::new(move |p, c| {
        if let Some(p) = p.downcast_mut::<P>() {
            f(p, c);
        }
    })
}

/// Set or clear the closure of a slot item.
pub fn set_slot_callback(slot: &str, item: &str, callback: Option<SlotCallback>) {
    SLOTS.with(|m| {
        let key = (slot.to_string(), item.to_string());
        let mut m = m.borrow_mut();
        match callback {
            Some(c) => m.insert(key, c),
            None => m.remove(&key),
        };
    });
}

/// A UI event: the notice's button, a press on one of the client's
/// elements, a `wire-raw` handler or a render accessory's button.
pub fn on_ui<P: Plugin>(ev: UiEvent) {
    with::<P>(|p| p.on_ui(ev));
}

/// Tree events: one on a node with a closure for it runs the closure, and
/// the others go to [`Plugin::on_tree_event`].
pub fn on_tree_events<P: Plugin>(batch: Vec<crate::tree::TreeEvent>) {
    for ev in batch {
        if with_ret::<P, _>(|p| crate::tree::dispatch(&ev, p as &mut dyn Any)).unwrap_or(false) {
            continue;
        }
        with::<P>(|p| p.on_tree_event(ev));
    }
}

/// An event of a kind the plugin intercepts: its closure's verdict, or
/// `pass`.
pub fn intercept<P: Plugin>(ev: &Event) -> crate::events::Verdict {
    with_ret::<P, _>(|p| crate::events::filter(p as &mut dyn Any, ev))
        .flatten()
        .unwrap_or(crate::events::Verdict::Pass)
}

/// A REST request on one of the plugin's routes: its closure's verdict, or
/// `pass`.
pub fn request<P: Plugin>(req: &crate::events::HttpRequest) -> crate::events::RequestVerdict {
    with_ret::<P, _>(|p| crate::events::request(p as &mut dyn Any, req))
        .flatten()
        .unwrap_or(crate::events::RequestVerdict::Pass)
}

/// The response to a request on one of the plugin's routes.
pub fn response<P: Plugin>(res: &crate::events::HttpResponse) -> crate::events::ResponseVerdict {
    with_ret::<P, _>(|p| crate::events::response(p as &mut dyn Any, res))
        .flatten()
        .unwrap_or(crate::events::ResponseVerdict::Pass)
}

/// The user closed a root.
pub fn on_closed<P: Plugin>(root: crate::tree::NodeId) {
    crate::tree::closed(root);
    with::<P>(|p| p.on_closed(root));
}

/// A slot event: a click on an item with a closure runs it, everything else
/// goes to [`Plugin::on_slot`]. A profile opening first draws the section
/// the plugin gave a view.
pub fn on_slot<P: Plugin>(ev: SlotEvent) {
    if let SlotEvent::ProfileOpened((section, user)) = &ev {
        crate::slots::profile_opened(section, user);
    }
    let cb = match &ev {
        SlotEvent::Clicked(c) => {
            SLOTS.with(|m| m.borrow().get(&(c.slot.clone(), c.item.clone())).cloned())
        }
        _ => None,
    };
    match (cb, ev) {
        (Some(cb), SlotEvent::Clicked(c)) => with::<P>(|p| cb(p as &mut dyn Any, &c)),
        (_, ev) => with::<P>(|p| p.on_slot(ev)),
    }
}

/// Events, after noting an account switch.
pub fn on_events<P: Plugin>(batch: Vec<Event>) {
    if batch.iter().any(|e| matches!(e, Event::AccountSwitched(_))) {
        ACCOUNT.with(|a| a.set(a.get() + 1));
    }
    with::<P>(|p| p.on_events(batch));
}

/// How many times the user switched account since the plugin loaded.
pub fn account() -> u64 {
    ACCOUNT.with(Cell::get)
}

pub fn activate<P: Plugin>(granted: Vec<Capability>) -> Result<(), String> {
    install_panic_hook();
    let plugin = P::activate(&Granted(granted))?;
    STATE.with(|s| *s.borrow_mut() = Some(Box::new(plugin)));
    flush::<P>();
    Ok(())
}

pub fn deactivate<P: Plugin>() {
    with::<P>(Plugin::deactivate);
    STATE.with(|s| *s.borrow_mut() = None);
    SLOTS.with(|m| m.borrow_mut().clear());
    crate::tree::reset();
    crate::events::reset();
}

/// Runs the open views on the plugin's state and sends what changed. The
/// `plugin!` exports call it after every call that had `&mut self`.
pub fn flush<P: Plugin>() {
    with::<P>(|p| crate::tree::render(p as &dyn Any));
}

/// Runs `f` on the active plugin; does nothing before `activate`.
pub fn with<P: Plugin>(f: impl FnOnce(&mut P)) {
    with_ret(f);
}

/// Runs `f` on the active plugin and returns its value, or `None` before
/// `activate`.
pub fn with_ret<P: Plugin, R>(f: impl FnOnce(&mut P) -> R) -> Option<R> {
    STATE.with(|s| {
        s.borrow_mut()
            .as_mut()
            .and_then(|b| b.downcast_mut::<P>())
            .map(f)
    })
}

/// The render isolate never activates; this sets up what `activate` would
/// have.
pub fn isolate_init() {
    install_panic_hook();
}

/// One transform list per input, in order. The host discards a batch whose
/// length doesn't match.
pub fn render<P: Plugin>(batch: &[RenderInput]) -> Vec<Vec<Transform>> {
    isolate_init();
    batch.iter().map(P::render).collect()
}

fn install_panic_hook() {
    if HOOKED.with(|h| h.replace(true)) {
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        crate::log(crate::LogLevel::Error, &format!("plugin panicked: {info}"));
    }));
}
