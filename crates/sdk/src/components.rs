// Generated from crates/plugin-api/components.toml by the plugin host's `components` test. Do not edit.

//! Builders for every `ui-tree` component, one function per component
//! and one method per prop, variant and event. A misspelt variant
//! doesn't compile. Each builder turns into a [`Node`] for
//! [`tree::show`](crate::tree::show).

#![allow(
    clippy::return_self_not_must_use,
    reason = "builders are chained into a node, never called for their side effects"
)]

use crate::tree::{Node, PropValue};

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
pub fn text() -> builders::Text {
    builders::Text(Node::new("text"))
}

/// A run of styled text inside `text`, from its `#text` children.
pub fn span() -> builders::Span {
    builders::Span(Node::new("span"))
}

/// A button. Its label is `label`, or its `#text` children.
pub fn button() -> builders::Button {
    builders::Button(Node::new("button"))
}

/// A text field. `input` fires per keystroke, coalesced to the latest value per host tick, and `submit` on Enter.
pub fn input() -> builders::Input {
    builders::Input(Node::new("input"))
}

/// An on/off switch with a label.
pub fn switch() -> builders::Switch {
    builders::Switch(Node::new("switch"))
}

/// A drop-down. `change` carries the index picked.
pub fn select() -> builders::Select {
    builders::Select(Node::new("select"))
}

/// A slider. `change` carries the value.
pub fn slider() -> builders::Slider {
    builders::Slider(Node::new("slider"))
}

/// A colour swatch that opens a picker. `change` carries the colour.
pub fn color_picker() -> builders::ColorPicker {
    builders::ColorPicker(Node::new("color-picker"))
}

/// A row of `tab` children with one selected. `change` carries the `value` of the tab picked.
pub fn tabs() -> builders::Tabs {
    builders::Tabs(Node::new("tabs"))
}

/// One tab of `tabs`. Its label is its `#text` children.
pub fn tab() -> builders::Tab {
    builders::Tab(Node::new("tab"))
}

/// Lays its children out left to right.
pub fn row() -> builders::Row {
    builders::Row(Node::new("row"))
}

/// Lays its children out top to bottom.
pub fn column() -> builders::Column {
    builders::Column(Node::new("column"))
}

/// Scrolls its children when they are taller than `max-height`.
pub fn scroll() -> builders::Scroll {
    builders::Scroll(Node::new("scroll"))
}

/// A horizontal rule.
pub fn separator() -> builders::Separator {
    builders::Separator(Node::new("separator"))
}

/// A user's avatar, drawn the client's way.
pub fn avatar() -> builders::Avatar {
    builders::Avatar(Node::new("avatar"))
}

/// One of the client's icons.
pub fn icon() -> builders::Icon {
    builders::Icon(Node::new("icon"))
}

/// One of the plugin's images, registered with `ui.register-image`.
pub fn image() -> builders::Image {
    builders::Image(Node::new("image"))
}

/// A small count or label, from its `#text` children.
pub fn badge() -> builders::Badge {
    builders::Badge(Node::new("badge"))
}

/// A key/value row, such as ("Created", "3 years ago").
pub fn field() -> builders::Field {
    builders::Field(Node::new("field"))
}

/// An editable table. `change` carries the rows, row after row, `columns` cells each.
pub fn table() -> builders::Table {
    builders::Table(Node::new("table"))
}

/// An editable list of strings. `change` carries the items.
pub fn string_list() -> builders::StringList {
    builders::StringList(Node::new("string-list"))
}

/// The root of a `popout` surface, beside one of the plugin's slot items.
pub fn popout() -> builders::Popout {
    builders::Popout(Node::new("popout"))
}

/// The root of a `modal` surface. A plugin has one modal open at a time.
pub fn modal() -> builders::Modal {
    builders::Modal(Node::new("modal"))
}

/// The root of a `page` surface: the plugin's page beside its generated settings.
pub fn page() -> builders::Page {
    builders::Page(Node::new("page"))
}

/// The builder of each component, one type per component.
pub mod builders {
    use super::{Align, Gap, Justify, Node, PropValue};
    use crate::Color;

    /// A paragraph of text, from its `#text` and `span` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Text(pub Node);

    impl From<Text> for Node {
        fn from(b: Text) -> Node {
            b.0
        }
    }

    impl Text {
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
        pub fn span(self, span: Span) -> Self {
            Self(self.0.child(span))
        }
    }

    /// A run of styled text inside `text`, from its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Span(pub Node);

    impl From<Span> for Node {
        fn from(b: Span) -> Node {
            b.0
        }
    }

    impl Span {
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

        /// Listens for `press`.
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }
    }

    /// A button. Its label is `label`, or its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Button(pub Node);

    impl From<Button> for Node {
        fn from(b: Button) -> Node {
            b.0
        }
    }

    impl Button {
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

        /// Listens for `press`.
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }
    }

    /// A text field. `input` fires per keystroke, coalesced to the latest value per host tick, and `submit` on Enter.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Input(pub Node);

    impl From<Input> for Node {
        fn from(b: Input) -> Node {
            b.0
        }
    }

    impl Input {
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

        /// Listens for `input`.
        pub fn listen_input(self) -> Self {
            Self(self.0.listen("input"))
        }

        /// Listens for `submit`.
        pub fn listen_submit(self) -> Self {
            Self(self.0.listen("submit"))
        }
    }

    /// An on/off switch with a label.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Switch(pub Node);

    impl From<Switch> for Node {
        fn from(b: Switch) -> Node {
            b.0
        }
    }

    impl Switch {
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

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// A drop-down. `change` carries the index picked.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Select(pub Node);

    impl From<Select> for Node {
        fn from(b: Select) -> Node {
            b.0
        }
    }

    impl Select {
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

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// A slider. `change` carries the value.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Slider(pub Node);

    impl From<Slider> for Node {
        fn from(b: Slider) -> Node {
            b.0
        }
    }

    impl Slider {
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

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// A colour swatch that opens a picker. `change` carries the colour.
    #[derive(Debug, Clone, PartialEq)]
    pub struct ColorPicker(pub Node);

    impl From<ColorPicker> for Node {
        fn from(b: ColorPicker) -> Node {
            b.0
        }
    }

    impl ColorPicker {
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

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// A row of `tab` children with one selected. `change` carries the `value` of the tab picked.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Tabs(pub Node);

    impl From<Tabs> for Node {
        fn from(b: Tabs) -> Node {
            b.0
        }
    }

    impl Tabs {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// One tab of `tabs`. Its label is its `#text` children.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Tab(pub Node);

    impl From<Tab> for Node {
        fn from(b: Tab) -> Node {
            b.0
        }
    }

    impl Tab {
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
    pub struct Row(pub Node);

    impl From<Row> for Node {
        fn from(b: Row) -> Node {
            b.0
        }
    }

    impl Row {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `press`.
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }
    }

    /// Lays its children out top to bottom.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Column(pub Node);

    impl From<Column> for Node {
        fn from(b: Column) -> Node {
            b.0
        }
    }

    impl Column {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `press`.
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }
    }

    /// Scrolls its children when they are taller than `max-height`.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Scroll(pub Node);

    impl From<Scroll> for Node {
        fn from(b: Scroll) -> Node {
            b.0
        }
    }

    impl Scroll {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }
    }

    /// A horizontal rule.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Separator(pub Node);

    impl From<Separator> for Node {
        fn from(b: Separator) -> Node {
            b.0
        }
    }

    impl Separator {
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
    pub struct Avatar(pub Node);

    impl From<Avatar> for Node {
        fn from(b: Avatar) -> Node {
            b.0
        }
    }

    impl Avatar {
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

        /// Listens for `press`.
        pub fn listen_press(self) -> Self {
            Self(self.0.listen("press"))
        }
    }

    /// One of the client's icons.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Icon(pub Node);

    impl From<Icon> for Node {
        fn from(b: Icon) -> Node {
            b.0
        }
    }

    impl Icon {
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
    pub struct Image(pub Node);

    impl From<Image> for Node {
        fn from(b: Image) -> Node {
            b.0
        }
    }

    impl Image {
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
    pub struct Badge(pub Node);

    impl From<Badge> for Node {
        fn from(b: Badge) -> Node {
            b.0
        }
    }

    impl Badge {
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
    pub struct Field(pub Node);

    impl From<Field> for Node {
        fn from(b: Field) -> Node {
            b.0
        }
    }

    impl Field {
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
    pub struct Table(pub Node);

    impl From<Table> for Node {
        fn from(b: Table) -> Node {
            b.0
        }
    }

    impl Table {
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

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// An editable list of strings. `change` carries the items.
    #[derive(Debug, Clone, PartialEq)]
    pub struct StringList(pub Node);

    impl From<StringList> for Node {
        fn from(b: StringList) -> Node {
            b.0
        }
    }

    impl StringList {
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

        /// Listens for `change`.
        pub fn listen_change(self) -> Self {
            Self(self.0.listen("change"))
        }
    }

    /// The root of a `popout` surface, beside one of the plugin's slot items.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Popout(pub Node);

    impl From<Popout> for Node {
        fn from(b: Popout) -> Node {
            b.0
        }
    }

    impl Popout {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `dismiss`.
        pub fn listen_dismiss(self) -> Self {
            Self(self.0.listen("dismiss"))
        }
    }

    /// The root of a `modal` surface. A plugin has one modal open at a time.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Modal(pub Node);

    impl From<Modal> for Node {
        fn from(b: Modal) -> Node {
            b.0
        }
    }

    impl Modal {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `dismiss`.
        pub fn listen_dismiss(self) -> Self {
            Self(self.0.listen("dismiss"))
        }
    }

    /// The root of a `page` surface: the plugin's page beside its generated settings.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Page(pub Node);

    impl From<Page> for Node {
        fn from(b: Page) -> Node {
            b.0
        }
    }

    impl Page {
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
        pub fn child(self, child: impl Into<Node>) -> Self {
            Self(self.0.child(child))
        }

        /// Adds children.
        pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node>>) -> Self {
            for c in children {
                self = self.child(c);
            }
            self
        }

        /// Listens for `dismiss`.
        pub fn listen_dismiss(self) -> Self {
            Self(self.0.listen("dismiss"))
        }
    }
}
