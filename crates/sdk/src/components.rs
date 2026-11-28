// Generated from crates/plugin-api/components.toml by the plugin host's `components` test. Do not edit.

//! Builders for every `ui-tree` component, one function per component
//! and one method per prop, variant and event. A misspelt variant
//! doesn't compile. Each builder turns into a [`Node`] for a view
//! ([`tree::open`](crate::tree::open)) or [`tree::show`](crate::tree::show).
//! `on_*` methods take a closure on the plugin's state, `P`.

#![allow(
    clippy::return_self_not_must_use,
    reason = "builders are chained into a node, never called for their side effects"
)]

use crate::tree::PropValue;
pub use crate::tree::{Node, Press};

/// The icon names in the schema.
pub const ICONS: &[&str] = &[
    "star",
    "bookmark",
    "note",
    "palette",
    "bolt",
    "heart",
    "bell",
    "gear",
    "link",
    "search",
    "sparkle",
    "eye",
    "eye-off",
    "clock",
    "pin",
    "puzzle",
    "translate",
    "microphone",
    "headphones",
    "camera",
    "shield",
    "lock",
    "user",
    "users",
    "chat",
    "reply",
    "copy",
    "trash",
    "edit",
    "check",
    "cross",
    "info",
    "warning",
    "download",
    "upload",
    "globe",
    "code",
    "hash",
    "at",
    "smile",
    "image",
    "music",
    "play",
    "pause",
    "screen",
    "mobile",
    "browser",
    "controller",
];

/// The values of `align`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// `start`.
    Start,
    /// `center`.
    Center,
    /// `end`.
    End,
    /// `stretch`.
    Stretch,
}

impl Align {
    /// The value's name in the schema.
    pub fn as_str(self) -> &'static str {
        match self {
            Align::Start => "start",
            Align::Center => "center",
            Align::End => "end",
            Align::Stretch => "stretch",
        }
    }
}

/// The values of `gap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// `xs`.
    Xs,
    /// `sm`.
    Sm,
    /// `md`.
    Md,
    /// `lg`.
    Lg,
    /// `xl`.
    Xl,
}

impl Gap {
    /// The value's name in the schema.
    pub fn as_str(self) -> &'static str {
        match self {
            Gap::Xs => "xs",
            Gap::Sm => "sm",
            Gap::Md => "md",
            Gap::Lg => "lg",
            Gap::Xl => "xl",
        }
    }
}

/// The values of `justify`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    /// `start`.
    Start,
    /// `center`.
    Center,
    /// `end`.
    End,
    /// `between`.
    Between,
}

impl Justify {
    /// The value's name in the schema.
    pub fn as_str(self) -> &'static str {
        match self {
            Justify::Start => "start",
            Justify::Center => "center",
            Justify::End => "end",
            Justify::Between => "between",
        }
    }
}

/// A paragraph of text, from its `#text` and `span` children.
pub fn text<P>() -> builders::Text<P> {
    builders::Text(Node::new("text"))
}

/// A run of styled text inside `text`, from its `#text` children.
pub fn span<P>() -> builders::Span<P> {
    builders::Span(Node::new("span"))
}

/// A button. Its label is `label`, or its `#text` children.
pub fn button<P>() -> builders::Button<P> {
    builders::Button(Node::new("button"))
}

/// A text field. `input` fires per keystroke, coalesced to the latest value per host tick, and `submit` on Enter.
pub fn input<P>() -> builders::Input<P> {
    builders::Input(Node::new("input"))
}

/// An on/off switch with a label.
pub fn switch<P>() -> builders::Switch<P> {
    builders::Switch(Node::new("switch"))
}

/// A drop-down. `change` carries the index picked.
pub fn select<P>() -> builders::Select<P> {
    builders::Select(Node::new("select"))
}

/// A slider. `change` carries the value.
pub fn slider<P>() -> builders::Slider<P> {
    builders::Slider(Node::new("slider"))
}

/// A colour swatch that opens a picker. `change` carries the colour.
pub fn color_picker<P>() -> builders::ColorPicker<P> {
    builders::ColorPicker(Node::new("color-picker"))
}

/// A row of `tab` children with one selected. `change` carries the `value` of the tab picked.
pub fn tabs<P>() -> builders::Tabs<P> {
    builders::Tabs(Node::new("tabs"))
}

/// One tab of `tabs`. Its label is its `#text` children.
pub fn tab<P>() -> builders::Tab<P> {
    builders::Tab(Node::new("tab"))
}

/// Lays its children out left to right.
pub fn row<P>() -> builders::Row<P> {
    builders::Row(Node::new("row"))
}

/// Lays its children out top to bottom.
pub fn column<P>() -> builders::Column<P> {
    builders::Column(Node::new("column"))
}

/// Scrolls its children when they are taller than `max-height`.
pub fn scroll<P>() -> builders::Scroll<P> {
    builders::Scroll(Node::new("scroll"))
}

/// A horizontal rule.
pub fn separator<P>() -> builders::Separator<P> {
    builders::Separator(Node::new("separator"))
}

/// A user's avatar, drawn the client's way.
pub fn avatar<P>() -> builders::Avatar<P> {
    builders::Avatar(Node::new("avatar"))
}

/// One of the client's icons.
pub fn icon<P>() -> builders::Icon<P> {
    builders::Icon(Node::new("icon"))
}

/// One of the plugin's images, registered with `ui.register-image`.
pub fn image<P>() -> builders::Image<P> {
    builders::Image(Node::new("image"))
}

/// A small count or label, from its `#text` children.
pub fn badge<P>() -> builders::Badge<P> {
    builders::Badge(Node::new("badge"))
}

/// A key/value row, such as ("Created", "3 years ago").
pub fn field<P>() -> builders::Field<P> {
    builders::Field(Node::new("field"))
}

/// An editable table. `change` carries the rows, row after row, `columns` cells each.
pub fn table<P>() -> builders::Table<P> {
    builders::Table(Node::new("table"))
}

/// An editable list of strings. `change` carries the items.
pub fn string_list<P>() -> builders::StringList<P> {
    builders::StringList(Node::new("string-list"))
}

/// The root of a `popout` surface, beside one of the plugin's slot items.
pub fn popout<P>() -> builders::Popout<P> {
    builders::Popout(Node::new("popout"))
}

/// The root of a `modal` surface. A plugin has one modal open at a time.
pub fn modal<P>() -> builders::Modal<P> {
    builders::Modal(Node::new("modal"))
}

/// The root of a `page` surface: the plugin's page beside its generated settings.
pub fn page<P>() -> builders::Page<P> {
    builders::Page(Node::new("page"))
}

/// The builder of each component, one type per component.
pub mod builders {
    use super::{Align, Gap, Justify, Node, Press, PropValue};
    use crate::Color;

    /// A paragraph of text, from its `#text` and `span` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Text<P = ()>(pub Node<P>);

    impl<P> From<Text<P>> for Node<P> {
        fn from(b: Text<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Text<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "body"`.
        pub fn body(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("body".into())))
        }

        /// `variant = "muted"`.
        pub fn muted(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("muted".into())))
        }

        /// `variant = "heading"`.
        pub fn heading(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("heading".into())))
        }

        /// `variant = "subheading"`.
        pub fn subheading(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("subheading".into())))
        }

        /// `variant = "code"`.
        pub fn code(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("code".into())))
        }

        /// `variant = "danger"`.
        pub fn danger(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("danger".into())))
        }

        /// At most this many lines, then an ellipsis.
        pub fn lines(self, v: f64) -> Self {
            Self(self.0.set("lines", PropValue::Number(v)))
        }

        /// Adds a `#text` child.
        pub fn content(self, text: &str) -> Self {
            Self(self.0.child(Node::text(text)))
        }

        /// Adds a `span` child.
        pub fn span(self, span: Span<P>) -> Self {
            Self(self.0.child(span))
        }
    }

    /// A run of styled text inside `text`, from its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Span<P = ()>(pub Node<P>);

    impl<P> From<Span<P>> for Node<P> {
        fn from(b: Span<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Span<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// Bold.
        pub fn bold(self, v: bool) -> Self {
            Self(self.0.set("bold", PropValue::Flag(v)))
        }

        /// In the code font.
        pub fn code(self, v: bool) -> Self {
            Self(self.0.set("code", PropValue::Flag(v)))
        }

        /// A plugin colour.
        pub fn color(self, v: Color) -> Self {
            Self(self.0.set("color", PropValue::Color(v)))
        }

        /// Italic.
        pub fn italic(self, v: bool) -> Self {
            Self(self.0.set("italic", PropValue::Flag(v)))
        }

        /// A theme token for the colour, such as `text-muted`. It wins over `color`.
        pub fn token(self, v: &str) -> Self {
            Self(self.0.set("token", PropValue::Text(v.into())))
        }

        /// Adds a `#text` child.
        pub fn content(self, text: &str) -> Self {
            Self(self.0.child(Node::text(text)))
        }

        /// Listens for `press`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }

        /// Runs `f` on `press`, with the modifier keys held.
        pub fn on_press(self, f: impl Fn(&mut P, Press) + 'static) -> Self {
            Self(self.0.on("press", f))
        }
    }

    /// A button. Its label is `label`, or its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Button<P = ()>(pub Node<P>);

    impl<P> From<Button<P>> for Node<P> {
        fn from(b: Button<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Button<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "secondary"`.
        pub fn secondary(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("secondary".into())))
        }

        /// `variant = "primary"`.
        pub fn primary(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("primary".into())))
        }

        /// `variant = "danger"`.
        pub fn danger(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("danger".into())))
        }

        /// `variant = "ghost"`.
        pub fn ghost(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("ghost".into())))
        }

        /// `variant = "pill"`.
        pub fn pill(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("pill".into())))
        }

        /// `variant = "icon"`.
        pub fn icon_only(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("icon".into())))
        }

        /// Highlighted, as a toggle that is on.
        pub fn active(self, v: bool) -> Self {
            Self(self.0.set("active", PropValue::Flag(v)))
        }

        /// Drawn dimmed. Presses don't arrive.
        pub fn disabled(self, v: bool) -> Self {
            Self(self.0.set("disabled", PropValue::Flag(v)))
        }

        /// One of `icons()`.
        pub fn icon(self, v: &str) -> Self {
            Self(self.0.set("icon", PropValue::Text(v.into())))
        }

        /// The text, and the tooltip of an `icon` button.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// Shown on hover.
        pub fn tooltip(self, v: &str) -> Self {
            Self(self.0.set("tooltip", PropValue::Text(v.into())))
        }

        /// Adds a `#text` child.
        pub fn content(self, text: &str) -> Self {
            Self(self.0.child(Node::text(text)))
        }

        /// Listens for `press`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }

        /// Runs `f` on `press`, with the modifier keys held.
        pub fn on_press(self, f: impl Fn(&mut P, Press) + 'static) -> Self {
            Self(self.0.on("press", f))
        }
    }

    /// A text field. `input` fires per keystroke, coalesced to the latest value per host tick, and `submit` on Enter.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Input<P = ()>(pub Node<P>);

    impl<P> From<Input<P>> for Node<P> {
        fn from(b: Input<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Input<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "default"`.
        pub fn default(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("default".into())))
        }

        /// `variant = "search"`.
        pub fn search(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("search".into())))
        }

        /// `variant = "multiline"`.
        pub fn multiline(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("multiline".into())))
        }

        /// Takes the keyboard focus when its root opens.
        pub fn autofocus(self, v: bool) -> Self {
            Self(self.0.set("autofocus", PropValue::Flag(v)))
        }

        /// A label above the field.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// At most this many characters.
        pub fn max_length(self, v: f64) -> Self {
            Self(self.0.set("max-length", PropValue::Number(v)))
        }

        /// Shown while it is empty.
        pub fn placeholder(self, v: &str) -> Self {
            Self(self.0.set("placeholder", PropValue::Text(v.into())))
        }

        /// The text. A value equal to the last one the host reported is ignored, so a controlled field never fights the user's typing.
        pub fn value(self, v: &str) -> Self {
            Self(self.0.set("value", PropValue::Text(v.into())))
        }

        /// Listens for `input`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_input(self) -> Self {
            Self(self.0.listen("input"))
        }

        /// Runs `f` on `input`, with the field's text.
        pub fn on_input(self, f: impl Fn(&mut P, String) + 'static) -> Self {
            Self(self.0.on("input", f))
        }

        /// Listens for `submit`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_submit(self) -> Self {
            Self(self.0.listen("submit"))
        }

        /// Runs `f` on `submit`, with the field's text.
        pub fn on_submit(self, f: impl Fn(&mut P, String) + 'static) -> Self {
            Self(self.0.on("submit", f))
        }
    }

    /// An on/off switch with a label.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Switch<P = ()>(pub Node<P>);

    impl<P> From<Switch<P>> for Node<P> {
        fn from(b: Switch<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Switch<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// A second line under the label.
        pub fn description(self, v: &str) -> Self {
            Self(self.0.set("description", PropValue::Text(v.into())))
        }

        /// What it turns on.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// Its state.
        pub fn on(self, v: bool) -> Self {
            Self(self.0.set("on", PropValue::Flag(v)))
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the new state.
        pub fn on_change(self, f: impl Fn(&mut P, bool) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// A drop-down. `change` carries the index picked.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Select<P = ()>(pub Node<P>);

    impl<P> From<Select<P>> for Node<P> {
        fn from(b: Select<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Select<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// A label beside it.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// The choices.
        pub fn options(self, v: impl IntoIterator<Item = impl Into<String>>) -> Self {
            Self(self.0.set(
                "options",
                PropValue::Texts(v.into_iter().map(Into::into).collect()),
            ))
        }

        /// The index of the chosen one.
        pub fn selected(self, v: f64) -> Self {
            Self(self.0.set("selected", PropValue::Number(v)))
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the index picked.
        pub fn on_change(self, f: impl Fn(&mut P, u32) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// A slider. `change` carries the value.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Slider<P = ()>(pub Node<P>);

    impl<P> From<Slider<P>> for Node<P> {
        fn from(b: Slider<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Slider<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// A label above it.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// Labels spread evenly under it.
        pub fn markers(self, v: impl IntoIterator<Item = impl Into<String>>) -> Self {
            Self(self.0.set(
                "markers",
                PropValue::Texts(v.into_iter().map(Into::into).collect()),
            ))
        }

        /// The highest value.
        pub fn max(self, v: f64) -> Self {
            Self(self.0.set("max", PropValue::Number(v)))
        }

        /// The lowest value.
        pub fn min(self, v: f64) -> Self {
            Self(self.0.set("min", PropValue::Number(v)))
        }

        /// The step between values.
        pub fn step(self, v: f64) -> Self {
            Self(self.0.set("step", PropValue::Number(v)))
        }

        /// The value.
        pub fn value(self, v: f64) -> Self {
            Self(self.0.set("value", PropValue::Number(v)))
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the new value.
        pub fn on_change(self, f: impl Fn(&mut P, f64) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// A colour swatch that opens a picker. `change` carries the colour.
    #[derive(Debug, Clone, PartialEq)]
    pub struct ColorPicker<P = ()>(pub Node<P>);

    impl<P> From<ColorPicker<P>> for Node<P> {
        fn from(b: ColorPicker<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> ColorPicker<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// A label beside it.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// The colour.
        pub fn value(self, v: Color) -> Self {
            Self(self.0.set("value", PropValue::Color(v)))
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the colour picked.
        pub fn on_change(self, f: impl Fn(&mut P, Color) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// A row of `tab` children with one selected. `change` carries the `value` of the tab picked.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Tabs<P = ()>(pub Node<P>);

    impl<P> From<Tabs<P>> for Node<P> {
        fn from(b: Tabs<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Tabs<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "underline"`.
        pub fn underline(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("underline".into())))
        }

        /// `variant = "pill"`.
        pub fn pill(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("pill".into())))
        }

        /// The `value` of the selected tab.
        pub fn value(self, v: &str) -> Self {
            Self(self.0.set("value", PropValue::Text(v.into())))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the value picked.
        pub fn on_change(self, f: impl Fn(&mut P, String) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// One tab of `tabs`. Its label is its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Tab<P = ()>(pub Node<P>);

    impl<P> From<Tab<P>> for Node<P> {
        fn from(b: Tab<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Tab<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// What `change` reports when this tab is picked.
        pub fn value(self, v: &str) -> Self {
            Self(self.0.set("value", PropValue::Text(v.into())))
        }

        /// Adds a `#text` child.
        pub fn content(self, text: &str) -> Self {
            Self(self.0.child(Node::text(text)))
        }
    }

    /// Lays its children out left to right.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Row<P = ()>(pub Node<P>);

    impl<P> From<Row<P>> for Node<P> {
        fn from(b: Row<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Row<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "plain"`.
        pub fn plain(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("plain".into())))
        }

        /// `variant = "tile"`.
        pub fn tile(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("tile".into())))
        }

        /// `variant = "card"`.
        pub fn card(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("card".into())))
        }

        /// Across the row.
        pub fn align(self, v: Align) -> Self {
            Self(self.0.set("align", PropValue::Text(v.as_str().into())))
        }

        /// Space between the children.
        pub fn gap(self, v: Gap) -> Self {
            Self(self.0.set("gap", PropValue::Text(v.as_str().into())))
        }

        /// Along the row.
        pub fn justify(self, v: Justify) -> Self {
            Self(self.0.set("justify", PropValue::Text(v.as_str().into())))
        }

        /// Wraps onto more lines.
        pub fn wrap(self, v: bool) -> Self {
            Self(self.0.set("wrap", PropValue::Flag(v)))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `press`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }

        /// Runs `f` on `press`, with the modifier keys held.
        pub fn on_press(self, f: impl Fn(&mut P, Press) + 'static) -> Self {
            Self(self.0.on("press", f))
        }
    }

    /// Lays its children out top to bottom.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Column<P = ()>(pub Node<P>);

    impl<P> From<Column<P>> for Node<P> {
        fn from(b: Column<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Column<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "plain"`.
        pub fn plain(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("plain".into())))
        }

        /// `variant = "tile"`.
        pub fn tile(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("tile".into())))
        }

        /// `variant = "card"`.
        pub fn card(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("card".into())))
        }

        /// Across the column.
        pub fn align(self, v: Align) -> Self {
            Self(self.0.set("align", PropValue::Text(v.as_str().into())))
        }

        /// Space between the children.
        pub fn gap(self, v: Gap) -> Self {
            Self(self.0.set("gap", PropValue::Text(v.as_str().into())))
        }

        /// Along the column.
        pub fn justify(self, v: Justify) -> Self {
            Self(self.0.set("justify", PropValue::Text(v.as_str().into())))
        }

        /// Wraps into more columns.
        pub fn wrap(self, v: bool) -> Self {
            Self(self.0.set("wrap", PropValue::Flag(v)))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `press`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }

        /// Runs `f` on `press`, with the modifier keys held.
        pub fn on_press(self, f: impl Fn(&mut P, Press) + 'static) -> Self {
            Self(self.0.on("press", f))
        }
    }

    /// Scrolls its children when they are taller than `max-height`.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Scroll<P = ()>(pub Node<P>);

    impl<P> From<Scroll<P>> for Node<P> {
        fn from(b: Scroll<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Scroll<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// Lays the children out in this many columns.
        pub fn columns(self, v: f64) -> Self {
            Self(self.0.set("columns", PropValue::Number(v)))
        }

        /// In logical pixels.
        pub fn max_height(self, v: f64) -> Self {
            Self(self.0.set("max-height", PropValue::Number(v)))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }
    }

    /// A horizontal rule.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Separator<P = ()>(pub Node<P>);

    impl<P> From<Separator<P>> for Node<P> {
        fn from(b: Separator<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Separator<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }
    }

    /// A user's avatar, drawn the client's way.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Avatar<P = ()>(pub Node<P>);

    impl<P> From<Avatar<P>> for Node<P> {
        fn from(b: Avatar<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Avatar<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "md"`.
        pub fn md(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("md".into())))
        }

        /// `variant = "sm"`.
        pub fn sm(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("sm".into())))
        }

        /// `variant = "lg"`.
        pub fn lg(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("lg".into())))
        }

        /// The user's id.
        pub fn user(self, v: &str) -> Self {
            Self(self.0.set("user", PropValue::Text(v.into())))
        }

        /// Listens for `press`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }

        /// Runs `f` on `press`, with the modifier keys held.
        pub fn on_press(self, f: impl Fn(&mut P, Press) + 'static) -> Self {
            Self(self.0.on("press", f))
        }
    }

    /// One of the client's icons.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Icon<P = ()>(pub Node<P>);

    impl<P> From<Icon<P>> for Node<P> {
        fn from(b: Icon<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Icon<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// Its colour.
        pub fn color(self, v: Color) -> Self {
            Self(self.0.set("color", PropValue::Color(v)))
        }

        /// One of `icons()`.
        pub fn name(self, v: &str) -> Self {
            Self(self.0.set("name", PropValue::Text(v.into())))
        }

        /// In logical pixels.
        pub fn size(self, v: f64) -> Self {
            Self(self.0.set("size", PropValue::Number(v)))
        }
    }

    /// One of the plugin's images, registered with `ui.register-image`.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Image<P = ()>(pub Node<P>);

    impl<P> From<Image<P>> for Node<P> {
        fn from(b: Image<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Image<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// The image's id.
        pub fn asset(self, v: &str) -> Self {
            Self(self.0.set("asset", PropValue::Text(v.into())))
        }

        /// In logical pixels.
        pub fn height(self, v: f64) -> Self {
            Self(self.0.set("height", PropValue::Number(v)))
        }

        /// In logical pixels.
        pub fn width(self, v: f64) -> Self {
            Self(self.0.set("width", PropValue::Number(v)))
        }
    }

    /// A small count or label, from its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Badge<P = ()>(pub Node<P>);

    impl<P> From<Badge<P>> for Node<P> {
        fn from(b: Badge<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Badge<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// `variant = "mention"`.
        pub fn mention(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("mention".into())))
        }

        /// `variant = "new"`.
        pub fn new(self) -> Self {
            Self(self.0.set("variant", PropValue::Text("new".into())))
        }

        /// Adds a `#text` child.
        pub fn content(self, text: &str) -> Self {
            Self(self.0.child(Node::text(text)))
        }
    }

    /// A key/value row, such as ("Created", "3 years ago").
    #[derive(Debug, Clone, PartialEq)]
    pub struct Field<P = ()>(pub Node<P>);

    impl<P> From<Field<P>> for Node<P> {
        fn from(b: Field<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Field<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// The key.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// The value.
        pub fn value(self, v: &str) -> Self {
            Self(self.0.set("value", PropValue::Text(v.into())))
        }
    }

    /// An editable table. `change` carries the rows, row after row, `columns` cells each.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Table<P = ()>(pub Node<P>);

    impl<P> From<Table<P>> for Node<P> {
        fn from(b: Table<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Table<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// The column headings.
        pub fn columns(self, v: impl IntoIterator<Item = impl Into<String>>) -> Self {
            Self(self.0.set(
                "columns",
                PropValue::Texts(v.into_iter().map(Into::into).collect()),
            ))
        }

        /// A label above it.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// The cells, row after row.
        pub fn rows(self, v: impl IntoIterator<Item = impl Into<String>>) -> Self {
            Self(self.0.set(
                "rows",
                PropValue::Texts(v.into_iter().map(Into::into).collect()),
            ))
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the new list.
        pub fn on_change(self, f: impl Fn(&mut P, Vec<String>) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// An editable list of strings. `change` carries the items.
    #[derive(Debug, Clone, PartialEq)]
    pub struct StringList<P = ()>(pub Node<P>);

    impl<P> From<StringList<P>> for Node<P> {
        fn from(b: StringList<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> StringList<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// The strings.
        pub fn items(self, v: impl IntoIterator<Item = impl Into<String>>) -> Self {
            Self(self.0.set(
                "items",
                PropValue::Texts(v.into_iter().map(Into::into).collect()),
            ))
        }

        /// A label above it.
        pub fn label(self, v: &str) -> Self {
            Self(self.0.set("label", PropValue::Text(v.into())))
        }

        /// Shown in the field that adds one.
        pub fn placeholder(self, v: &str) -> Self {
            Self(self.0.set("placeholder", PropValue::Text(v.into())))
        }

        /// Listens for `change`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }

        /// Runs `f` on `change`, with the new list.
        pub fn on_change(self, f: impl Fn(&mut P, Vec<String>) + 'static) -> Self {
            Self(self.0.on("change", f))
        }
    }

    /// The root of a `popout` surface, beside one of the plugin's slot items.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Popout<P = ()>(pub Node<P>);

    impl<P> From<Popout<P>> for Node<P> {
        fn from(b: Popout<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Popout<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// Its title.
        pub fn title(self, v: &str) -> Self {
            Self(self.0.set("title", PropValue::Text(v.into())))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `dismiss`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_dismiss(self) -> Self {
            Self(self.0.listen("dismiss"))
        }

        /// Runs `f` on `dismiss`.
        pub fn on_dismiss(self, f: impl Fn(&mut P) + 'static) -> Self {
            Self(self.0.on("dismiss", move |p, ()| f(p)))
        }
    }

    /// The root of a `modal` surface. A plugin has one modal open at a time.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Modal<P = ()>(pub Node<P>);

    impl<P> From<Modal<P>> for Node<P> {
        fn from(b: Modal<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Modal<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// Its title.
        pub fn title(self, v: &str) -> Self {
            Self(self.0.set("title", PropValue::Text(v.into())))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `dismiss`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_dismiss(self) -> Self {
            Self(self.0.listen("dismiss"))
        }

        /// Runs `f` on `dismiss`.
        pub fn on_dismiss(self, f: impl Fn(&mut P) + 'static) -> Self {
            Self(self.0.on("dismiss", move |p, ()| f(p)))
        }
    }

    /// The root of a `page` surface: the plugin's page beside its generated settings.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Page<P = ()>(pub Node<P>);

    impl<P> From<Page<P>> for Node<P> {
        fn from(b: Page<P>) -> Node<P> {
            b.0
        }
    }

    impl<P: 'static> Page<P> {
        /// The node's `id`: a handle for tests and for hosts that draw it as a panel.
        pub fn id(self, id: &str) -> Self {
            Self(self.0.id(id))
        }

        /// Matches the node with the one with the same key shown before.
        pub fn key(self, key: &str) -> Self {
            Self(self.0.key(key))
        }

        /// Its title.
        pub fn title(self, v: &str) -> Self {
            Self(self.0.set("title", PropValue::Text(v.into())))
        }

        /// Adds a child.
        pub fn child(self, child: impl Into<Node<P>>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds a child if there is one.
        pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {
            match child {
                Some(c) => self.child(c),
                None => self,
            }
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `dismiss`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).
        pub fn listen_dismiss(self) -> Self {
            Self(self.0.listen("dismiss"))
        }

        /// Runs `f` on `dismiss`.
        pub fn on_dismiss(self, f: impl Fn(&mut P) + 'static) -> Self {
            Self(self.0.on("dismiss", move |p, ()| f(p)))
        }
    }
}
