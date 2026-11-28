use super::*;

#[test]
fn the_gallery_has_every_component_and_variant() {
    let all: Vec<Node> = roots().into_iter().map(|r| r.tree).collect();
    let has = |component: &str, variant: Option<&str>| {
        all.iter().flat_map(|t| t.preorder()).any(|n| {
            n.component == component
                && variant.is_none_or(|v| n.prop("variant") == Some(&Prop::Text(v.into())))
        })
    };
    for c in components() {
        assert!(has(&c.name, None), "{}", c.name);
        for v in &c.variants {
            assert!(has(&c.name, Some(v)), "{}/{v}", c.name);
        }
    }
    let kinds: Vec<Kind> = roots().iter().map(|r| r.kind).collect();
    for k in Kind::ALL {
        assert!(kinds.contains(&k), "{k}");
    }
}

#[test]
fn ids_are_unique_in_each_root_and_roots_are_named_once() {
    let mut names: Vec<String> = roots().into_iter().map(|r| r.name).collect();
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n);
    for r in roots() {
        let mut ids: Vec<&str> = r
            .tree
            .preorder()
            .into_iter()
            .filter(|n| !n.id.is_empty())
            .map(|n| n.id.as_str())
            .collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n, "{}", r.name);
        // The contract's handles.
        for id in ids {
            assert!(
                id.len() <= 64
                    && id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')),
                "{id}"
            );
        }
        assert_eq!(r.tree.component, r.kind.root_component());
    }
}

#[test]
fn every_event_of_every_component_has_a_step_with_the_schemas_value() {
    let all = steps("desktop");
    for c in components() {
        for e in &c.events {
            if e == "dismiss" {
                continue;
            }
            let s = all
                .iter()
                .find(|s| s.component == c.name && s.expect.event == *e)
                .unwrap_or_else(|| panic!("no step sends {}'s {e}", c.name));
            let want = match e.as_str() {
                "press" => Shape::None,
                "input" | "submit" => Shape::Text,
                _ => c.change.unwrap(),
            };
            assert_eq!(s.expect.shape, want, "{} {e}", c.name);
        }
    }
    for k in [Kind::Popout, Kind::Modal] {
        assert!(
            all.iter()
                .any(|s| s.act == Act::Dismiss && root_named(&s.root).unwrap().kind == k)
        );
    }
}

#[test]
fn the_platforms_name_real_components_and_root_kinds() {
    assert!(platforms().contains(&"desktop") && platforms().contains(&"phones"));
    for p in platforms() {
        for m in &platform(p).unwrap().missing {
            let (c, v) = m
                .split_once('/')
                .map_or((m.as_str(), None), |(c, v)| (c, Some(v)));
            let c = component(c).unwrap_or_else(|| panic!("{p}: {m}"));
            if let Some(v) = v {
                assert!(c.variants.iter().any(|x| x == v), "{p}: {m}");
            }
        }
    }
    assert_eq!(
        root_kinds("phones"),
        [
            Kind::Popout,
            Kind::Modal,
            Kind::PickerTab,
            Kind::Page,
            Kind::SettingsExtra,
            Kind::SettingsField
        ]
    );
    assert_eq!(root_kinds("desktop"), Kind::ALL);
}

#[test]
fn a_platforms_components_are_checked_against_the_table() {
    let mut got = expected_components("phones").unwrap();
    assert!(component_problems("phones", &got).is_empty());
    assert!(!got.iter().any(|(c, _)| c == "page"));
    got.push(("page".into(), Vec::new()));
    let p = component_problems("phones", &got);
    assert_eq!(
        p,
        ["`page` is reported, but components.toml lists it as missing"]
    );
    got.retain(|(c, _)| c != "page" && c != "slider");
    let input = got.iter_mut().find(|(c, _)| c == "input").unwrap();
    input.1.push("bogus".into());
    assert_eq!(component_problems("phones", &got).len(), 2);
}

fn opened(r: &Root) -> Line {
    Line::Opened {
        root: r.name.clone(),
        nodes: r.node_ids(1),
    }
}

/// The lines a plugin logs when every step of `platform` comes back as it
/// should.
fn perfect(platform: &str) -> Vec<Line> {
    let mut lines = vec![Line::Components {
        components: expected_components(platform).unwrap(),
    }];
    for r in platform_roots(platform) {
        lines.push(opened(&r));
        for s in root_steps(&r) {
            let value = s
                .expect
                .value
                .clone()
                .unwrap_or_else(|| match s.expect.shape {
                    Shape::Color => Value::Color([1, 2, 3, 255]),
                    Shape::None => Value::None,
                    other => panic!("{other:?}"),
                });
            if s.act == Act::Dismiss {
                lines.push(Line::Closed { root: s.root });
                continue;
            }
            if let Value::Text(t) = &value
                && s.expect.event == "input"
            {
                // One `input` a keystroke.
                for k in 1..t.len() {
                    lines.push(Line::Event {
                        root: s.root.clone(),
                        id: s.id.clone(),
                        event: "input".into(),
                        value: Value::Text(t[..k].into()),
                    });
                }
            }
            lines.push(Line::Event {
                root: s.root,
                id: s.id,
                event: s.expect.event,
                value,
            });
        }
    }
    lines
}

#[test]
fn a_perfect_run_passes_and_each_kind_of_mistake_fails() {
    let lines = perfect("phones");
    let r = check("phones", &lines);
    assert!(r.ok(), "{r}");
    assert!(r.not_run.is_empty(), "{r}");

    // A missing event.
    let mut missing = lines.clone();
    let at = missing
        .iter()
        .position(|l| matches!(l, Line::Event { event, .. } if event == "change"))
        .unwrap();
    missing.remove(at);
    assert_eq!(check("phones", &missing).failed.len(), 1);

    // Two events swapped.
    let mut swapped = lines.clone();
    let a = swapped
        .iter()
        .position(|l| matches!(l, Line::Event { id, .. } if id == "button.primary"))
        .unwrap();
    swapped.swap(a, a + 1);
    let r = check("phones", &swapped);
    assert!(r.failed.iter().any(|f| f.contains("out of order")), "{r}");

    // A value of the wrong type.
    let mut wrong = lines.clone();
    for l in &mut wrong {
        if let Line::Event { id, value, .. } = l
            && id == "select"
        {
            *value = Value::Number(1.0);
        }
    }
    let r = check("phones", &wrong);
    assert!(r.failed.iter().any(|f| f.contains("want a Index")), "{r}");

    // A root opened and closed on the way to another counts from its last
    // opening.
    let r = root_named("popout-2").unwrap();
    let mut again = vec![
        opened(&r),
        Line::Closed {
            root: r.name.clone(),
        },
    ];
    again.extend(lines.iter().cloned());
    let r = check("phones", &again);
    assert!(r.ok(), "{r}");

    // A step the driver couldn't take is not run, not failed.
    let Line::Event { root, id, .. } = &lines[at] else {
        unreachable!()
    };
    let mut skipped = missing;
    skipped.push(Line::Skipped {
        root: root.clone(),
        id: id.clone(),
        event: "change".into(),
        why: "no element".into(),
    });
    let r = check("phones", &skipped);
    assert!(r.ok() && r.not_run.len() == 1, "{r}");
}

#[test]
fn a_line_reads_back_from_a_log_that_quotes_it() {
    let l = Line::Event {
        root: "modal-1".into(),
        id: "tabs.pill".into(),
        event: "change".into(),
        value: Value::Text("b".into()),
    };
    let logged = l.to_log();
    assert_eq!(
        Line::parse(&format!("[123] plugin dev.ui-conformance Info: {logged}")),
        Some(l.clone())
    );
    let quoted = format!("plugin says \"{}\"", logged.replace('"', "\\\""));
    assert_eq!(Line::parse(&quoted), Some(l));
    assert_eq!(Line::parse("conformance is a word"), None);
}

#[test]
fn node_ids_follow_creation_order() {
    let r = root_named("popout-1").unwrap();
    let ids = r.node_ids(10);
    assert_eq!(ids["popout-1"], 10);
    // `text.body` holds a text node before its span.
    let body = ids["text.body"];
    assert_eq!(ids["text.body:span"], body + 2);
}
