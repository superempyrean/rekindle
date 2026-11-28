//! The components of `ui-tree`, from `plugin-api/components.toml`: what a
//! node may be, which props and variants it takes and which events it
//! sends.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// The schema's source.
pub const COMPONENTS_TOML: &str = include_str!("../../../plugin-api/components.toml");

/// The component of a text node.
pub const TEXT_NODE: &str = "#text";

/// Props every component takes besides its own.
pub const COMMON_PROPS: [&str; 2] = ["id", "variant"];

#[derive(Debug, Clone, Deserialize)]
pub struct Schema {
    pub version: u32,
    pub icons: Vec<String>,
    #[serde(rename = "component")]
    pub components: Vec<Component>,
    /// What each platform doesn't draw yet, by platform.
    #[serde(default)]
    pub platforms: BTreeMap<String, Platform>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Component {
    pub name: String,
    pub doc: String,
    pub variants: Vec<String>,
    pub children: Children,
    pub events: Vec<String>,
    /// The value type a `change` event carries.
    #[serde(default)]
    pub change: Option<ValueType>,
    pub desktop: String,
    pub phones: String,
    #[serde(default)]
    pub props: BTreeMap<String, Prop>,
}

/// What a platform doesn't draw yet.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Platform {
    /// Components, and `component/variant`s.
    #[serde(default)]
    pub missing: Vec<String>,
    /// The root kinds it draws, when it doesn't draw them all.
    #[serde(default)]
    pub roots: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Children {
    None,
    /// `#text` nodes.
    Text,
    /// `#text` and `span` nodes.
    Inline,
    Nodes,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Prop {
    #[serde(rename = "type")]
    pub ty: PropType,
    pub doc: String,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropType {
    Flag,
    Number,
    Text,
    Color,
    Texts,
    Icon,
    Choice,
}

/// The value of an event (`ui-tree-handler.tree-value`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValueType {
    Flag,
    Number,
    Index,
    Text,
    Color,
    Texts,
}

impl Schema {
    pub fn component(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.name == name)
    }
}

/// The schema, parsed once.
pub fn schema() -> &'static Schema {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    SCHEMA.get_or_init(|| toml::from_str(COMPONENTS_TOML).expect("components.toml parses"))
}

/// The variant a variant falls back to on a host that doesn't draw it,
/// before the component's default.
const FALLBACK: &[(&str, &str, &str)] = &[
    ("button", "pill", "secondary"),
    ("button", "ghost", "secondary"),
    ("button", "icon", "ghost"),
    ("text", "subheading", "heading"),
    ("text", "code", "body"),
    ("row", "card", "tile"),
    ("row", "tile", "plain"),
    ("column", "card", "tile"),
    ("column", "tile", "plain"),
    ("tabs", "pill", "underline"),
    ("avatar", "sm", "md"),
    ("avatar", "lg", "md"),
];

/// The variant a host that draws `drawn` (`ui-tree.components`) draws for
/// a node of `component` with `variant`: the variant if it is drawn, else
/// the nearest that is, else the component's default. `None` for a
/// component with no variants, or one the host doesn't draw.
pub fn drawn_variant<'a>(
    drawn: &'a [(String, Vec<String>)],
    component: &str,
    variant: Option<&str>,
) -> Option<&'a str> {
    let (_, variants) = drawn.iter().find(|(c, _)| c == component)?;
    let has = |v: &str| variants.iter().find(|x| *x == v).map(String::as_str);
    let mut at = variant;
    while let Some(v) = at {
        if let Some(found) = has(v) {
            return Some(found);
        }
        at = FALLBACK
            .iter()
            .find(|(c, from, _)| *c == component && *from == v)
            .map(|(_, _, to)| *to);
    }
    let default = schema().component(component)?.variants.first()?;
    has(default).or_else(|| variants.first().map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_a_host_lacks_falls_back_to_the_nearest() {
        let drawn = vec![
            (
                "button".to_string(),
                vec!["secondary".into(), "ghost".into()],
            ),
            ("row".to_string(), vec!["plain".into()]),
            ("separator".to_string(), vec![]),
        ];
        assert_eq!(drawn_variant(&drawn, "button", Some("icon")), Some("ghost"));
        assert_eq!(
            drawn_variant(&drawn, "button", Some("pill")),
            Some("secondary")
        );
        assert_eq!(
            drawn_variant(&drawn, "button", Some("primary")),
            Some("secondary")
        );
        assert_eq!(drawn_variant(&drawn, "button", None), Some("secondary"));
        assert_eq!(drawn_variant(&drawn, "row", Some("card")), Some("plain"));
        assert_eq!(drawn_variant(&drawn, "separator", None), None);
        assert_eq!(drawn_variant(&drawn, "slider", None), None);
    }

    #[test]
    fn the_schema_parses_and_is_consistent() {
        let s = schema();
        assert_eq!(s.version, 1);
        let mut names: Vec<&str> = s.components.iter().map(|c| c.name.as_str()).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "component names repeat");
        for c in &s.components {
            for p in COMMON_PROPS {
                assert!(!c.props.contains_key(p), "{} redefines `{p}`", c.name);
            }
            for (name, p) in &c.props {
                assert_eq!(
                    p.ty == PropType::Choice,
                    !p.values.is_empty(),
                    "{}.{name}: a choice and only a choice has values",
                    c.name
                );
            }
            assert_eq!(
                c.change.is_some(),
                c.events.iter().any(|e| e == "change"),
                "{}: a component with `change` says what it carries",
                c.name
            );
            for e in &c.events {
                assert!(
                    ["press", "input", "submit", "change", "dismiss"].contains(&e.as_str()),
                    "{}: unknown event {e}",
                    c.name
                );
            }
        }
        // The icon names are the contract's `icon` enum's.
        let icon: super::super::Icon =
            serde_json::from_value(serde_json::json!("eye-off")).unwrap();
        assert_eq!(icon, super::super::Icon::EyeOff);
        for i in &s.icons {
            serde_json::from_value::<super::super::Icon>(serde_json::json!(i)).unwrap();
        }
    }
}
