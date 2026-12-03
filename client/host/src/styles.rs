//! The plugins' styles of the client's named surfaces, as row rules on the
//! nodes `wire.json`'s `surfaces` finds.
//!
//! A theme's format-2 `styles` reach the host already reduced to this
//! platform's support table, and a format-1 `surfaces` style is the same
//! thing with fewer properties. Both become `rekindle_wire_inject::style`
//! rules, which write the guest's own cells and place the guest's nodes
//! among their siblings, so Android and the iPhone draw one set of rules.
//! A rule for a surface the map lacks is left out. A rule for `pressed` or
//! `selected` is drawn in the state the guest marks
//! (`rekindle_wire_inject::style::state_rules`), after every rule without
//! a state so it wins on the same cell. A `transition` there eases the
//! fill, the border's colour, the radius, the opacity and a text's colour on
//! the guest's motion engine. The phones have no pointer and draw no `hover`,
//! and no `focused`. The moves (`move-to`) don't reach the phones: the
//! support table has none for them.

use std::collections::BTreeMap;

use rekindle_plugin_host::model::effects::Effect;
use rekindle_plugin_host::model::motion::{Easing, Timing, Transition};
#[cfg(any(target_os = "android", target_os = "ios"))]
use rekindle_plugin_host::model::style::Platform;
use rekindle_plugin_host::model::style::{Fill, State, StyleRule};
use rekindle_plugin_host::model::{Color, SurfaceStyle};
use rekindle_wire_inject::style::{self, Eases, Shadow, Style};
use rekindle_wire_inject::{Ease, EasedRest, RowRule, Selector};

/// This platform, for the runtime's support table.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) const PLATFORM: Platform = if cfg!(target_os = "ios") {
    Platform::Ios
} else {
    Platform::Android
};

fn argb(c: Color) -> u32 {
    u32::from_be_bytes([c.a, c.r, c.g, c.b])
}

fn fill(f: Fill) -> style::Fill {
    match f {
        Fill::Solid(c) => style::Fill::Solid(argb(c)),
        Fill::Linear { angle, from, to } => style::Fill::Linear {
            angle,
            from: argb(from),
            to: argb(to),
        },
    }
}

/// A format-1 surface style.
fn of_surface(s: &SurfaceStyle) -> Style {
    Style {
        background: s.background.map(|c| style::Fill::Solid(argb(c))),
        radius: s.radius,
        opacity: s.opacity,
        hidden: s.hidden,
        ..Style::default()
    }
}

/// What a rule's transition eases on a phone: the fill, the border's
/// colour, the radius, the opacity and a text's colour.
fn eases(t: &Transition) -> Eases {
    use rekindle_plugin_host::model::style::Property;
    Eases {
        background: t.animates(Property::Background),
        border: t.animates(Property::Border),
        radius: t.animates(Property::Radius),
        opacity: t.animates(Property::Opacity),
        color: t.animates(Property::Color),
    }
}

/// A rule's transition as the guest's motion engine runs it, when it eases
/// something on a phone ([`eases`]).
fn ease(t: &Transition) -> Option<Ease> {
    if eases(t) == Eases::default() {
        return None;
    }
    Some(match t.timing {
        Timing::Curve { ms, easing } => {
            let (easing, bezier) = match easing {
                Easing::Linear => (0, [0.0; 4]),
                Easing::EaseInOut => (1, [0.0; 4]),
                Easing::EaseIn => (2, [0.0; 4]),
                Easing::EaseOut => (3, [0.0; 4]),
                Easing::EaseOutCubic => (4, [0.0; 4]),
                Easing::Bezier(b) => (5, b),
            };
            Ease::Curve {
                ms: ms as f32,
                easing,
                bezier,
            }
        }
        Timing::Spring {
            stiffness,
            damping,
            mass,
        } => Ease::Spring {
            mass,
            stiffness,
            damping,
        },
    })
}

/// Where a phone can't blur behind a surface (`crate::app::glass`), a
/// rule's `backdrop-blur` makes its translucent fill denser instead: half of
/// what shows through is covered at a blur of 20 or more, less below.
fn denser(f: style::Fill, blur: Option<f32>) -> style::Fill {
    let Some(b) = blur.filter(|b| *b > 0.0) else {
        return f;
    };
    let k = (b / 20.0).min(1.0) * 0.5;
    let up = |c: u32| {
        let a = (c >> 24) as f32;
        let a = (a + (255.0 - a) * k).round() as u32;
        (a.min(255) << 24) | (c & 0x00ff_ffff)
    };
    match f {
        style::Fill::Solid(c) => style::Fill::Solid(up(c)),
        style::Fill::Linear { angle, from, to } => style::Fill::Linear {
            angle,
            from: up(from),
            to: up(to),
        },
    }
}

/// A format-2 rule's properties.
fn of_rule(r: &StyleRule) -> Style {
    let p = &r.props;
    Style {
        background: p.background.map(fill),
        border: p.border.map(|b| (b.width, argb(b.color))),
        radius: p.radius,
        shadow: p.shadow.map(|s| Shadow {
            x: s.x,
            y: s.y,
            blur: s.blur,
            color: argb(s.color),
        }),
        opacity: p.opacity,
        color: p.color.map(argb),
        hidden: p.hidden,
        width: p.width,
        order: p.order,
    }
}

/// Merge `over` onto `base`: each property it sets wins.
fn merge(base: &mut Style, over: Style) {
    base.background = over.background.or(base.background);
    base.border = over.border.or(base.border);
    base.radius = over.radius.or(base.radius);
    base.shadow = over.shadow.or(base.shadow);
    base.opacity = over.opacity.or(base.opacity);
    base.color = over.color.or(base.color);
    base.hidden |= over.hidden;
    base.width = over.width.or(base.width);
    base.order = over.order.or(base.order);
}

/// A style and the blur its rules ask for behind the surface.
type Blurred = (Style, Option<f32>);

/// The blur each surface's rules ask for behind it, the last rule's, by
/// name.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn blurs(rules: &[(String, Vec<StyleRule>)]) -> Vec<(String, f32)> {
    let mut out: BTreeMap<&str, f32> = BTreeMap::new();
    for r in rules.iter().flat_map(|(_, r)| r) {
        if r.select.state.is_none()
            && let Some(b) = r.props.backdrop_blur
        {
            out.insert(&r.select.surface, b);
        }
    }
    out.into_iter()
        .filter(|(_, b)| *b > 0.0)
        .map(|(n, b)| (n.to_string(), b))
        .collect()
}

/// The row rules for the plugins' surface styles (`surfaces`, the style
/// that applies per surface) and style rules (`rules`, each plugin's in the
/// order they were set), on the nodes `map` finds. The format-2 rules go
/// over the format-1 styles, and a later rule for a surface over an
/// earlier one. A surface in `glassed` is blurred behind for real, and
/// keeps its fill.
pub(crate) fn rows(
    surfaces: &[(String, SurfaceStyle)],
    rules: &[(String, Vec<StyleRule>)],
    map: &BTreeMap<String, Selector>,
    glassed: &std::collections::BTreeSet<String>,
) -> Vec<RowRule> {
    let fill = |name: &str, f: style::Fill, blur: Option<f32>| {
        if glassed.contains(name) {
            f
        } else {
            denser(f, blur)
        }
    };
    // Each surface's style, and the blur its rules ask for behind it.
    let mut by_surface: BTreeMap<(&str, Option<State>), Blurred> = BTreeMap::new();
    for (name, s) in surfaces {
        merge(
            &mut by_surface.entry((name, None)).or_default().0,
            of_surface(s),
        );
    }
    // How each surface moves into each state, and what moves: the last
    // rule's.
    let mut moves: BTreeMap<(&str, Option<State>), (Ease, Eases)> = BTreeMap::new();
    for r in rules.iter().flat_map(|(_, r)| r) {
        let (style, blur) = by_surface
            .entry((&r.select.surface, r.select.state))
            .or_default();
        merge(style, of_rule(r));
        *blur = r.props.backdrop_blur.or(*blur);
        if let Some(t) = &r.transition
            && let Some(e) = ease(t)
        {
            moves.insert((&r.select.surface, r.select.state), (e, eases(t)));
        }
    }
    // Each surface's look outside its states, which a state eases from.
    let rests: BTreeMap<&str, EasedRest> = by_surface
        .iter()
        .filter(|((_, state), _)| state.is_none())
        .map(|((name, _), (s, blur))| {
            let fill = s.background.map(|f| fill(name, f, *blur));
            let rest = EasedRest {
                background: fill.map(|f| match f {
                    style::Fill::Solid(c) | style::Fill::Linear { from: c, .. } => c,
                }),
                border: s.border.map(|(_, c)| c),
                radius: s.radius,
                opacity: s.opacity,
                color: s.color,
            };
            (*name, rest)
        })
        .collect();
    let mut out = Vec::new();
    let mut states = Vec::new();
    for ((name, state), (mut s, blur)) in by_surface {
        let Some(select) = map.get(name) else {
            continue;
        };
        s.background = s.background.map(|f| fill(name, f, blur));
        let state = match state {
            None => {
                if let (Some(o), true, false) = (s.opacity, IOS, s.hidden) {
                    out.push(stack_opacity(select, o));
                }
                // The iPhone's lists draw a row at their own width and lay
                // its content out at the row's.
                if let (Some(_), true) = (s.width, IOS) {
                    let width = Style {
                        width: s.width.take(),
                        ..Style::default()
                    };
                    let list = Selector::Kind(rekindle_wire::ElementKind::LIST);
                    let in_list = Selector::ChildOf(Box::new(list));
                    let select =
                        Selector::All(vec![select.clone(), Selector::Not(Box::new(in_list))]);
                    out.extend(style::rules(select, &width));
                }
                out.extend(style::rules(select.clone(), &s));
                continue;
            }
            Some(State::Pressed) => style::State::Pressed,
            Some(State::Selected) => style::State::Selected,
            Some(State::Hover | State::Focused) => continue,
        };
        // A state moves in as its own rule's transition says, and back as
        // the surface's own does; each stands in for the other. What moves
        // is what either names.
        let into = moves.get(&(name, Some(state_of(state)))).copied();
        let back = moves.get(&(name, None)).copied();
        let eased = |m: Option<(Ease, Eases)>| m.map(|(_, e)| e).unwrap_or_default();
        let (a, b) = (eased(into), eased(back));
        let motion = style::Motion {
            press: into.or(back).map(|(e, _)| e),
            release: back.or(into).map(|(e, _)| e),
            eases: Eases {
                background: a.background || b.background,
                border: a.border || b.border,
                radius: a.radius || b.radius,
                opacity: a.opacity || b.opacity,
                color: a.color || b.color,
            },
            rest: rests.get(name).copied().unwrap_or_default(),
        };
        states.extend(style::state_rules(select.clone(), state, &s, motion));
    }
    out.extend(states);
    out
}

const IOS: bool = cfg!(target_os = "ios");

/// The theme's state for a state the guest marks.
fn state_of(s: style::State) -> State {
    match s {
        style::State::Pressed => State::Pressed,
        style::State::Selected => State::Selected,
    }
}

/// The iPhone's host draws no `opacity` on a `stack`, so a surface that is
/// one has it on its children.
fn stack_opacity(select: &Selector, opacity: f32) -> RowRule {
    RowRule {
        select: Selector::ChildOf(Box::new(Selector::All(vec![
            Selector::Kind(rekindle_wire::ElementKind::STACK),
            select.clone(),
        ]))),
        action: rekindle_wire_inject::RowAction::Cells(vec![rekindle_wire_inject::Cell::new(
            rekindle_wire::PropId::from_name("opacity").expect("`opacity` is a PropId"),
            rekindle_wire::Value::F64(f64::from(opacity)),
        )]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekindle_plugin_host::model::style::{Selector as Sel, StyleProps};
    use rekindle_wire_inject::RowAction;

    fn rule(surface: &str, props: StyleProps) -> StyleRule {
        StyleRule {
            select: Sel {
                surface: surface.into(),
                state: None,
            },
            props,
            fallback: StyleProps::default(),
            transition: None,
        }
    }

    #[test]
    fn a_state_rule_comes_after_every_rule_without_one() {
        let map: BTreeMap<String, Selector> = [
            ("channel-list", Selector::Label("a".into())),
            ("channel.name", Selector::Label("b".into())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let white = Color {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        let mut selected = rule(
            "channel-list",
            StyleProps {
                color: Some(white),
                ..StyleProps::default()
            },
        );
        selected.select.state = Some(State::Selected);
        let mut hover = selected.clone();
        hover.select.state = Some(State::Hover);
        let base = rule(
            "channel.name",
            StyleProps {
                color: Some(Color { r: 0, ..white }),
                ..StyleProps::default()
            },
        );
        let out = rows(
            &[],
            &[("dev.x".to_string(), vec![selected, hover, base])],
            &map,
            &std::collections::BTreeSet::new(),
        );
        // channel.name's colour (its text, then the node), then the
        // selected row's (its text, then the node): hover draws nothing.
        assert_eq!(out.len(), 4);
        assert!(
            matches!(&out[2].select, Selector::All(s) if s[0] == Selector::Kind(rekindle_wire::ElementKind::TEXT))
        );
        let Selector::All(parts) = &out[2].select else {
            unreachable!()
        };
        assert!(matches!(&parts[1], Selector::Within(w) if matches!(**w, Selector::Any(_))));
    }

    #[test]
    fn rules_over_surfaces_on_the_mapped_nodes() {
        let map: BTreeMap<String, Selector> = [
            ("channel-list", Selector::Label("a".into())),
            ("chat.gift-button", Selector::Label("b".into())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let red = Color {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        };
        let v1 = vec![(
            "channel-list".to_string(),
            SurfaceStyle {
                hidden: false,
                opacity: Some(0.5),
                radius: Some(4.0),
                background: None,
            },
        )];
        let v2 = vec![(
            "dev.x".to_string(),
            vec![
                rule(
                    "channel-list",
                    StyleProps {
                        radius: Some(12.0),
                        background: Some(Fill::Solid(red)),
                        ..StyleProps::default()
                    },
                ),
                rule(
                    "chat.gift-button",
                    StyleProps {
                        hidden: true,
                        ..StyleProps::default()
                    },
                ),
                // Not on the map.
                rule(
                    "title-bar",
                    StyleProps {
                        hidden: true,
                        ..StyleProps::default()
                    },
                ),
            ],
        )];
        let out = rows(&v1, &v2, &map, &std::collections::BTreeSet::new());
        assert_eq!(out.len(), 2);
        let RowAction::Cells(cells) = &out[0].action else {
            panic!("channel-list is restyled")
        };
        let get = |n: &str| {
            cells
                .iter()
                .find(|c| c.prop.name() == Some(n))
                .map(|c| c.value.clone())
        };
        assert_eq!(get("radius"), Some(rekindle_wire::Value::F64(12.0)));
        assert_eq!(get("opacity"), Some(rekindle_wire::Value::F64(0.5)));
        assert_eq!(
            get("background"),
            Some(rekindle_wire::Value::color(0xffff_0000))
        );
        assert_eq!(out[1].action, RowAction::Drop);
    }
}

/// The first node of the themes' effect overlays, one node each.
#[cfg(any(target_os = "android", target_os = "ios"))]
const EFFECT_IDS: rekindle_wire::NodeId = rekindle_wire_inject::RESERVED + 0x0C01_0000;

/// The overlay a phone draws for `effect`: a gradient overlay as itself,
/// without its blend mode, and a vignette as a radial gradient out to its
/// colour. `None` for grain and a colour matrix, which aren't drawn.
fn overlay_of(effect: &Effect) -> Option<style::Overlay> {
    match effect {
        Effect::GradientOverlay {
            angle,
            radial,
            stops,
            ..
        } => Some(style::Overlay {
            colors: stops.iter().map(|c| argb(*c)).collect(),
            angle: *angle,
            radial: *radial,
        }),
        Effect::Vignette { amount, color } => {
            let rgb = argb(*color) & 0x00ff_ffff;
            let alpha = (amount.clamp(0.0, 1.0) * 255.0).round() as u32;
            Some(style::Overlay {
                colors: vec![rgb, (alpha << 24) | rgb],
                angle: 0.0,
                radial: true,
            })
        }
        _ => None,
    }
}

/// The themes' effects as overlays over the `app` surface, each as this
/// phone draws it: a shader as its fallback.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn effects(
    effects: &[(String, Vec<Effect>)],
    map: &BTreeMap<String, Selector>,
) -> Vec<rekindle_wire_inject::Mount> {
    let Some(app) = map.get("app") else {
        return Vec::new();
    };
    effects
        .iter()
        .flat_map(|(_, e)| e)
        .filter_map(|e| overlay_of(e.for_platform(Some(PLATFORM))))
        .zip(0..)
        .map(|(o, i)| style::overlay(app.clone(), EFFECT_IDS + i, &o))
        .collect()
}

/// The first node of the theme's background mount.
#[cfg(any(target_os = "android", target_os = "ios"))]
const BACKDROP_IDS: rekindle_wire::NodeId = rekindle_wire_inject::RESERVED + 0x0C00_0000;

/// A file's bytes as a `data:` URI, by its first bytes.
pub(crate) fn data_uri(bytes: &[u8]) -> String {
    use base64::Engine as _;
    let mime = match bytes {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, ..] => "image/jpeg",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [b'G', b'I', b'F', ..] => "image/gif",
        _ if bytes.trim_ascii_start().starts_with(b"<") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// The phone's image name for an icon a theme names: the client's
/// desktop name (`MagnifyingGlass`) as the phones spell it
/// (`ic_mana_magnifying_glass`), or a phone name as it is.
pub(crate) fn icon_name(name: &str) -> String {
    if name.contains('_') || name.chars().all(|c| !c.is_ascii_uppercase()) {
        return name.to_string();
    }
    let mut out = String::from("ic_mana_");
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The rules that draw a theme's icon `name` from `uri` wherever the guest
/// draws the client's own.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn icon_rule(name: &str, uri: &str) -> RowRule {
    let from = format!("res://{}", icon_name(name));
    let prop = rekindle_wire::PropId::from_name("uri").expect("`uri` is a PropId");
    RowRule {
        select: Selector::Cell {
            prop,
            value: rekindle_wire::Value::Str(from),
        },
        // Cells, not a replace in the guest's op: the guest drew most
        // icons before the theme loaded.
        action: rekindle_wire_inject::RowAction::Cells(vec![rekindle_wire_inject::Cell::new(
            prop,
            rekindle_wire::Value::Str(uri.to_string()),
        )]),
    }
}

/// The mount that draws a theme's background image (`uri`) under the
/// node `under` finds, at `dim`.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn background(
    under: &Selector,
    picture: &style::Picture,
) -> rekindle_wire_inject::Mount {
    style::backdrop(
        under.clone(),
        BACKDROP_IDS,
        picture,
        Some(crate::app::glass::PICTURE_TAG),
    )
}

/// What the themes' files make on the phone: the background's mount, the
/// icon rules, and the sound pack, kept while the files stay the same, and
/// the picture under the app that a blurred surface's glass copies.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Default)]
pub(crate) struct Drawn {
    key: Vec<(usize, usize)>,
    pub(crate) mounts: Vec<rekindle_wire_inject::Mount>,
    pub(crate) rows: Vec<RowRule>,
    pub(crate) picture: Option<style::Picture>,
}

/// The names the guest gives an emoji's image (`emoji://<name>`) for a
/// pack's `name`: the guest keeps `fe0f` where the pack's names leave it
/// out (`2764-fe0f` for `2764`, `0023-fe0f-20e3` for `23-20e3`).
fn emoji_names(name: &str) -> Vec<String> {
    let parts: Vec<&str> = name.split('-').collect();
    let mut firsts = vec![parts[0].to_string()];
    if parts[0].len() < 4 {
        firsts.push(format!("{:0>4}", parts[0]));
    }
    let mut out = Vec::new();
    for first in firsts {
        let rest = parts[1..].join("-");
        let with = |mid: &str| {
            [first.as_str(), mid, rest.as_str()]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("-")
        };
        out.push(with(""));
        if !parts.contains(&"200d") {
            out.push(format!("{}-fe0f", with("")));
            if parts.len() > 1 {
                out.push(with("fe0f"));
            }
        }
    }
    out.dedup();
    out
}

/// The `p` field of an object value.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn field(v: &rekindle_wire::Value, p: rekindle_wire::PropId) -> Option<&rekindle_wire::Value> {
    match v {
        rekindle_wire::Value::Object(fields) => {
            fields.iter().find(|(q, _)| *q == p).map(|(_, v)| v)
        }
        _ => None,
    }
}

/// The emoji the guest shows, by the names its images give them
/// (`emoji://<name>`).
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn shown_emoji(guest: &rekindle_wire::Tree) -> std::collections::BTreeSet<String> {
    let uri = rekindle_wire::PropId::from_name("uri").expect("`uri` is a PropId");
    let image = rekindle_wire::PropId::from_name("image").expect("`image` is a PropId");
    let name = |v: &rekindle_wire::Value| match v {
        rekindle_wire::Value::Str(s) => Some(s.strip_prefix("emoji://")?.to_string()),
        _ => None,
    };
    let mut shown = std::collections::BTreeSet::new();
    for n in guest.nodes() {
        shown.extend(guest.props().get(n.id, uri).and_then(name));
        // A message's emoji are images in its text's spans.
        if let Some(rekindle_wire::Value::Array(spans)) =
            guest.props().get(n.id, rekindle_wire::turn::SPANS)
        {
            shown.extend(
                spans
                    .iter()
                    .filter_map(|s| field(field(s, image)?, uri))
                    .filter_map(name),
            );
        }
    }
    shown
}

/// The rule that draws the packs' emoji (name to file) in place of the
/// guest's own, on every image whose `uri` is `emoji://` and every image
/// in a text's spans.
fn emoji_rule(emoji: &BTreeMap<String, String>) -> RowRule {
    let uri = rekindle_wire::PropId::from_name("uri").expect("`uri` is a PropId");
    let to = emoji
        .iter()
        .flat_map(|(name, file)| {
            emoji_names(name)
                .into_iter()
                .map(move |n| (format!("emoji://{n}"), file.clone()))
        })
        .collect();
    RowRule {
        select: Selector::Any(vec![
            Selector::Prefix {
                prop: uri,
                prefix: "emoji://".into(),
            },
            // A message's emoji, images in its text's spans.
            Selector::HasCell(rekindle_wire::turn::SPANS),
        ]),
        action: rekindle_wire_inject::RowAction::Map { prop: uri, to },
    }
}

/// The themes' files (`assets`, as the Driver holds them) as mounts and
/// rules on the nodes `map` finds, and the sound pack written under `dir`.
/// A later theme's background, icon, sound or emoji wins.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn assets(
    assets: &[(String, rekindle_plugin_host::model::assets::ThemeAssets)],
    map: &BTreeMap<String, Selector>,
    dir: &std::path::Path,
    drawn: &mut Drawn,
    set_sounds: impl FnOnce(BTreeMap<String, std::path::PathBuf>),
) {
    use rekindle_plugin_host::model::assets::{Fit, Under};
    let key: Vec<(usize, usize)> = assets
        .iter()
        .flat_map(|(_, a)| {
            a.background
                .iter()
                .filter_map(|b| b.image.as_ref())
                .chain(a.icons.values())
                .chain(a.sounds.values())
                .chain(a.emoji.values())
                .map(|f| (f.as_ptr() as usize, f.len()))
        })
        .collect();
    if key == drawn.key {
        return;
    }
    drawn.key = key;
    drawn.mounts.clear();
    drawn.rows.clear();
    drawn.picture = None;
    let mut icons = BTreeMap::new();
    let mut sounds = BTreeMap::new();
    let mut emoji = BTreeMap::new();
    let mut shown = None;
    for (plugin, a) in assets {
        emoji.extend(a.emoji.iter().map(|(k, v)| (k.clone(), data_uri(v))));
        if a.background.as_ref().is_some_and(|b| b.image.is_some()) {
            shown = a.background.clone();
        }
        icons.extend(a.icons.iter().map(|(k, v)| (k.clone(), v.clone())));
        for (name, bytes) in &a.sounds {
            let ext = match &bytes[..] {
                [b'O', b'g', b'g', b'S', ..] => "ogg",
                [b'R', b'I', b'F', b'F', ..] => "wav",
                _ => "mp3",
            };
            let file = dir.join(format!("{plugin}-{name}.{ext}"));
            if std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(&file, bytes))
                .is_ok()
            {
                sounds.insert(name.clone(), file);
            }
        }
    }
    set_sounds(sounds);
    for (name, svg) in &icons {
        drawn.rows.push(icon_rule(name, &data_uri(svg)));
    }
    if !emoji.is_empty() {
        drawn.rows.push(emoji_rule(&emoji));
    }
    if let Some(b) = shown {
        let place = match b.under {
            Under::App => "app",
            Under::Chat => "chat",
        };
        if let (Some(under), Some(image)) = (map.get(place), b.image.as_ref()) {
            let fit = match b.fit {
                Fit::Cover => "cover",
                Fit::Contain => "fit",
                Fit::Fill => "fill",
            };
            let picture = style::Picture {
                uri: data_uri(image),
                fit: fit.into(),
                opacity: b.opacity,
                dim: b.dim,
            };
            drawn.mounts.push(background(under, &picture));
            if b.under == Under::App {
                drawn.picture = Some(picture.clone());
            }
            // The phones stack the chat's panel over the channel list's,
            // so under translucent fills the list shows through the chat.
            // The picture goes under the chat's panel too, and covers it.
            if let (Under::App, Some(panel)) = (b.under, map.get("chat-panel")) {
                drawn.mounts.push(style::backdrop(
                    panel.clone(),
                    BACKDROP_IDS + 0x10,
                    &picture,
                    None,
                ));
            }
        }
    }
}

#[cfg(test)]
mod asset_tests {
    use super::*;

    #[test]
    fn a_blur_makes_a_fill_denser_and_effects_become_overlays() {
        let f = denser(style::Fill::Solid(0x8000_0000), Some(20.0));
        assert_eq!(f, style::Fill::Solid(0xc000_0000));
        assert_eq!(
            denser(style::Fill::Solid(0x8000_0000), None),
            style::Fill::Solid(0x8000_0000)
        );
        let c = |a: u8| Color {
            r: 0x8a,
            g: 0x6d,
            b: 0xff,
            a,
        };
        let radial = overlay_of(&Effect::GradientOverlay {
            angle: 0.0,
            radial: true,
            stops: vec![c(0x26), c(0)],
            blend: rekindle_plugin_host::model::effects::Blend::Screen,
        })
        .unwrap();
        assert_eq!(radial.colors, [0x268a_6dff, 0x008a_6dff]);
        assert!(radial.radial);
        let vignette = overlay_of(&Effect::Vignette {
            amount: 0.5,
            color: c(255),
        })
        .unwrap();
        assert_eq!(vignette.colors, [0x008a_6dff, 0x808a_6dff]);
        assert!(overlay_of(&Effect::Grain { amount: 0.1 }).is_none());
    }

    #[test]
    fn a_packs_emoji_takes_the_names_the_guest_gives_it() {
        assert_eq!(emoji_names("1f525"), ["1f525", "1f525-fe0f"]);
        assert_eq!(emoji_names("2764"), ["2764", "2764-fe0f"]);
        assert!(emoji_names("23-20e3").contains(&"0023-fe0f-20e3".to_string()));
        assert_eq!(emoji_names("1f636-200d-1f32b"), ["1f636-200d-1f32b"]);
        let rule = emoji_rule(&[("2764".to_string(), "data:x".to_string())].into());
        let rekindle_wire_inject::RowAction::Map { to, .. } = rule.action else {
            panic!("a map")
        };
        assert_eq!(
            to.get("emoji://2764-fe0f").map(String::as_str),
            Some("data:x")
        );
    }

    #[test]
    fn icon_names_follow_the_phones_spelling() {
        assert_eq!(icon_name("MagnifyingGlass"), "ic_mana_magnifying_glass");
        assert_eq!(icon_name("Bell"), "ic_mana_bell");
        assert_eq!(icon_name("ic_mana_gift"), "ic_mana_gift");
        assert!(data_uri(b"<svg/>").starts_with("data:image/svg+xml;base64,"));
        assert!(data_uri(&[0x89, b'P', b'N', b'G']).starts_with("data:image/png"));
    }
}
