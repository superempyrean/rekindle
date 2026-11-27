//! Images on a client's wire fetched from a URL of a plugin's instead of
//! the one the client built.
//!
//! The guest gives an image its URL in the `uri` cell, and the platform
//! fetches it. The client builds a badge's URL from the badge's icon
//! (`<cdn>/badge-icons/<icon>.png`), so a plugin's icon that is an `https`
//! URL ends up inside the CDN's. [`rules`] finds those images in the
//! guest's tree and gives each the URL
//! `crate::embedded::net::media_url` takes back out, as desktop's fetch
//! hook does.

use std::collections::BTreeSet;

use rekindle_wire::{PropId, Tree, Value};
use rekindle_wire_inject::{Cell, RowAction, RowRule, Selector};

fn uri() -> PropId {
    PropId::from_name("uri").expect("the PropId table has `uri`")
}

/// The rules that give each image in `tree` whose URL `to` maps the URL it
/// maps to.
pub(crate) fn rules(tree: &Tree, to: impl Fn(&str) -> Option<String>) -> Vec<RowRule> {
    let uri = uri();
    let urls: BTreeSet<&str> = tree
        .nodes()
        .filter_map(|n| match tree.props().get(n.id, uri) {
            Some(Value::Str(u)) => Some(u.as_str()),
            _ => None,
        })
        .collect();
    urls.into_iter()
        .filter_map(|from| {
            let new = to(from)?;
            Some(RowRule {
                select: Selector::Cell {
                    prop: uri,
                    value: Value::Str(from.into()),
                },
                action: RowAction::Cells(vec![Cell::new(uri, Value::Str(new))]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekindle_wire::{ElementKind, NodeOp, Turn};

    #[test]
    fn an_image_whose_url_maps_gets_the_new_one() {
        let built = "https://cdn.example/badge-icons/https://badges.example/a.png.png";
        let mut tree = Tree::new();
        let mut t = Turn::new();
        for (node, url) in [(1, built), (2, "res://avatar"), (3, built)] {
            t.push(NodeOp::Create {
                node,
                kind: ElementKind::IMAGE,
                props: vec![(uri(), Value::Str(url.into()))],
            });
        }
        tree.apply(&t);
        let to = |u: &str| (u == built).then(|| "https://badges.example/a.png".to_string());
        let r = rules(&tree, to);
        let [rule] = &r[..] else { panic!("{r:?}") };
        assert_eq!(
            rule.action,
            RowAction::Cells(vec![Cell::new(
                uri(),
                Value::Str("https://badges.example/a.png".into())
            )])
        );
    }
}
