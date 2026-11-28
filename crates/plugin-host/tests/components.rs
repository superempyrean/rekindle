//! Everything generated from `plugin-api/components.toml`: the Rust SDK's
//! builders, the TypeScript SDK's JSX types and the reference page. The
//! test fails when a generated file is out of date. To regenerate them:
//! `REKINDLE_BLESS=1 cargo test -p rekindle-plugin-host --test components`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use rekindle_plugin_host::model::components::{
    Children, Component, PropType, Schema, ValueType, schema,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
const HEADER: &str = "Generated from crates/plugin-api/components.toml by the plugin host's \
                      `components` test. Do not edit.";

fn snake(s: &str) -> String {
    s.replace('-', "_")
}

/// A prop's name in JSX: `max-height` is `maxHeight`.
fn camel(s: &str) -> String {
    let p = pascal(s);
    let mut c = p.chars();
    c.next()
        .map(|f| f.to_ascii_lowercase().to_string() + c.as_str())
        .unwrap_or_default()
}

fn pascal(s: &str) -> String {
    s.split('-')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// The method a variant gets: its name, or `<name>_only` where a prop has
/// that name (`button`'s `icon`).
fn variant_method(c: &Component, v: &str) -> String {
    if c.props.contains_key(v) {
        format!("{}_only", snake(v))
    } else {
        snake(v)
    }
}

/// The values of each `choice` prop, by prop name. A name means the same
/// choice wherever it appears.
fn choices(s: &Schema) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in &s.components {
        for (name, p) in &c.props {
            if p.ty == PropType::Choice {
                let prev = out.insert(name.clone(), p.values.clone());
                assert!(
                    prev.is_none_or(|v| v == p.values),
                    "`{name}` has different values on different components"
                );
            }
        }
    }
    out
}

/// For the `on_<event>` method of a component: what the closure receives,
/// its type, and the closure `Node::on` gets.
fn rust_event(c: &Component, e: &str) -> (String, String, String) {
    let (doc, ty) = match e {
        "press" => ("with the modifier keys held", "Press"),
        "input" | "submit" => ("with the field's text", "String"),
        "change" => match c.change.expect("change type") {
            ValueType::Flag => ("with the new state", "bool"),
            ValueType::Number => ("with the new value", "f64"),
            ValueType::Index => ("with the index picked", "u32"),
            ValueType::Text => ("with the value picked", "String"),
            ValueType::Color => ("with the colour picked", "Color"),
            ValueType::Texts => ("with the new list", "Vec<String>"),
        },
        _ => {
            return (
                String::new(),
                "impl Fn(&mut P) + 'static".into(),
                "move |p, ()| f(p)".into(),
            );
        }
    };
    (
        doc.into(),
        format!("impl Fn(&mut P, {ty}) + 'static"),
        "f".into(),
    )
}

/// The builder type of one component, unindented.
fn rust_builder(c: &Component) -> String {
    let mut b = String::new();
    let ty = pascal(&c.name);
    writeln!(b, "\n/// {}", c.doc).unwrap();
    b.push_str("#[derive(Debug, Clone, PartialEq)]\n");
    writeln!(b, "pub struct {ty}<P = ()>(pub Node<P>);\n").unwrap();
    writeln!(
        b,
        "impl<P> From<{ty}<P>> for Node<P> {{\n    fn from(b: {ty}<P>) -> Node<P> {{\n        b.0\n    }}\n}}\n"
    )
    .unwrap();
    writeln!(b, "impl<P: 'static> {ty}<P> {{").unwrap();
    b.push_str(
        "    /// The node's `id`: a handle for tests and for hosts that draw it as a panel.\n\
         \x20   pub fn id(self, id: &str) -> Self {\n        Self(self.0.id(id))\n    }\n\n\
         \x20   /// Matches the node with the one with the same key shown before.\n\
         \x20   pub fn key(self, key: &str) -> Self {\n        Self(self.0.key(key))\n    }\n",
    );
    for v in &c.variants {
        writeln!(
            b,
            "\n    /// `variant = {v:?}`.\n    pub fn {}(self) -> Self {{\n        Self(self.0.set(\"variant\", PropValue::Text({v:?}.into())))\n    }}",
            variant_method(c, v)
        )
        .unwrap();
    }
    for (name, p) in &c.props {
        let m = snake(name);
        let (arg, val) = match p.ty {
            PropType::Flag => ("v: bool".to_string(), "PropValue::Flag(v)".to_string()),
            PropType::Number => ("v: f64".into(), "PropValue::Number(v)".into()),
            PropType::Text | PropType::Icon => {
                ("v: &str".into(), "PropValue::Text(v.into())".into())
            }
            PropType::Color => ("v: Color".into(), "PropValue::Color(v)".into()),
            PropType::Texts => (
                "v: impl IntoIterator<Item = impl Into<String>>".into(),
                "PropValue::Texts(v.into_iter().map(Into::into).collect())".into(),
            ),
            PropType::Choice => (
                format!("v: {}", pascal(name)),
                "PropValue::Text(v.as_str().into())".into(),
            ),
        };
        writeln!(
            b,
            "\n    /// {}\n    pub fn {m}(self, {arg}) -> Self {{\n        Self(self.0.set({name:?}, {val}))\n    }}",
            p.doc
        )
        .unwrap();
    }
    match c.children {
        Children::None => {}
        Children::Text => b.push_str(
            "\n    /// Adds a `#text` child.\n    pub fn content(self, text: &str) -> Self {\n        Self(self.0.child(Node::text(text)))\n    }\n",
        ),
        Children::Inline => b.push_str(
            "\n    /// Adds a `#text` child.\n    pub fn content(self, text: &str) -> Self {\n        Self(self.0.child(Node::text(text)))\n    }\n\n\
             \x20   /// Adds a `span` child.\n    pub fn span(self, span: Span<P>) -> Self {\n        Self(self.0.child(span))\n    }\n",
        ),
        Children::Nodes => b.push_str(
            "\n    /// Adds a child.\n    pub fn child(self, child: impl Into<Node<P>>) -> Self {\n        Self(self.0.child(child))\n    }\n\n\
             \x20   /// Adds a child if there is one.\n    pub fn child_opt(self, child: Option<impl Into<Node<P>>>) -> Self {\n        match child {\n            Some(c) => self.child(c),\n            None => self,\n        }\n    }\n\n\
             \x20   /// Adds children.\n    pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Node<P>>>) -> Self {\n        for c in children {\n            self = self.child(c);\n        }\n        self\n    }\n",
        ),
    }
    for e in &c.events {
        let (doc, arg, call) = rust_event(c, e);
        let doc = if doc.is_empty() {
            format!("Runs `f` on `{e}`.")
        } else {
            format!("Runs `f` on `{e}`, {doc}.")
        };
        writeln!(
            b,
            "\n    /// Listens for `{e}`, for [`Plugin::on_tree_event`](crate::Plugin::on_tree_event).\n    pub fn listen_{m}(self) -> Self {{\n        Self(self.0.listen({e:?}))\n    }}\n\n\
             \x20   /// {doc}\n    pub fn on_{m}(self, f: {arg}) -> Self {{\n        Self(self.0.on({e:?}, {call}))\n    }}",
            m = snake(e)
        )
        .unwrap();
    }
    b.push_str("}\n");
    b
}

fn rust(s: &Schema) -> String {
    let mut o = String::new();
    writeln!(o, "// {HEADER}").unwrap();
    o.push_str(
        "\n//! Builders for every `ui-tree` component, one function per component\n\
         //! and one method per prop, variant and event. A misspelt variant\n\
         //! doesn't compile. Each builder turns into a [`Node`] for a view\n\
         //! ([`tree::open`](crate::tree::open)) or [`tree::show`](crate::tree::show).\n\
         //! `on_*` methods take a closure on the plugin's state, `P`.\n\n\
         #![allow(\n    clippy::return_self_not_must_use,\n    reason = \"builders are chained into a node, never called for their side effects\"\n)]\n\n\
\
         use crate::tree::PropValue;\n\
         pub use crate::tree::{Node, Press};\n\n",
    );
    o.push_str("/// The icon names in the schema.\npub const ICONS: &[&str] = &[\n");
    for i in &s.icons {
        writeln!(o, "    {i:?},").unwrap();
    }
    o.push_str("];\n");
    for (name, values) in choices(s) {
        let ty = pascal(&name);
        writeln!(o, "\n/// The values of `{name}`.").unwrap();
        o.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
        writeln!(o, "pub enum {ty} {{").unwrap();
        for v in &values {
            writeln!(o, "    /// `{v}`.\n    {},", pascal(v)).unwrap();
        }
        o.push_str("}\n\n");
        writeln!(o, "impl {ty} {{").unwrap();
        o.push_str("    /// The value's name in the schema.\n");
        o.push_str("    pub fn as_str(self) -> &'static str {\n        match self {\n");
        for v in &values {
            writeln!(o, "            {ty}::{} => {v:?},", pascal(v)).unwrap();
        }
        o.push_str("        }\n    }\n}\n");
    }
    for c in &s.components {
        let ty = pascal(&c.name);
        let f = snake(&c.name);
        writeln!(o, "\n/// {}", c.doc).unwrap();
        writeln!(
            o,
            "pub fn {f}<P>() -> builders::{ty}<P> {{\n    builders::{ty}(Node::new({:?}))\n}}",
            c.name
        )
        .unwrap();
    }
    let enums: Vec<String> = choices(s).keys().map(|k| pascal(k)).collect();
    writeln!(
        o,
        "\n/// The builder of each component, one type per component.\npub mod builders {{\n    \
         use super::{{{}, Node, Press, PropValue}};\n    use crate::Color;",
        enums.join(", ")
    )
    .unwrap();
    let mut b = String::new();
    for c in &s.components {
        b.push_str(&rust_builder(c));
    }
    for line in b.lines() {
        if line.is_empty() {
            o.push('\n');
        } else {
            writeln!(o, "    {line}").unwrap();
        }
    }
    o.push_str("}\n");
    o
}

fn ts_value(v: ValueType) -> &'static str {
    match v {
        ValueType::Flag => "boolean",
        ValueType::Number | ValueType::Index => "number",
        ValueType::Text => "string",
        ValueType::Color => "Color",
        ValueType::Texts => "string[]",
    }
}

fn ts(s: &Schema) -> String {
    let mut o = String::new();
    writeln!(o, "// {HEADER}").unwrap();
    o.push_str(
        "//\n// The `ui-tree` components as JSX elements: `<button variant=\"ghost\" onPress={...}>`.\n\
         // A prop with a hyphen in the schema is camelCase here: `max-height` is `maxHeight`.\n\n\
         import type { Color, Modifiers } from 'rekindle:plugin/types@0.14.0';\n\n",
    );
    o.push_str("/** An icon name the schema lists. A host may draw fewer: see `icons()`. */\nexport type IconName =\n");
    for i in &s.icons {
        writeln!(o, "  | '{i}'").unwrap();
    }
    o.push_str(";\n\n");
    o.push_str(
        "/** What every event handler receives besides its value. */\nexport interface TreeEventInfo {\n  node: number;\n  kind: string;\n  modifiers: Modifiers;\n}\n\n",
    );
    o.push_str("/** The props every component takes. */\nexport interface CommonProps {\n  /** A handle for tests and for hosts that draw the tree as a panel. */\n  id?: string;\n  /** Matches the node with the one with the same key shown before. */\n  key?: string | number;\n}\n");
    for c in &s.components {
        writeln!(o, "\n/** {} */", c.doc).unwrap();
        writeln!(
            o,
            "export interface {}Props extends CommonProps {{",
            pascal(&c.name)
        )
        .unwrap();
        if !c.variants.is_empty() {
            let vs: Vec<String> = c.variants.iter().map(|v| format!("'{v}'")).collect();
            writeln!(o, "  variant?: {};", vs.join(" | ")).unwrap();
        }
        for (name, p) in &c.props {
            let ty = match p.ty {
                PropType::Flag => "boolean".to_string(),
                PropType::Number => "number".into(),
                PropType::Text => "string".into(),
                PropType::Icon => "IconName".into(),
                PropType::Color => "Color".into(),
                PropType::Texts => "string[]".into(),
                PropType::Choice => p
                    .values
                    .iter()
                    .map(|v| format!("'{v}'"))
                    .collect::<Vec<_>>()
                    .join(" | "),
            };
            writeln!(o, "  /** {} */\n  {}?: {ty};", p.doc, camel(name)).unwrap();
        }
        match c.children {
            Children::None => {}
            Children::Text => o.push_str("  children?: string | number | (string | number)[];\n"),
            Children::Inline | Children::Nodes => o.push_str("  children?: unknown;\n"),
        }
        for e in &c.events {
            let args = match e.as_str() {
                "input" | "submit" => "value: string, event: TreeEventInfo".to_string(),
                "change" => format!(
                    "value: {}, event: TreeEventInfo",
                    ts_value(c.change.expect("change type"))
                ),
                _ => "event: TreeEventInfo".to_string(),
            };
            writeln!(o, "  on{}?: ({args}) => void;", pascal(e)).unwrap();
        }
        o.push_str("}\n");
    }
    o.push_str("\n/** The intrinsic elements, by component name. */\nexport interface IntrinsicElements {\n");
    for c in &s.components {
        let key = if c.name.contains('-') {
            format!("'{}'", c.name)
        } else {
            c.name.clone()
        };
        writeln!(o, "  {key}: {}Props;", pascal(&c.name)).unwrap();
    }
    o.push_str("}\n");
    o
}

/// `a`, `a and b`, `a, b and c`, each in backticks.
fn listed(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|i| format!("`{i}`")).collect();
    match quoted.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

fn markdown(s: &Schema) -> String {
    let mut o = String::new();
    writeln!(o, "<!-- {HEADER} -->\n").unwrap();
    o.push_str("# Components\n\n");
    o.push_str(
        "The components of `ui-tree`, version 1. Every component also takes `id`. \
         On a `popout`, `modal` or `page` root it names the surface, and opening \
         another root with the same `id` closes the first. On any node it is a \
         handle for tests and for the `rekindle dev` preview.\n\n\
         `ui-tree.components` returns what the host draws. A variant it doesn't \
         draw is drawn as the nearest one it does, such as an `icon` button as \
         `ghost` and then `secondary`, else as the component's first variant.\n\n",
    );
    for (platform, p) in &s.platforms {
        match &p.roots {
            None => writeln!(o, "On {platform}, trees are drawn for roots of every kind.").unwrap(),
            Some(roots) => writeln!(
                o,
                "On {platform}, trees are drawn for {} roots. A root of another kind \
                 is lowered to a list of rows, which is how the `rekindle dev` preview \
                 draws every root.",
                listed(roots)
            )
            .unwrap(),
        }
    }
    for c in &s.components {
        writeln!(o, "\n## `{}`\n\n{}\n", c.name, c.doc).unwrap();
        if !c.variants.is_empty() {
            let vs: Vec<String> = c
                .variants
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    if i == 0 {
                        format!("`{v}` (the default)")
                    } else {
                        format!("`{v}`")
                    }
                })
                .collect();
            writeln!(o, "Variants: {}.", vs.join(", ")).unwrap();
        }
        let children = match c.children {
            Children::None => "none",
            Children::Text => "`#text` only",
            Children::Inline => "`#text` and `span`",
            Children::Nodes => "any",
        };
        writeln!(o, "Children: {children}.").unwrap();
        if !c.events.is_empty() {
            let es: Vec<String> = c.events.iter().map(|e| format!("`{e}`")).collect();
            write!(o, "Events: {}.", es.join(", ")).unwrap();
            if let Some(v) = c.change {
                write!(o, " `change` carries {}.", format!("{v:?}").to_lowercase()).unwrap();
            }
            o.push('\n');
        }
        if !c.props.is_empty() {
            o.push_str("\n| Prop | Type | |\n|---|---|---|\n");
            for (name, p) in &c.props {
                let ty = if p.ty == PropType::Choice {
                    p.values
                        .iter()
                        .map(|v| format!("`{v}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                } else {
                    format!("{:?}", p.ty).to_lowercase()
                };
                writeln!(o, "| `{name}` | {ty} | {} |", p.doc).unwrap();
            }
        }
        writeln!(o, "\nDesktop: {}\n\nPhones: {}", c.desktop, c.phones).unwrap();
        for (platform, p) in &s.platforms {
            if p.missing.contains(&c.name) {
                writeln!(o, "\nNot drawn on {platform} yet.").unwrap();
            }
            let variants: Vec<String> = c
                .variants
                .iter()
                .filter(|v| p.missing.contains(&format!("{}/{v}", c.name)))
                .map(|v| format!("`{v}`"))
                .collect();
            if !variants.is_empty() {
                writeln!(o, "\nNot drawn on {platform} yet: {}.", variants.join(", ")).unwrap();
            }
        }
    }
    o.push_str("\n## Icons\n\n");
    let is: Vec<String> = s.icons.iter().map(|i| format!("`{i}`")).collect();
    writeln!(o, "{}.", is.join(", ")).unwrap();
    o
}

/// `code` as `cargo fmt` leaves it.
fn rustfmt(code: &str) -> String {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .current_dir(format!("{ROOT}/sdk"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("rustfmt runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(code.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "rustfmt failed on the generated builders"
    );
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn check(rel: &str, now: &str) -> Option<String> {
    let path = format!("{ROOT}/{rel}");
    let recorded = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if recorded == now {
        return None;
    }
    if std::env::var_os("REKINDLE_BLESS").is_some() {
        std::fs::write(&path, now).unwrap();
        return None;
    }
    Some(rel.to_string())
}

#[test]
fn generated_files_are_up_to_date() {
    let s = schema();
    let stale: Vec<String> = [
        ("sdk/src/components.rs", rustfmt(&rust(s))),
        ("plugin-host/templates/sdk/js/components.d.ts", ts(s)),
        ("plugin-api/COMPONENTS.md", markdown(s)),
    ]
    .iter()
    .filter_map(|(rel, now)| check(rel, now))
    .collect();
    assert!(
        stale.is_empty(),
        "out of date with components.toml: {}. Regenerate with \
         REKINDLE_BLESS=1 cargo test -p rekindle-plugin-host --test components",
        stale.join(", ")
    );
}
