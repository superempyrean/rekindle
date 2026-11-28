//! The `ui-tree` conformance suite: one set of fixture trees, the events a
//! platform has to send back for them, and the check of a run.
//!
//! [`roots`] holds every component and variant of
//! `plugin-api/components.toml`, a few to a popout and to a modal, and a
//! small tree in each of the other root kinds. [`steps`] says what a driver
//! does to each node that listens and which event, with which value, the
//! plugin receives for it. A plugin that shows the fixtures logs what it
//! receives as [`Line`]s, `conformance {json}` one per log line, and a
//! driver adds lines of its own for what it couldn't do or see. [`check`]
//! compares those lines with the steps, and the components the platform
//! reported with the schema less what `components.toml` lists as missing
//! on that platform.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// The schema the fixtures are made from.
pub const COMPONENTS_TOML: &str = include_str!("../../plugin-api/components.toml");

/// What starts a [`Line`] in a log.
pub const PREFIX: &str = "conformance ";

/// The component of a text node.
pub const TEXT: &str = "#text";

/// The most top-level nodes in one popout or modal of the gallery.
const PART: usize = 8;

/// One component of the schema, as far as the suite needs it.
#[derive(Clone, Debug, Deserialize)]
pub struct Component {
    pub name: String,
    pub variants: Vec<String>,
    pub events: Vec<String>,
    /// What `change` carries.
    #[serde(default)]
    pub change: Option<Shape>,
}

/// What a platform doesn't draw yet.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Platform {
    /// Components, and `component/variant`s.
    #[serde(default)]
    pub missing: Vec<String>,
    /// The root kinds it draws, when it doesn't draw them all.
    #[serde(default)]
    pub roots: Option<Vec<Kind>>,
}

#[derive(Debug, Deserialize)]
struct Schema {
    #[serde(rename = "component")]
    components: Vec<Component>,
    #[serde(default)]
    platforms: BTreeMap<String, Platform>,
}

fn schema() -> &'static Schema {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    SCHEMA.get_or_init(|| toml::from_str(COMPONENTS_TOML).expect("components.toml parses"))
}

/// The schema's components, in its order.
pub fn components() -> &'static [Component] {
    &schema().components
}

fn component(name: &str) -> Option<&'static Component> {
    components().iter().find(|c| c.name == name)
}

/// The platforms `components.toml` describes.
pub fn platforms() -> Vec<&'static str> {
    schema().platforms.keys().map(String::as_str).collect()
}

fn platform(name: &str) -> Option<&'static Platform> {
    schema().platforms.get(name)
}

/// The components and variants `platform` should report in
/// `ui-tree.components`: the schema's, less what it lists as missing.
pub fn expected_components(name: &str) -> Option<Vec<(String, Vec<String>)>> {
    let p = platform(name)?;
    let missing = |s: &str| p.missing.iter().any(|m| m == s);
    Some(
        components()
            .iter()
            .filter(|c| !missing(&c.name))
            .map(|c| {
                let variants = c
                    .variants
                    .iter()
                    .filter(|v| !missing(&format!("{}/{v}", c.name)))
                    .cloned()
                    .collect();
                (c.name.clone(), variants)
            })
            .collect(),
    )
}

/// How `reported`, what `platform` says it draws, differs from
/// [`expected_components`]. Empty when they agree.
pub fn component_problems(platform: &str, reported: &[(String, Vec<String>)]) -> Vec<String> {
    let Some(expected) = expected_components(platform) else {
        return vec![format!(
            "components.toml has no platform `{platform}`; it has {}",
            platforms().join(", ")
        )];
    };
    let mut out = Vec::new();
    for (name, variants) in &expected {
        let Some((_, got)) = reported.iter().find(|(n, _)| n == name) else {
            out.push(format!(
                "`{name}` isn't reported; components.toml doesn't list it as missing on {platform}"
            ));
            continue;
        };
        for v in variants {
            if !got.contains(v) {
                out.push(format!(
                    "`{name}/{v}` isn't reported; components.toml doesn't list it as missing on {platform}"
                ));
            }
        }
        for v in got {
            if !variants.contains(v) {
                let why = if component(name).is_some_and(|c| c.variants.contains(v)) {
                    "components.toml lists it as missing"
                } else {
                    "the schema has no such variant"
                };
                out.push(format!("`{name}/{v}` is reported, but {why}"));
            }
        }
    }
    for (name, _) in reported {
        if !expected.iter().any(|(n, _)| n == name) {
            let why = if component(name).is_some() {
                "components.toml lists it as missing"
            } else {
                "the schema has no such component"
            };
            out.push(format!("`{name}` is reported, but {why}"));
        }
    }
    out
}

/// Where a root is drawn, by the contract's `root-kind` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Popout,
    Modal,
    Page,
    PickerTab,
    SettingsExtra,
    /// In the generated settings page, in the place of the `custom` setting
    /// [`SETTING`].
    SettingsField,
    Accessory,
    ProfileSection,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Popout,
        Kind::Modal,
        Kind::Page,
        Kind::PickerTab,
        Kind::SettingsExtra,
        Kind::SettingsField,
        Kind::Accessory,
        Kind::ProfileSection,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Popout => "popout",
            Kind::Modal => "modal",
            Kind::Page => "page",
            Kind::PickerTab => "picker-tab",
            Kind::SettingsExtra => "settings-extra",
            Kind::SettingsField => "settings-field",
            Kind::Accessory => "accessory",
            Kind::ProfileSection => "profile-section",
        }
    }

    /// The component of a root of this kind.
    pub fn root_component(self) -> &'static str {
        match self {
            Kind::Popout => "popout",
            Kind::Modal => "modal",
            Kind::Page => "page",
            _ => "column",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The root kinds `platform` draws.
pub fn root_kinds(name: &str) -> Vec<Kind> {
    platform(name)
        .and_then(|p| p.roots.clone())
        .unwrap_or_else(|| Kind::ALL.to_vec())
}

/// A colour, as `r, g, b, a`.
pub type Rgba = [u8; 4];

/// A prop's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum Prop {
    Flag(bool),
    Number(f64),
    Text(String),
    Color(Rgba),
    Texts(Vec<String>),
}

/// A fixture node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub component: String,
    /// The node's `id` prop, unique in its root. Empty for a text node.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Its props besides `id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<(String, Prop)>,
    /// The content of a text node.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listens: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

impl Node {
    fn new(component: &str, id: &str) -> Node {
        Node {
            component: component.into(),
            id: id.into(),
            props: Vec::new(),
            text: String::new(),
            listens: Vec::new(),
            children: Vec::new(),
        }
    }

    fn text_node(text: &str) -> Node {
        Node {
            text: text.into(),
            ..Node::new(TEXT, "")
        }
    }

    fn set(mut self, name: &str, value: Prop) -> Node {
        self.props.push((name.into(), value));
        self
    }

    fn text(self, name: &str, value: &str) -> Node {
        self.set(name, Prop::Text(value.into()))
    }

    fn number(self, name: &str, value: f64) -> Node {
        self.set(name, Prop::Number(value))
    }

    fn texts(self, name: &str, value: &[&str]) -> Node {
        self.set(
            name,
            Prop::Texts(value.iter().map(|s| (*s).to_string()).collect()),
        )
    }

    fn child(mut self, child: Node) -> Node {
        self.children.push(child);
        self
    }

    /// Listens for every event the schema gives its component.
    fn listening(mut self) -> Node {
        if let Some(c) = component(&self.component) {
            self.listens.clone_from(&c.events);
        }
        self
    }

    pub fn prop(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// The node and every node under it, parents first, in the order a
    /// plugin creates them.
    pub fn preorder(&self) -> Vec<&Node> {
        let mut out = vec![self];
        for c in &self.children {
            out.extend(c.preorder());
        }
        out
    }

    /// The node with `id` in this subtree.
    pub fn find(&self, id: &str) -> Option<&Node> {
        self.preorder().into_iter().find(|n| n.id == id)
    }
}

/// A fixture root.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Root {
    /// Unique among the roots: `popout-1`, `modal-3`, `page`.
    pub name: String,
    pub kind: Kind,
    pub tree: Node,
}

impl Root {
    /// The node id of each node with an id, when the plugin created the
    /// root's nodes in [`Node::preorder`] order from `first`, as the Rust
    /// SDK's first `show` of a root does.
    pub fn node_ids(&self, first: u32) -> BTreeMap<String, u32> {
        self.tree
            .preorder()
            .into_iter()
            .zip(first..)
            .filter(|(n, _)| !n.id.is_empty())
            .map(|(n, id)| (n.id.clone(), id))
            .collect()
    }
}

/// A node of `component` with `variant` and the props it needs to show
/// something, listening for every event it sends.
fn sample(component: &str, variant: Option<&str>, id: &str) -> Node {
    let mut n = Node::new(component, id);
    if let Some(v) = variant {
        n = n.text("variant", v);
    }
    let label = variant.unwrap_or(component);
    let n = match component {
        "text" => {
            let n = n.child(Node::text_node(&format!("Text, {label}. ")));
            if variant == Some("body") {
                n.child(
                    Node::new("span", &format!("{id}:span"))
                        .set("bold", Prop::Flag(true))
                        .child(Node::text_node("A span"))
                        .listening(),
                )
            } else {
                n
            }
        }
        "button" if variant == Some("icon") => n.text("icon", "star").text("label", label),
        "button" => n.text("label", label),
        "input" => n.text("label", label).text("placeholder", "Type here"),
        "switch" => n.text("label", "A switch").set("on", Prop::Flag(false)),
        "select" => n
            .text("label", "A select")
            .texts("options", &["First", "Second", "Third"])
            .number("selected", 0.0),
        "slider" => n
            .text("label", "A slider")
            .number("min", 0.0)
            .number("max", 10.0)
            .number("step", 1.0)
            .number("value", 4.0),
        "color-picker" => n
            .text("label", "A colour")
            .set("value", Prop::Color([0x58, 0x65, 0xf2, 0xff])),
        "tabs" => ["a", "b", "c"]
            .into_iter()
            .fold(n.text("value", "a"), |n, t| {
                n.child(
                    Node::new("tab", &format!("{id}:{t}"))
                        .text("value", t)
                        .child(Node::text_node(&format!("Tab {t}"))),
                )
            }),
        "row" | "column" => n.text("gap", "sm").child(
            Node::new("text", "").child(Node::text_node(&format!("A {component}, {label}"))),
        ),
        "scroll" => (1..=4).fold(
            n.number("max-height", 80.0).number("columns", 2.0),
            |n, i| n.child(Node::new("text", "").child(Node::text_node(&format!("Scrolled {i}")))),
        ),
        "avatar" => n.text("user", "0"),
        "icon" => n.text("name", "star").number("size", 20.0),
        "image" => n
            .text("asset", IMAGE)
            .number("width", 32.0)
            .number("height", 32.0),
        "badge" => n.child(Node::text_node("3")),
        "field" => n.text("label", "Created").text("value", "3 years ago"),
        "table" => n
            .text("label", "A table")
            .texts("columns", &["From", "To"])
            .texts("rows", &["teh", "the"]),
        "string-list" => n
            .text("label", "A list")
            .texts("items", &["one"])
            .text("placeholder", "Add one"),
        _ => n,
    };
    n.listening()
}

/// The image a fixture's `image` node shows. The plugin registers a PNG
/// under this id.
pub const IMAGE: &str = "conformance";

/// The key of the `custom` setting the `settings-field` root is drawn in.
/// The plugin declares it in its manifest.
pub const SETTING: &str = "conformance-field";

/// Components only another component holds, and root components.
fn in_gallery(c: &Component) -> bool {
    !matches!(
        c.name.as_str(),
        "span" | "tab" | "popout" | "modal" | "page"
    )
}

/// Every component and variant the schema has, outside the roots: one
/// node each, with ids `<component>` or `<component>.<variant>`.
pub fn gallery() -> Vec<Node> {
    let mut out = Vec::new();
    for c in components().iter().filter(|c| in_gallery(c)) {
        if c.variants.is_empty() {
            out.push(sample(&c.name, None, &c.name));
        }
        for v in &c.variants {
            out.push(sample(&c.name, Some(v), &format!("{}.{v}", c.name)));
        }
    }
    out
}

/// The root of a part of the gallery or of a small root.
fn root(kind: Kind, name: &str, children: Vec<Node>) -> Root {
    let mut tree = Node::new(kind.root_component(), name);
    if matches!(kind, Kind::Popout | Kind::Modal | Kind::Page) {
        tree = tree.text("title", &format!("Conformance {name}"));
    }
    if matches!(kind, Kind::Popout | Kind::Modal) {
        tree.listens = vec!["dismiss".into()];
    }
    tree.children = children;
    Root {
        name: name.into(),
        kind,
        tree,
    }
}

/// What every root that isn't a popout or a modal holds: a text, a button
/// and a switch, with ids under the root's name.
fn small(kind: Kind) -> Root {
    let name = kind.name();
    root(
        kind,
        name,
        vec![
            Node::new("text", "").child(Node::text_node(&format!("Conformance, {name}"))),
            sample("button", Some("primary"), &format!("{name}:button")),
            sample("switch", None, &format!("{name}:switch")),
        ],
    )
}

/// Every fixture root: the gallery split over `popout-N` and `modal-N`,
/// then one small root of each other kind.
pub fn roots() -> Vec<Root> {
    static ROOTS: OnceLock<Vec<Root>> = OnceLock::new();
    ROOTS
        .get_or_init(|| {
            let parts: Vec<Vec<Node>> = gallery().chunks(PART).map(<[Node]>::to_vec).collect();
            let mut out = Vec::new();
            for kind in [Kind::Popout, Kind::Modal] {
                for (i, part) in parts.iter().enumerate() {
                    out.push(root(
                        kind,
                        &format!("{}-{}", kind.name(), i + 1),
                        part.clone(),
                    ));
                }
            }
            for kind in Kind::ALL {
                if !matches!(kind, Kind::Popout | Kind::Modal) {
                    out.push(small(kind));
                }
            }
            out
        })
        .clone()
}

/// The root named `name`.
pub fn root_named(name: &str) -> Option<Root> {
    roots().into_iter().find(|r| r.name == name)
}

/// The roots `platform` draws.
pub fn platform_roots(platform: &str) -> Vec<Root> {
    let kinds = root_kinds(platform);
    roots()
        .into_iter()
        .filter(|r| kinds.contains(&r.kind))
        .collect()
}

/// The value an event carries, as the contract's `tree-value`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum Value {
    None,
    Flag(bool),
    Number(f64),
    Index(u32),
    Text(String),
    Color(Rgba),
    Texts(Vec<String>),
}

impl Value {
    pub fn shape(&self) -> Shape {
        match self {
            Value::None => Shape::None,
            Value::Flag(_) => Shape::Flag,
            Value::Number(_) => Shape::Number,
            Value::Index(_) => Shape::Index,
            Value::Text(_) => Shape::Text,
            Value::Color(_) => Shape::Color,
            Value::Texts(_) => Shape::Texts,
        }
    }
}

/// The type of an event's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    None,
    Flag,
    Number,
    Index,
    Text,
    Color,
    Texts,
}

/// What a driver does to a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "kebab-case")]
pub enum Act {
    /// Click or tap it.
    Press,
    /// Type `text` into the empty field.
    Type { text: String },
    /// Enter in the field, or its return key.
    Submit,
    /// Flip the switch.
    Toggle,
    /// Pick the option, tab or swatch at `index`.
    Pick { index: u32 },
    /// Move the slider to `value`.
    Slide { value: f64 },
    /// Type `text` at the end of cell `cell`, counted row after row.
    EditCell { cell: u32, text: String },
    /// Type `text` into the list's field and submit it.
    Add { text: String },
    /// Dismiss the root: Escape, a click outside, a drag down.
    Dismiss,
}

/// The event a step makes the plugin receive. A `value` of `None` checks
/// the shape alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expect {
    /// `press`, `input`, `submit`, `change`, or `closed` for the root's
    /// dismissal.
    pub event: String,
    pub shape: Shape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// One thing a driver does, and what comes back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub root: String,
    /// The node's id, or the root's name for `dismiss`.
    pub id: String,
    pub component: String,
    #[serde(flatten)]
    pub act: Act,
    pub expect: Expect,
}

fn expect(event: &str, value: Value) -> Expect {
    Expect {
        event: event.into(),
        shape: value.shape(),
        value: Some(value),
    }
}

fn expect_shape(event: &str, shape: Shape) -> Expect {
    Expect {
        event: event.into(),
        shape,
        value: None,
    }
}

fn texts(of: &[&str]) -> Value {
    Value::Texts(of.iter().map(|s| (*s).to_string()).collect())
}

/// What a driver does to `n` and what comes back, for each event `n`
/// listens for.
fn node_steps(n: &Node) -> Vec<(Act, Expect)> {
    let listens = |e: &str| n.listens.iter().any(|l| l == e);
    let mut out = Vec::new();
    match n.component.as_str() {
        _ if listens("press") => out.push((Act::Press, expect("press", Value::None))),
        "input" => {
            let text = "abc".to_string();
            out.push((
                Act::Type { text: text.clone() },
                expect("input", Value::Text(text.clone())),
            ));
            out.push((Act::Submit, expect("submit", Value::Text(text))));
        }
        "switch" => out.push((Act::Toggle, expect("change", Value::Flag(true)))),
        "select" => out.push((Act::Pick { index: 1 }, expect("change", Value::Index(1)))),
        "slider" => out.push((
            Act::Slide { value: 7.0 },
            expect("change", Value::Number(7.0)),
        )),
        "color-picker" => out.push((Act::Pick { index: 1 }, expect_shape("change", Shape::Color))),
        "tabs" => {
            let value = n.children.get(1).and_then(|t| match t.prop("value") {
                Some(Prop::Text(v)) => Some(v.clone()),
                _ => None,
            });
            out.push((
                Act::Pick { index: 1 },
                expect("change", Value::Text(value.unwrap_or_default())),
            ));
        }
        "table" => out.push((
            Act::EditCell {
                cell: 1,
                text: "x".into(),
            },
            expect("change", texts(&["teh", "thex"])),
        )),
        "string-list" => out.push((
            Act::Add { text: "two".into() },
            expect("change", texts(&["one", "two"])),
        )),
        _ => {}
    }
    out
}

/// The steps of one root, in the order a driver takes them: each node that
/// listens, parents first, then the root's dismissal.
pub fn root_steps(r: &Root) -> Vec<Step> {
    let mut out = Vec::new();
    for n in r.tree.preorder().into_iter().skip(1) {
        for (act, expect) in node_steps(n) {
            out.push(Step {
                root: r.name.clone(),
                id: n.id.clone(),
                component: n.component.clone(),
                act,
                expect,
            });
        }
    }
    if r.tree.listens.iter().any(|l| l == "dismiss") {
        out.push(Step {
            root: r.name.clone(),
            id: r.name.clone(),
            component: r.tree.component.clone(),
            act: Act::Dismiss,
            expect: expect_shape("closed", Shape::None),
        });
    }
    out
}

/// The steps of every root `platform` draws.
pub fn steps(platform: &str) -> Vec<Step> {
    platform_roots(platform)
        .iter()
        .flat_map(root_steps)
        .collect()
}

/// One line of a run's record: what the plugin logged, or what the driver
/// adds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "kebab-case")]
pub enum Line {
    /// The plugin's `ui-tree.components`.
    Components {
        components: Vec<(String, Vec<String>)>,
    },
    /// The plugin showed a root, with the node id of each node with an id.
    Opened {
        root: String,
        nodes: BTreeMap<String, u32>,
    },
    /// The host refused to show a root.
    Refused { root: String, error: String },
    /// The plugin received an event on a node.
    Event {
        root: String,
        id: String,
        event: String,
        value: Value,
    },
    /// The user dismissed a root.
    Closed { root: String },
    /// A driver didn't take a step, and why.
    Skipped {
        root: String,
        id: String,
        event: String,
        why: String,
    },
    /// A driver found no element of the platform's for a node it drew.
    Undrawn { root: String, id: String },
    /// A driver's reading of the order the root's children are drawn in.
    Order { root: String, ids: Vec<String> },
}

impl Line {
    /// The line as a plugin logs it.
    pub fn to_log(&self) -> String {
        format!(
            "{PREFIX}{}",
            serde_json::to_string(self).expect("a line serializes")
        )
    }

    /// The line in a log line, wherever in it the plugin's message starts.
    pub fn parse(log: &str) -> Option<Line> {
        // The message, not a name that ends in the prefix's word.
        let at = log.find(&format!("{PREFIX}{{"))? + PREFIX.len();
        let json = log[at..].trim();
        if !json.starts_with('{') {
            return None;
        }
        // A log that quotes the message escapes its quotes.
        serde_json::from_str(json).ok().or_else(|| {
            let unquoted = json.trim_end_matches('"').replace("\\\"", "\"");
            serde_json::from_str(&unquoted).ok()
        })
    }
}

/// Every [`Line`] in a log.
pub fn parse_log(log: &str) -> Vec<Line> {
    log.lines().filter_map(Line::parse).collect()
}

/// What [`check`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub platform: String,
    pub passed: Vec<String>,
    pub failed: Vec<String>,
    /// Roots and steps the run didn't get to, each with why.
    pub not_run: Vec<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "conformance on {}: {} passed, {} failed, {} not run",
            self.platform,
            self.passed.len(),
            self.failed.len(),
            self.not_run.len()
        )?;
        for p in &self.passed {
            writeln!(f, "  ok    {p}")?;
        }
        for p in &self.failed {
            writeln!(f, "  FAIL  {p}")?;
        }
        for p in &self.not_run {
            writeln!(f, "  skip  {p}")?;
        }
        Ok(())
    }
}

/// What a root received, in order: `(id, event, value)`, with each run of
/// one field's `input`s as the last of them.
fn received(lines: &[Line], root: &str) -> Vec<(String, String, Value)> {
    let mut out: Vec<(String, String, Value)> = Vec::new();
    for l in lines {
        let got = match l {
            Line::Event {
                root: r,
                id,
                event,
                value,
            } if r == root => (id.clone(), event.clone(), value.clone()),
            Line::Closed { root: r } if r == root => (r.clone(), "closed".into(), Value::None),
            _ => continue,
        };
        if got.1 == "input"
            && let Some(last) = out.last_mut()
            && last.0 == got.0
            && last.1 == "input"
        {
            *last = got;
            continue;
        }
        out.push(got);
    }
    out
}

fn check_root(r: &Root, lines: &[Line], report: &mut Report) {
    // A run may open a root more than once, such as a popout it passes on
    // the way to another: what counts is from its last opening on.
    let Some(from) = lines
        .iter()
        .rposition(|l| matches!(l, Line::Opened { root, .. } if *root == r.name))
    else {
        match lines.iter().find_map(|l| match l {
            Line::Refused { root, error } if *root == r.name => Some(error),
            _ => None,
        }) {
            Some(e) => report
                .failed
                .push(format!("{}: the host refused it: {e}", r.name)),
            None => report.not_run.push(format!("{}: never opened", r.name)),
        }
        return;
    };
    let lines = &lines[from..];
    let skipped = |s: &Step| {
        lines.iter().find_map(|l| match l {
            Line::Skipped {
                root,
                id,
                event,
                why,
            } if *root == s.root && *id == s.id && *event == s.expect.event => Some(why.clone()),
            _ => None,
        })
    };
    let got = received(lines, &r.name);
    let mut used = vec![false; got.len()];
    let mut cursor = 0;
    let mut ok = 0;
    for s in root_steps(r) {
        let name = format!("{} {} {}", r.name, s.id, s.expect.event);
        let same = |g: &(String, String, Value)| g.0 == s.id && g.1 == s.expect.event;
        if let Some(why) = skipped(&s) {
            report.not_run.push(format!("{name}: {why}"));
            if let Some(j) = (0..got.len()).find(|&j| !used[j] && same(&got[j])) {
                used[j] = true;
            }
            continue;
        }
        let found = (cursor..got.len()).find(|&j| !used[j] && same(&got[j]));
        let Some(j) = found else {
            if (0..cursor).any(|j| !used[j] && same(&got[j])) {
                report.failed.push(format!("{name}: arrived out of order"));
            } else {
                report.failed.push(format!("{name}: never arrived"));
            }
            continue;
        };
        used[j] = true;
        cursor = j + 1;
        let value = &got[j].2;
        if value.shape() != s.expect.shape {
            report.failed.push(format!(
                "{name}: carried {value:?}, want a {:?}",
                s.expect.shape
            ));
        } else if let Some(want) = &s.expect.value
            && want != value
        {
            report
                .failed
                .push(format!("{name}: carried {value:?}, want {want:?}"));
        } else {
            ok += 1;
        }
    }
    for (j, g) in got.iter().enumerate() {
        if !used[j] {
            report.failed.push(format!(
                "{} {} {}: not asked for ({:?})",
                r.name, g.0, g.1, g.2
            ));
        }
    }
    report.passed.push(format!("{}: {ok} events", r.name));
    check_drawing(r, lines, report);
}

/// What a driver saw of how the platform drew `r`.
fn check_drawing(r: &Root, lines: &[Line], report: &mut Report) {
    for l in lines {
        match l {
            Line::Undrawn { root, id } if *root == r.name => {
                let component = r.tree.find(id).map_or("?", |n| n.component.as_str());
                report.failed.push(format!(
                    "{} {id}: the {component} has no element of its own",
                    r.name
                ));
            }
            Line::Order { root, ids } if *root == r.name => {
                let want: Vec<&str> = r
                    .tree
                    .children
                    .iter()
                    .filter(|c| ids.contains(&c.id))
                    .map(|c| c.id.as_str())
                    .collect();
                if want == ids.iter().map(String::as_str).collect::<Vec<_>>() {
                    report
                        .passed
                        .push(format!("{}: {} children in order", r.name, ids.len()));
                } else {
                    report.failed.push(format!(
                        "{}: drawn in the order {ids:?}, want {want:?}",
                        r.name
                    ));
                }
            }
            _ => {}
        }
    }
}

/// Check a run on `platform` from its record.
pub fn check(platform: &str, lines: &[Line]) -> Report {
    let mut report = Report {
        platform: platform.into(),
        ..Report::default()
    };
    match lines.iter().rev().find_map(|l| match l {
        Line::Components { components } => Some(components),
        _ => None,
    }) {
        None => report
            .failed
            .push("components: the plugin logged none".into()),
        Some(c) => {
            let problems = component_problems(platform, c);
            if problems.is_empty() {
                report
                    .passed
                    .push("components: as components.toml says".into());
            }
            report
                .failed
                .extend(problems.into_iter().map(|p| format!("components: {p}")));
        }
    }
    for r in platform_roots(platform) {
        check_root(&r, lines, &mut report);
    }
    report
}

#[cfg(test)]
mod tests;
