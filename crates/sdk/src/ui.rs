//! Panels, modals, settings-page extras, palette commands, keybinds,
//! toasts, notices, images and navigation (requires `ui`).
//!
//! ```no_run
//! # use rekindle_sdk::prelude::*;
//! Panel::new("settings", "My plugin")
//!     .heading("Appearance")
//!     .toggle("compact", "Compact mode", true)
//!     .color_picker("accent", "Accent", Color::rgb(88, 101, 242))
//!     .show();
//! ```

use std::cell::RefCell;
use std::collections::BTreeSet;

use crate::components;
use crate::raw::rekindle::plugin::types as t;
use crate::raw::rekindle::plugin::ui as raw;
use crate::tree::{self, Node, PropValue, RootKind, TreeError};
use crate::{Color, Icon, Span, Target, UiEvent, UiValue};
pub use raw::{Notice, ProfileArt, ToastKind, UiError};
pub use t::Element;

/// The [`Plugin::on_ui`](crate::Plugin::on_ui) surface of the elements
/// under the plugin's settings page.
pub const SETTINGS_PAGE: &str = "settings-page";
/// The [`Plugin::on_ui`](crate::Plugin::on_ui) surface of the notice's
/// button.
pub const NOTICE: &str = "notice";

/// A panel the host renders with native widgets, built up with the
/// [`Elements`] methods.
///
/// An `on_*` method after an element runs its closure when the user changes
/// that element, with the plugin's state:
///
/// ```no_run
/// # use rekindle_sdk::prelude::*;
/// # struct Counter { n: u32 }
/// # impl Counter {
/// fn show(&self) {
///     Panel::new("main", "Counter")
///         .text(&format!("{} clicks", self.n))
///         .button("add", "Add one")
///         .on_click(|s: &mut Self| {
///             s.n += 1;
///             s.show();
///         })
///         .show();
/// }
/// # }
/// ```
///
/// Showing the panel replaces the closures of the panel with its id. An
/// event that no closure takes goes to [`Plugin::on_ui`](crate::Plugin::on_ui).
///
/// The panel is a `ui-tree` root: a page, a picker tab's body or a modal,
/// with one node per element. Showing it again sends only what changed.
#[derive(Clone)]
pub struct Panel {
    id: String,
    title: String,
    elements: Vec<Element>,
    handlers: Vec<(String, crate::__private::UiCallback)>,
}

impl std::fmt::Debug for Panel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Panel")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("elements", &self.elements)
            .field(
                "handled",
                &self.handlers.iter().map(|(id, _)| id).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Panel {
    /// An empty panel. `id` is the surface its events carry.
    pub fn new(id: &str, title: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            elements: Vec::new(),
            handlers: Vec::new(),
        }
    }

    /// Shows the panel, replacing the one with the same id: on the plugin's
    /// page, or as the body of the plugin's emoji-picker tab with this id
    /// ([`slots::picker_tab`](crate::slots::picker_tab)).
    pub fn show(&self) {
        crate::__private::set_ui_callbacks(&self.id, self.handlers.clone());
        let (kind, root) = if picker_tab(&self.id) {
            (RootKind::PickerTab(self.id.clone()), components::column().0)
        } else {
            (RootKind::Page, components::page().title(&self.title).0)
        };
        if let Err(e) = show_root(&self.id, kind, root.id(&self.id), &self.elements) {
            crate::warn!("the panel `{}` wasn't shown: {e:?}", self.id);
        }
    }

    /// Shows the panel as a modal dialog over the client. A plugin has one
    /// modal at a time, and the user can always dismiss it. It opens only
    /// during a user gesture; once open, showing it again changes it at
    /// any time.
    pub fn show_modal(&self) {
        crate::__private::set_ui_callbacks(&self.id, self.handlers.clone());
        if tree::root_of(&self.id).is_none() {
            tree::close_kind(&RootKind::Modal);
        }
        let root = components::modal().title(&self.title).id(&self.id).0;
        if let Err(e) = show_root(&self.id, RootKind::Modal, root, &self.elements) {
            crate::warn!("the modal `{}` wasn't shown: {e:?}", self.id);
        }
    }

    /// The panel's elements.
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// Runs `f` when the user clicks the button added last.
    #[track_caller]
    pub fn on_click<P: 'static>(self, f: impl Fn(&mut P) + 'static) -> Self {
        self.on(
            |v| matches!(v, UiValue::Clicked).then_some(()),
            move |p, ()| f(p),
        )
    }

    /// Runs `f` with the text of the text field added last when the user
    /// changes it.
    #[track_caller]
    pub fn on_text<P: 'static>(self, f: impl Fn(&mut P, String) + 'static) -> Self {
        self.on(
            |v| match v {
                UiValue::Text(t) => Some(t.clone()),
                _ => None,
            },
            f,
        )
    }

    /// Runs `f` with the state of the toggle added last when the user flips
    /// it.
    #[track_caller]
    pub fn on_toggle<P: 'static>(self, f: impl Fn(&mut P, bool) + 'static) -> Self {
        self.on(
            |v| match v {
                UiValue::Toggled(on) => Some(*on),
                _ => None,
            },
            f,
        )
    }

    /// Runs `f` with the index the user picked in the drop-down added last.
    #[track_caller]
    pub fn on_select<P: 'static>(self, f: impl Fn(&mut P, u32) + 'static) -> Self {
        self.on(
            |v| match v {
                UiValue::Selected(i) => Some(*i),
                _ => None,
            },
            f,
        )
    }

    /// Runs `f` with the value of the slider added last when the user moves
    /// it.
    #[track_caller]
    pub fn on_number<P: 'static>(self, f: impl Fn(&mut P, f64) + 'static) -> Self {
        self.on(
            |v| match v {
                UiValue::Number(n) => Some(*n),
                _ => None,
            },
            f,
        )
    }

    /// Runs `f` with the colour the user picked in the colour picker added
    /// last.
    #[track_caller]
    pub fn on_color<P: 'static>(self, f: impl Fn(&mut P, Color) + 'static) -> Self {
        self.on(
            |v| match v {
                UiValue::Color(c) => Some(*c),
                _ => None,
            },
            f,
        )
    }

    /// Runs `f` with every value the element added last sends, such as a
    /// table's rows or a string list's items.
    #[track_caller]
    pub fn on_change<P: 'static>(self, f: impl Fn(&mut P, UiValue) + 'static) -> Self {
        self.on(|v| Some(v.clone()), f)
    }

    /// Keeps `f` for the element added last, for the values `take` returns
    /// something for. The others go to `on_ui`.
    #[track_caller]
    fn on<P: 'static, T: 'static>(
        mut self,
        take: fn(&UiValue) -> Option<T>,
        f: impl Fn(&mut P, T) + 'static,
    ) -> Self {
        let Some(id) = self.elements.last().and_then(element_id) else {
            panic!(
                "an `on_*` closure follows the element it is for, and the panel `{}` has no element with an id last",
                self.id
            );
        };
        let id = id.to_string();
        self.handlers.retain(|(e, _)| *e != id);
        self.handlers.push((
            id,
            crate::__private::ui_callback(move |p: &mut P, v| take(v).map(|t| f(p, t)).is_some()),
        ));
        self
    }
}

/// The id an element's events carry, if it has one.
fn element_id(e: &Element) -> Option<&str> {
    Some(match e {
        Element::Toggle(t) => &t.id,
        Element::Slider(s) => &s.id,
        Element::ColorPicker(c) => &c.id,
        Element::TextInput(t) => &t.id,
        Element::Button(b) => &b.id,
        Element::Select(s) => &s.id,
        Element::Table(t) => &t.id,
        Element::StringList(l) => &l.id,
        _ => return None,
    })
}

/// Element builders, shared by panels, modals, profile sections, message
/// accessories and the settings page's extras. A `Vec<Element>` has them
/// too.
pub trait Elements: Sized {
    /// Adds an element.
    fn element(self, e: Element) -> Self;

    /// Adds a heading.
    fn heading(self, text: &str) -> Self {
        self.element(Element::Heading(text.into()))
    }

    /// Adds a paragraph of text.
    fn text(self, text: &str) -> Self {
        self.element(Element::Text(text.into()))
    }

    /// Adds styled text, built from [`span`]s.
    fn rich_text(self, spans: Vec<Span>) -> Self {
        self.element(Element::RichText(spans))
    }

    /// Adds a horizontal rule.
    fn separator(self) -> Self {
        self.element(Element::Separator)
    }

    /// Adds a switch. Changes arrive as `UiValue::Toggled`.
    fn toggle(self, id: &str, label: &str, value: bool) -> Self {
        self.element(Element::Toggle(t::Toggle {
            id: id.into(),
            label: label.into(),
            value,
        }))
    }

    /// Adds a slider over `range` in steps of `step`. Changes arrive as
    /// `UiValue::Number`.
    fn slider(
        self,
        id: &str,
        label: &str,
        range: std::ops::RangeInclusive<f64>,
        step: f64,
        value: f64,
    ) -> Self {
        self.element(Element::Slider(t::Slider {
            id: id.into(),
            label: label.into(),
            min: *range.start(),
            max: *range.end(),
            step,
            value,
        }))
    }

    /// Adds a colour picker. Changes arrive as `UiValue::Color`.
    fn color_picker(self, id: &str, label: &str, value: Color) -> Self {
        self.element(Element::ColorPicker(t::ColorPicker {
            id: id.into(),
            label: label.into(),
            value,
        }))
    }

    /// Adds a one-line text field. Its whole text arrives as `UiValue::Text`
    /// after every edit in the client (desktop, Android and iOS). The
    /// `rekindle dev` preview sends it once, on Enter or when the field
    /// loses focus.
    fn text_input(self, id: &str, label: &str, value: &str, placeholder: &str) -> Self {
        self.element(Element::TextInput(t::TextInput {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            placeholder: placeholder.into(),
            multiline: false,
        }))
    }

    /// [`text_input`](Elements::text_input) with several lines.
    fn text_area(self, id: &str, label: &str, value: &str, placeholder: &str) -> Self {
        self.element(Element::TextInput(t::TextInput {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            placeholder: placeholder.into(),
            multiline: true,
        }))
    }

    /// Adds a button. Clicks arrive as `UiValue::Clicked`.
    fn button(self, id: &str, label: &str) -> Self {
        self.element(Element::Button(t::Button {
            id: id.into(),
            label: label.into(),
            icon: None,
            danger: false,
        }))
    }

    /// [`button`](Elements::button) with one of the client's icons.
    fn icon_button(self, id: &str, icon: Icon, label: &str) -> Self {
        self.element(Element::Button(t::Button {
            id: id.into(),
            label: label.into(),
            icon: Some(icon),
            danger: false,
        }))
    }

    /// [`button`](Elements::button) in the destructive style.
    fn danger_button(self, id: &str, label: &str) -> Self {
        self.element(Element::Button(t::Button {
            id: id.into(),
            label: label.into(),
            icon: None,
            danger: true,
        }))
    }

    /// Adds a drop-down of `options` with `selected` chosen. Changes arrive
    /// as `UiValue::Selected`.
    fn select(self, id: &str, label: &str, options: &[&str], selected: u32) -> Self {
        self.element(Element::Select(t::Select {
            id: id.into(),
            label: label.into(),
            options: options.iter().map(|o| (*o).to_string()).collect(),
            selected,
        }))
    }

    /// Adds an editable table: rows of cells, one per column. Edits arrive
    /// as `UiValue::Rows`.
    fn table(self, id: &str, label: &str, columns: &[&str], rows: Vec<Vec<String>>) -> Self {
        self.element(Element::Table(t::Table {
            id: id.into(),
            label: label.into(),
            columns: columns.iter().map(|c| (*c).to_string()).collect(),
            rows,
        }))
    }

    /// Adds an editable list of strings. Edits arrive as `UiValue::Items`.
    fn string_list(self, id: &str, label: &str, items: Vec<String>, placeholder: &str) -> Self {
        self.element(Element::StringList(t::StringList {
            id: id.into(),
            label: label.into(),
            items,
            placeholder: placeholder.into(),
        }))
    }

    /// Adds one of the plugin's images, registered with [`register_image`].
    fn image(self, id: &str, width: u32, height: u32) -> Self {
        self.element(Element::Image((id.into(), width, height)))
    }

    /// Adds a user, drawn the client's way with avatar and name.
    fn user(self, id: u64) -> Self {
        self.element(Element::User(id))
    }

    /// Adds a key/value row, such as ("Created", "3 years ago").
    fn field(self, key: &str, value: &str) -> Self {
        self.element(Element::Field((key.into(), value.into())))
    }
}

impl Elements for Panel {
    fn element(mut self, e: Element) -> Self {
        self.elements.push(e);
        self
    }
}

impl Elements for Vec<Element> {
    fn element(mut self, e: Element) -> Self {
        self.push(e);
        self
    }
}

/// A plain text run, for [`Elements::rich_text`] and the other places that
/// take spans. [`SpanExt`] styles it.
pub fn span(text: &str) -> Span {
    Span {
        text: text.into(),
        bold: false,
        italic: false,
        code: false,
        color: None,
        target: None,
    }
}

/// Styling for a [`Span`]: `span("x").bold().color_token("text-muted")`.
pub trait SpanExt {
    /// Makes it bold.
    fn bold(self) -> Self;
    /// Makes it italic.
    fn italic(self) -> Self;
    /// Shows it as inline code.
    fn code(self) -> Self;
    /// Colours it with a theme token, such as `"text-muted"`.
    fn color_token(self, token: &str) -> Self;
    /// Colours it with a fixed colour.
    fn color(self, c: Color) -> Self;
    /// Makes clicking it go to `t`. The host handles the click.
    fn target(self, t: Target) -> Self;
}

impl SpanExt for Span {
    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    fn code(mut self) -> Self {
        self.code = true;
        self
    }

    fn color_token(mut self, token: &str) -> Self {
        self.color = Some(t::SpanColor::Token(token.into()));
        self
    }

    fn color(mut self, c: Color) -> Self {
        self.color = Some(t::SpanColor::Rgba(c));
        self
    }

    fn target(mut self, target: Target) -> Self {
        self.target = Some(target);
        self
    }
}

/// Removes one of the plugin's panels.
pub fn remove_panel(id: &str) {
    crate::__private::set_ui_callbacks(id, Vec::new());
    tree::close(id);
}

/// Closes the plugin's modal.
pub fn close_modal() {
    tree::close_kind(&RootKind::Modal);
}

/// Elements under the plugin's generated settings page, for what the
/// schema can't express (a preview, a "test" button). Their events carry
/// the surface [`SETTINGS_PAGE`]. An empty list takes them down.
pub fn set_settings_extra(elements: &[Element]) {
    if elements.is_empty() {
        tree::close(SETTINGS_PAGE);
    } else if let Err(e) = show_elements(SETTINGS_PAGE, RootKind::SettingsExtra, elements) {
        crate::warn!("the settings page's extras weren't shown: {e:?}");
    }
}

thread_local! {
    /// The plugin's emoji-picker tabs, by item id.
    static PICKER_TABS: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// The surfaces element lists were shown under.
    static ELEMENT_ROOTS: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

pub(crate) fn note_picker_tab(id: &str, added: bool) {
    PICKER_TABS.with(|t| {
        let mut t = t.borrow_mut();
        if added {
            t.insert(id.to_string());
        } else {
            t.remove(id);
        }
    });
}

fn picker_tab(id: &str) -> bool {
    PICKER_TABS.with(|t| t.borrow().contains(id))
}

/// Shows `elements` under a `column` root of `kind` at `surface`.
pub(crate) fn show_elements(
    surface: &str,
    kind: RootKind,
    elements: &[Element],
) -> Result<(), TreeError> {
    show_root(surface, kind, components::column().0, elements)
}

/// [`show_elements`] with an `id` on the root.
pub(crate) fn show_elements_with_id(
    surface: &str,
    id: &str,
    kind: RootKind,
    elements: &[Element],
) -> Result<(), TreeError> {
    show_root(surface, kind, components::column().id(id).0, elements)
}

fn show_root(
    surface: &str,
    kind: RootKind,
    root: Node,
    elements: &[Element],
) -> Result<(), TreeError> {
    let root = elements.iter().fold(root, |r, e| r.child(element_node(e)));
    ELEMENT_ROOTS.with(|r| r.borrow_mut().insert(surface.to_string()));
    tree::show(surface, kind, root).map(|_| ())
}

/// The `ui-error` a tree error stands for, for calls that returned one
/// before they drew trees.
pub(crate) fn ui_error(e: TreeError) -> UiError {
    match e {
        TreeError::Unavailable => UiError::Unavailable,
        TreeError::Invalid => UiError::Invalid,
        TreeError::Limit => UiError::Limit,
        TreeError::NoGesture => UiError::NoGesture,
        TreeError::NotFound => UiError::NotFound,
    }
}

/// The node an element is drawn as. Its events carry the element's id.
fn element_node(e: &Element) -> Node {
    use components as c;
    let key = |n: Node, id: &str| n.id(id).key(id);
    match e {
        Element::Heading(t) => c::text().heading().content(t).into(),
        Element::Text(t) => c::text().content(t).into(),
        Element::RichText(spans) => spans
            .iter()
            .fold(c::text(), |b, s| match span_node(s) {
                Some(n) => b.span(n),
                None => b.content(&s.text),
            })
            .into(),
        Element::Separator => c::separator().into(),
        Element::Toggle(x) => key(
            c::switch().label(&x.label).on(x.value).listen_change().0,
            &x.id,
        ),
        Element::Slider(x) => key(
            c::slider()
                .label(&x.label)
                .min(x.min)
                .max(x.max)
                .step(x.step)
                .value(x.value)
                .listen_change()
                .0,
            &x.id,
        ),
        Element::ColorPicker(x) => key(
            c::color_picker()
                .label(&x.label)
                .value(x.value)
                .listen_change()
                .0,
            &x.id,
        ),
        Element::TextInput(x) => {
            let b = c::input()
                .label(&x.label)
                .value(&x.value)
                .placeholder(&x.placeholder)
                .listen_input();
            let b = if x.multiline { b.multiline() } else { b };
            key(b.0, &x.id)
        }
        Element::Button(x) => {
            let mut b = c::button().label(&x.label).listen_press();
            if let Some(i) = x.icon {
                b = b.icon(icon_name(i));
            }
            if x.danger {
                b = b.danger();
            }
            key(b.0, &x.id)
        }
        Element::Select(x) => key(
            c::select()
                .label(&x.label)
                .options(x.options.iter().cloned())
                .selected(f64::from(x.selected))
                .listen_change()
                .0,
            &x.id,
        ),
        Element::Table(x) => key(
            c::table()
                .label(&x.label)
                .columns(x.columns.iter().cloned())
                .rows(x.rows.concat())
                .listen_change()
                .0,
            &x.id,
        ),
        Element::StringList(x) => key(
            c::string_list()
                .label(&x.label)
                .items(x.items.iter().cloned())
                .placeholder(&x.placeholder)
                .listen_change()
                .0,
            &x.id,
        ),
        Element::Image((asset, w, h)) => c::image()
            .asset(asset)
            .width(f64::from(*w))
            .height(f64::from(*h))
            .into(),
        Element::User(id) => c::avatar().user(&id.to_string()).into(),
        Element::Field((k, v)) => c::field().label(k).value(v).into(),
    }
}

/// The `span` node a styled or clickable span is drawn as; `None` for plain
/// text. A press on a span with a target goes there.
fn span_node(s: &Span) -> Option<components::builders::Span> {
    if !s.bold && !s.italic && !s.code && s.color.is_none() && s.target.is_none() {
        return None;
    }
    let mut n = components::span()
        .content(&s.text)
        .bold(s.bold)
        .italic(s.italic)
        .code(s.code);
    match &s.color {
        Some(t::SpanColor::Token(token)) => n = n.token(token),
        Some(t::SpanColor::Rgba(c)) => n = n.color(*c),
        None => {}
    }
    if let Some(target) = s.target.clone() {
        n = components::builders::Span(n.0.on_event("press", move |_| {
            if let Err(e) = navigate(&target) {
                crate::warn!("a span's target didn't open: {e:?}");
            }
        }));
    }
    Some(n)
}

/// The schema's name of one of the contract's icons.
fn icon_name(i: Icon) -> &'static str {
    let names = components::ICONS;
    names.get(i as usize).copied().unwrap_or("star")
}

/// What a tree event on a node is to the element lists.
pub(crate) enum ElementEvent {
    /// The node isn't one an element list drew.
    NotElement,
    /// It is, and the event stands for no panel event.
    Ignored,
    Ui(UiEvent),
}

/// The panel event a tree event on a node of an element list stands for.
pub(crate) fn ui_event_of(ev: &tree::TreeEvent) -> ElementEvent {
    use tree::TreeValue as V;
    let Some(h) = tree::handle_of(ev.node) else {
        return ElementEvent::NotElement;
    };
    if !ELEMENT_ROOTS.with(|r| r.borrow().contains(&h.surface)) {
        return ElementEvent::NotElement;
    }
    let Some(element) = h.id.clone() else {
        return ElementEvent::Ignored;
    };
    let value = match (h.component, ev.kind.as_str(), &ev.value) {
        (_, "press", _) => UiValue::Clicked,
        ("switch", "change", V::Flag(b)) => UiValue::Toggled(*b),
        (_, "change", V::Number(n)) => UiValue::Number(*n),
        (_, "change", V::Color(c)) => UiValue::Color(*c),
        ("input", "input", V::Text(s)) => UiValue::Text(s.clone()),
        (_, "change", V::Index(i)) => UiValue::Selected(*i),
        ("table", "change", V::Texts(cells)) => {
            let width = match h.prop("columns") {
                Some(PropValue::Texts(c)) => c.len().max(1),
                _ => 1,
            };
            UiValue::Rows(cells.chunks(width).map(<[String]>::to_vec).collect())
        }
        (_, "change", V::Texts(items)) => UiValue::Items(items.clone()),
        _ => return ElementEvent::Ignored,
    };
    ElementEvent::Ui(UiEvent {
        surface: h.surface,
        element,
        value,
    })
}

/// Adds a command-palette entry. Picking it calls
/// [`Plugin::on_command`](crate::Plugin::on_command) with `id`.
pub fn register_command(id: &str, title: &str) {
    raw::register_command(id, title);
}

/// Removes a command-palette entry.
pub fn unregister_command(id: &str) {
    raw::unregister_command(id);
}

/// Adds a keybind to the client's keybind settings, where the user can
/// rebind it. It works only while the client window has focus. `default`
/// is written like `"Ctrl+Shift+K"`. Presses call
/// [`Plugin::on_keybind`](crate::Plugin::on_keybind) with `id`.
pub fn register_keybind(id: &str, label: &str, default: Option<&str>) -> Result<(), UiError> {
    raw::register_keybind(id, label, default)
}

/// Removes a keybind.
pub fn unregister_keybind(id: &str) {
    raw::unregister_keybind(id);
}

/// A transient message of kind `info`. The host shows at most 3 per 10 s.
pub fn toast(text: &str) {
    raw::show_toast(text, ToastKind::Info);
}

/// A transient message of another kind: `success`, `warning` or `error`.
pub fn toast_kind(text: &str, kind: ToastKind) {
    raw::show_toast(text, kind);
}

/// A banner across the top of the client, one per plugin, with an optional
/// button. The button's clicks carry the surface [`NOTICE`].
pub fn notice(text: &str, kind: ToastKind, button: Option<&str>) {
    raw::show_notice(&Notice {
        text: text.into(),
        kind,
        button: button.map(Into::into),
    });
}

/// Removes the plugin's notice.
pub fn dismiss_notice() {
    raw::dismiss_notice();
}

/// Registers a PNG of at most 256 KiB and 256x256 under `id`, for icons,
/// badges, panel images and rich-presence assets. Images come with the
/// plugin and are never fetched.
pub fn register_image(id: &str, png: &[u8]) -> Result<(), UiError> {
    raw::register_image(id, png)
}

/// Goes to a channel, message, guild or profile, as clicking it would. Only
/// during a user gesture.
pub fn navigate(to: &Target) -> Result<(), UiError> {
    raw::navigate(to)
}

/// Opens an https URL in the browser, after the client's "leaving Discord"
/// confirmation. Only during a user gesture.
pub fn open_url(url: &str) -> Result<(), UiError> {
    raw::open_url(url)
}

/// Opens the client's media viewer on an image the client has. Only during
/// a user gesture.
pub fn open_media(url: &str) -> Result<(), UiError> {
    raw::open_media(url)
}

/// Shows another avatar, banner or both for `user`, from images registered
/// with [`register_image`]. Only this client shows them; everyone else
/// still sees the user's own.
pub fn set_profile_art(
    user: u64,
    avatar: Option<&str>,
    banner: Option<&str>,
) -> Result<(), UiError> {
    raw::set_profile_art(
        user,
        Some(&ProfileArt {
            avatar: avatar.map(String::from),
            banner: banner.map(String::from),
        }),
    )
}

/// Shows `user`'s own avatar and banner again.
pub fn clear_profile_art(user: u64) -> Result<(), UiError> {
    raw::set_profile_art(user, None)
}

/// Keeps the client window above other windows, until the plugin unloads.
pub fn set_window_on_top(on_top: bool) -> Result<(), UiError> {
    raw::set_window_on_top(on_top)
}

/// Sets the client window's opacity, from 0.3 to 1, until the plugin
/// unloads.
pub fn set_window_opacity(opacity: f32) -> Result<(), UiError> {
    raw::set_window_opacity(opacity)
}
