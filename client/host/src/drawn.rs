//! Contract colour tokens the host draws itself on a client's wire, where
//! the client has no token of its own: the presence dots and the sliders'
//! thumb.
//!
//! The wire map's `status_dots` says, by status (`online`, `idle`, `dnd`,
//! `offline`, `streaming`), which of the guest's nodes are that status's
//! dots and which colour cell draws them: `tint` for an image, `background`
//! for a view. A theme that sets one of the status's tokens
//! (`rekindle_ui_hook::presence::STATUS_DOTS`) gets a row rule that writes
//! its colour there. The map's `token_cells` does the same by token
//! (`slider-thumb-default`). Nothing here names the client.

use std::collections::BTreeMap;

use rekindle_wire::PropId;
use rekindle_wire_inject::{Cell, RowAction, RowRule, Selector};
use serde::Deserialize;

/// Nodes a token colours, in the wire map's `status_dots` and
/// `token_cells`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Drawn {
    pub(crate) select: Selector,
    /// The colour cell's name (`tint`).
    pub(crate) prop: String,
}

/// By status.
pub(crate) type DotMap = BTreeMap<String, Vec<Drawn>>;
/// By token.
pub(crate) type TokenMap = BTreeMap<String, Vec<Drawn>>;

/// The tokens the host draws itself, for
/// `rekindle_ui_hook::set_platform_tokens`: those of the statuses `dots`
/// has dots for, and those `cells` names.
pub(crate) fn tokens(dots: &DotMap, cells: &TokenMap) -> Vec<String> {
    rekindle_ui_hook::presence::STATUS_DOTS
        .iter()
        .filter(|(status, _)| dots.contains_key(*status))
        .flat_map(|(_, tokens)| tokens.iter().map(|t| (*t).to_string()))
        .chain(cells.keys().cloned())
        .collect()
}

/// The rules that colour each status's dots and each token's nodes, given
/// the theme's colour for each token it sets (`0xRRGGBBAA`).
pub(crate) fn rules(
    dots: &DotMap,
    cells: &TokenMap,
    set: impl Fn(&str) -> Option<u32>,
) -> Vec<RowRule> {
    let by_status = dots
        .iter()
        .filter_map(|(status, d)| Some((rekindle_ui_hook::presence::dot_colour(status, &set)?, d)));
    let by_token = cells.iter().filter_map(|(token, d)| Some((set(token)?, d)));
    by_status
        .chain(by_token)
        .flat_map(|(colour, drawn)| {
            drawn.iter().filter_map(move |d| {
                Some(RowRule {
                    select: d.select.clone(),
                    action: RowAction::Cells(vec![Cell::new(
                        PropId::from_name(&d.prop)?,
                        rekindle_wire_inject::rgba(colour | 0xff),
                    )]),
                })
            })
        })
        .collect()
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
        let r = rules(&map, &TokenMap::new(), set);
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
        assert!(rules(&map, &TokenMap::new(), |_| None).is_empty());
        let cells: TokenMap = serde_json::from_str(
            r#"{"slider-thumb-default": [{"select": {"kind": "slider"}, "prop": "thumbTint"}]}"#,
        )
        .unwrap();
        let thumb = |t: &str| (t == "slider-thumb-default").then_some(0xffff_ff00);
        assert_eq!(rules(&map, &cells, thumb).len(), 1);
        assert_eq!(
            tokens(&map, &cells),
            [
                "status-online",
                "text-status-online",
                "text-status-dnd",
                "status-danger",
                "slider-thumb-default"
            ]
        );
    }
}
