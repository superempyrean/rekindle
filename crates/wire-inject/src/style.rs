//! A theme's style rule on a named surface, as the cells a split client's
//! host draws.
//!
//! A surface is a node a [`Selector`] finds in the guest's tree. [`rule`]
//! makes the [`RowRule`] that drops a hidden surface or writes the style's
//! cells on it. The cells are the ones the guest writes itself, in its own
//! shapes, so every host that draws the guest's look draws them:
//!
//! - a colour fill is `background`, and `backgroundGradient` with the same
//!   colour at both ends, so a gradient the guest wrote doesn't paint over
//!   it;
//! - a linear gradient is `backgroundGradient` as a record of `angle`
//!   (CSS degrees: 180 runs top to bottom), `colors` and `positions`, with
//!   `background` set to its first colour for a host that draws only that;
//! - a border is `borderColor` and `borderWidth`;
//! - a radius is `radius` and each corner's radius, which the guest also
//!   writes and which win over `radius`;
//! - a shadow is the guest's `shadow` record (`color`, `opacity`, `radius`
//!   as the blur, `offsetX`, `offsetY`, `elevation`) with `shadowOutset`
//!   set. Android draws a shadow without `shadowOutset` as a faint
//!   elevation from the node's outline, and the iPhone draws both the same;
//! - opacity is `opacity`.
//!
//! The host's support table says what each platform draws of them.

use rekindle_wire::{PropId, Value};

use rekindle_wire::{ElementKind, NodeId};

use crate::{Cell, Mount, MountNode, RowAction, RowRule, Selector};

/// A fill: `0xAARRGGBB` colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Solid(u32),
    /// `angle` in CSS degrees: 0 runs bottom to top, 90 left to right.
    Linear {
        angle: f32,
        from: u32,
        to: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    /// `0xAARRGGBB`.
    pub color: u32,
}

/// What a rule sets on a surface. `None` leaves the guest's own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub background: Option<Fill>,
    /// Width in logical pixels, and the colour, `0xAARRGGBB`.
    pub border: Option<(f32, u32)>,
    pub radius: Option<f32>,
    pub shadow: Option<Shadow>,
    pub opacity: Option<f32>,
    /// The text's colour, `0xAARRGGBB`: on the node, and on every text
    /// node under it.
    pub color: Option<u32>,
    pub hidden: bool,
}

fn prop(name: &str) -> PropId {
    PropId::from_name(name).unwrap_or_else(|| panic!("`{name}` is a PropId"))
}

fn num(x: f32) -> Value {
    Value::F64(f64::from(x))
}

fn record(fields: &[(&str, Value)]) -> Value {
    Value::Object(fields.iter().map(|(n, v)| (prop(n), v.clone())).collect())
}

fn gradient(angle: f32, from: u32, to: u32) -> Value {
    record(&[
        ("angle", num(angle)),
        (
            "colors",
            Value::Array(vec![Value::color(from), Value::color(to)]),
        ),
        ("positions", Value::Array(vec![num(0.0), num(1.0)])),
    ])
}

impl Style {
    /// The cells that draw this style. Empty for a hidden style, which
    /// [`rule`] drops instead.
    pub fn cells(&self) -> Vec<Cell> {
        let mut out = Vec::new();
        if self.hidden {
            return out;
        }
        let mut cell = |name: &str, v: Value| out.push(Cell::new(prop(name), v));
        match self.background {
            Some(Fill::Solid(c)) => {
                cell("background", Value::color(c));
                cell("backgroundGradient", gradient(180.0, c, c));
            }
            Some(Fill::Linear { angle, from, to }) => {
                cell("background", Value::color(from));
                cell("backgroundGradient", gradient(angle, from, to));
            }
            None => {}
        }
        if let Some((width, color)) = self.border {
            cell("borderColor", Value::color(color));
            cell("borderWidth", num(width));
        }
        if let Some(r) = self.radius {
            for name in [
                "radius",
                "radiusTopLeft",
                "radiusTopRight",
                "radiusBottomLeft",
                "radiusBottomRight",
            ] {
                cell(name, num(r));
            }
        }
        if let Some(s) = self.shadow {
            cell(
                "shadow",
                record(&[
                    ("color", Value::color(s.color | 0xff00_0000)),
                    ("opacity", num(f32::from((s.color >> 24) as u8) / 255.0)),
                    ("radius", num(s.blur)),
                    ("offsetX", num(s.x)),
                    ("offsetY", num(s.y)),
                    ("elevation", num(s.blur / 2.0)),
                ]),
            );
            cell("shadowOutset", Value::Bool(true));
        }
        if let Some(o) = self.opacity {
            cell("opacity", num(o.clamp(0.0, 1.0)));
        }
        if let Some(c) = self.color {
            cell("color", Value::color(c));
        }
        out
    }
}

/// The rules that draw `style` on the guest's nodes `select` finds: drop
/// them when hidden, else write the style's cells, and the text colour on
/// the text under them too. Empty for a style that sets nothing.
pub fn rules(select: Selector, style: &Style) -> Vec<RowRule> {
    if style.hidden {
        return vec![RowRule {
            select,
            action: RowAction::Drop,
        }];
    }
    let mut out = Vec::new();
    if let Some(c) = style.color {
        out.push(RowRule {
            select: Selector::All(vec![
                Selector::Kind(ElementKind::TEXT),
                Selector::Within(Box::new(select.clone())),
            ]),
            action: RowAction::Cells(vec![Cell::new(prop("color"), Value::color(c))]),
        });
    }
    let cells = style.cells();
    if !cells.is_empty() {
        out.push(RowRule {
            select,
            action: RowAction::Cells(cells),
        });
    }
    out
}

/// A picture behind the client's own nodes: a layer the size of `under`'s
/// node, put before its first child, holding an image from `uri` (any URI
/// the platform's image loader takes, a `data:` URI too) at `opacity` and a
/// black layer over it at `dim` (both 0 to 1). The ids are `root` and the
/// two after it. The guest's surfaces over it need translucent fills for it
/// to show.
pub fn backdrop(
    under: Selector,
    root: NodeId,
    uri: &str,
    fit: &str,
    opacity: f32,
    dim: f32,
) -> Mount {
    let layer = |id: NodeId, kind: ElementKind, mut extra: Vec<Cell>, children: Vec<NodeId>| {
        let mut cells = vec![
            Cell::new(prop("absolute"), Value::Bool(true)),
            Cell::new(prop("width"), Value::Str("fill".into())),
            Cell::new(prop("height"), Value::Str("fill".into())),
        ];
        cells.append(&mut extra);
        MountNode {
            id,
            kind,
            cells,
            children,
            on_press: None,
        }
    };
    let dim = (dim.clamp(0.0, 1.0) * 255.0).round() as u32;
    Mount {
        under,
        after: None,
        // Any child: the first one.
        before: Some(Selector::Not(Box::new(Selector::Kind(ElementKind::new(
            "-",
        ))))),
        root,
        nodes: vec![
            layer(
                root,
                ElementKind::VIEW,
                Vec::new(),
                vec![root + 1, root + 2],
            ),
            layer(
                root + 1,
                ElementKind::IMAGE,
                vec![
                    Cell::new(prop("uri"), Value::Str(uri.into())),
                    Cell::new(prop("scale"), Value::Str(fit.into())),
                    Cell::new(prop("opacity"), num(opacity.clamp(0.0, 1.0))),
                ],
                Vec::new(),
            ),
            layer(
                root + 2,
                ElementKind::VIEW,
                vec![Cell::new(prop("background"), Value::color(dim << 24))],
                Vec::new(),
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(cells: &[Cell]) -> Vec<&'static str> {
        cells.iter().map(|c| c.prop.name().unwrap()).collect()
    }

    #[test]
    fn each_property_is_the_guests_own_cells() {
        let style = Style {
            background: Some(Fill::Linear {
                angle: 90.0,
                from: 0xffff_0000,
                to: 0xff00_00ff,
            }),
            border: Some((2.0, 0xff00_ff00)),
            radius: Some(12.0),
            shadow: Some(Shadow {
                x: 0.0,
                y: 4.0,
                blur: 24.0,
                color: 0x6600_0000,
            }),
            opacity: Some(0.9),
            color: None,
            hidden: false,
        };
        let cells = style.cells();
        assert_eq!(
            names(&cells),
            [
                "background",
                "backgroundGradient",
                "borderColor",
                "borderWidth",
                "radius",
                "radiusTopLeft",
                "radiusTopRight",
                "radiusBottomLeft",
                "radiusBottomRight",
                "shadow",
                "shadowOutset",
                "opacity"
            ]
        );
        let Value::Object(g) = &cells[1].value else {
            panic!("a gradient is a record")
        };
        assert_eq!(g[0], (prop("angle"), Value::F64(90.0)));
        let Value::Object(s) = &cells[9].value else {
            panic!("a shadow is a record")
        };
        // The colour is opaque and its alpha the record's opacity.
        assert_eq!(s[0], (prop("color"), Value::color(0xff00_0000)));
        assert_eq!(s[1], (prop("opacity"), num(f32::from(0x66u8) / 255.0)));
    }

    #[test]
    fn a_solid_fill_covers_the_guests_gradient() {
        let cells = Style {
            background: Some(Fill::Solid(0xff12_3456)),
            ..Style::default()
        }
        .cells();
        assert_eq!(names(&cells), ["background", "backgroundGradient"]);
    }

    #[test]
    fn a_backdrop_is_a_checked_mount_before_the_first_child() {
        let m = backdrop(
            Selector::Label("x".into()),
            crate::RESERVED + 0x10,
            "data:image/png;base64,AA",
            "cover",
            1.0,
            0.35,
        );
        let work = crate::Work {
            mounts: vec![m.clone()],
            ..crate::Work::default()
        };
        work.check().unwrap();
        assert_eq!(m.nodes.len(), 3);
        assert_eq!(m.nodes[1].kind, ElementKind::IMAGE);
        assert_eq!(
            m.nodes[2].cells.last().unwrap().value,
            Value::color(0x5900_0000)
        );
    }

    #[test]
    fn hidden_drops_and_empty_makes_no_rule() {
        let sel = Selector::Label("x".into());
        let hidden = Style {
            hidden: true,
            opacity: Some(0.5),
            ..Style::default()
        };
        assert_eq!(rules(sel.clone(), &hidden)[0].action, RowAction::Drop);
        assert!(rules(sel.clone(), &Style::default()).is_empty());
        let coloured = Style {
            color: Some(0xffff_0000),
            ..Style::default()
        };
        // The text under the node, then the node.
        assert_eq!(rules(sel, &coloured).len(), 2);
    }
}
