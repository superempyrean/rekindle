//! Presence dots on a client's wire, in the colours of the plugins' theme.
//!
//! The wire map's `status_dots` says, by status (`online`, `idle`, `dnd`,
//! `offline`, `streaming`), which of the guest's nodes are that status's
//! dots and which colour cell draws them: `tint` for an image, `background`
//! for a view. A theme that sets one of the status's tokens
//! (`rekindle_ui_hook::presence::STATUS_DOTS`) gets a row rule that writes
//! its colour there. Nothing here names the client.

use std::collections::BTreeMap;

use rekindle_wire::PropId;
use rekindle_wire_inject::{Cell, RowAction, RowRule, Selector};
use serde::Deserialize;

/// A status's dots, in the wire map's `status_dots`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dot {
    pub(crate) select: Selector,
    /// The colour cell's name (`tint`).
    pub(crate) prop: String,
}

/// By status.
pub(crate) type DotMap = BTreeMap<String, Vec<Dot>>;

/// The rules that colour each status's dots, given the theme's colour for
/// each token it sets (`0xRRGGBBAA`).
pub(crate) fn rules(map: &DotMap, set: impl Fn(&str) -> Option<u32>) -> Vec<RowRule> {
    let mut out = Vec::new();
    for (status, dots) in map {
        let Some(colour) = rekindle_ui_hook::presence::dot_colour(status, &set) else {
            continue;
        };
        for dot in dots {
            let Some(prop) = PropId::from_name(&dot.prop) else {
                continue;
            };
            out.push(RowRule {
                select: dot.select.clone(),
                action: RowAction::Cells(vec![Cell::new(
                    prop,
                    rekindle_wire_inject::rgba(colour | 0xff),
                )]),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_token_colours_its_statuses_dots() {
        let map: DotMap = serde_json::from_str(
            r#"{"online": [{"select": {"cell": {"prop": "uri", "value": {"str": "res://dot_online"}}}, "prop": "tint"}],
                "dnd": [{"select": {"cell": {"prop": "uri", "value": {"str": "res://dot_dnd"}}}, "prop": "tint"}]}"#,
        )
        .unwrap();
        let set = |t: &str| (t == "text-status-dnd").then_some(0xf0b2_3200);
        let r = rules(&map, set);
        let [rule] = &r[..] else { panic!("{r:?}") };
        assert_eq!(
            rule.select,
            Selector::Cell {
                prop: PropId::from_name("uri").unwrap(),
                value: rekindle_wire::Value::Str("res://dot_dnd".into()),
            }
        );
        assert_eq!(
            rule.action,
            RowAction::Cells(vec![Cell::new(
                PropId::from_name("tint").unwrap(),
                rekindle_wire_inject::rgba(0xf0b2_32ff)
            )])
        );
        assert!(rules(&map, |_| None).is_empty());
    }
}
