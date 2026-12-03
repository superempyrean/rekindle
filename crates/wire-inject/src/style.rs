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
//! - opacity is `opacity`;
//! - a width is `width`, in logical pixels, and a node that would grow along
//!   its row has its `flex` set to 0, which wins over a width;
//! - an order places the node among its siblings ([`RowAction::Order`]).
//!
//! The host's support table says what each platform draws of them.
//!
//! [`state_rules`] draws a style in a [`State`] the guest marks on its own
//! nodes: pressed, through the `active` mirror of each cell
//! (`activeBackground` and the rest), which the host draws while the node
//! is pressed, and through the pressed colours of a `press_look` worklet,
//! which the guest's motion engine eases; selected, on the nodes the guest
//! marks `accessibilitySelected`. A style with a transition eases its fill,
//! border colour, radius, opacity and a text's colour on the motion engine:
//! a button through its own worklet, and a row or a selection through a
//! worklet of rekindle's ([`RowAction::Eased`]).

use rekindle_wire::{PropId, Value};

use rekindle_wire::{ElementKind, NodeId};

use crate::{
    Cell, Ease, Eased, EasedBy, EasedRest, Mount, MountNode, Pressed, RowAction, RowRule, Selector,
};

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
    /// Logical pixels.
    pub width: Option<f32>,
    /// The node's place among its siblings, lowest first.
    pub order: Option<i32>,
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
        if let Some(w) = self.width {
            cell("width", num(w));
        }
        out
    }
}

/// A state a style can apply in, as the guest marks it on its nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// While the node is pressed: on the surface's node and the pressable
    /// nodes in it, those with the guest's pressed look
    /// (`activeBackground`) or the `button` role.
    Pressed,
    /// While the node is `accessibilitySelected`: the surface's node, the
    /// surface's nodes inside a selected one (the name in a selected
    /// channel row), and the selected nodes in the surface (the selected
    /// row in a list).
    Selected,
}

impl Style {
    /// The `active` mirror of [`Style::cells`], which the host draws while
    /// the node is pressed. A text colour and `shadowOutset` have no
    /// mirror, and a hidden style hides the node while it is pressed.
    pub fn pressed_cells(&self) -> Vec<Cell> {
        if self.hidden {
            return vec![Cell::new(prop("activeHidden"), Value::Bool(true))];
        }
        self.cells()
            .into_iter()
            .filter_map(|c| {
                let name = c.prop.name()?;
                let mut chars = name.chars();
                let first = chars.next()?.to_ascii_uppercase();
                let mirror = PropId::from_name(&format!("active{first}{}", chars.as_str()))?;
                Some(Cell::new(mirror, c.value))
            })
            .collect()
    }
}

/// How a style in a state moves in and out. `None` for both changes at
/// once, and the guest's own motion stays on a button.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub press: Option<Ease>,
    pub release: Option<Ease>,
    /// The properties the transitions move. The others change at once.
    pub eases: Eases,
    /// The surface's look outside the state, where a rule sets it.
    pub rest: EasedRest,
}

/// Which of a style's properties a transition moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Eases {
    pub background: bool,
    pub border: bool,
    pub radius: bool,
    pub opacity: bool,
    pub color: bool,
}

impl Style {
    /// The colour a fill eases to: a gradient's first.
    fn fill_color(&self) -> Option<u32> {
        self.background.map(|f| match f {
            Fill::Solid(c) | Fill::Linear { from: c, .. } => c,
        })
    }

    /// The style split into what `motion` eases, as an [`Eased`] look, and
    /// what changes at once.
    fn eased(&self, by: EasedBy, motion: &Motion) -> (Option<Eased>, Style) {
        let (Some(press), Some(release)) = (
            motion.press.or(motion.release),
            motion.release.or(motion.press),
        ) else {
            return (None, *self);
        };
        if self.hidden {
            return (None, *self);
        }
        let eases = motion.eases;
        let mut at_once = *self;
        let mut e = Eased {
            by,
            background: None,
            border: None,
            radius: None,
            opacity: None,
            color: None,
            rest: motion.rest,
            press,
            release,
        };
        if eases.background && self.background.is_some() {
            e.background = self.fill_color();
            at_once.background = None;
        }
        if eases.border
            && let Some((width, c)) = self.border
        {
            e.border = Some(c);
            // The width still changes at once, under the eased colour.
            at_once.border = Some((width, motion.rest.border.unwrap_or(c)));
        }
        if eases.radius && self.radius.is_some() {
            e.radius = self.radius;
            at_once.radius = None;
        }
        if eases.opacity && self.opacity.is_some() {
            e.opacity = self.opacity;
            at_once.opacity = None;
        }
        if eases.color && self.color.is_some() {
            e.color = self.color;
            at_once.color = None;
        }
        (e.moves().then_some(e), at_once)
    }
}

/// The rules that draw `style` in `state` on the guest's nodes `select`
/// finds (see [`State`]), moving in and out as `motion` says. Empty for a
/// style that sets nothing a state draws.
///
/// A selected style eases on the surface's nodes inside a row the guest
/// marks `accessibilitySelected` either way, and on those rows. A pressed
/// one eases on a `press_look` button through the button's own worklet, and
/// on another pressable node through one of rekindle's. A text's colour
/// eases on a text node, and changes at once on the text under another.
pub fn state_rules(select: Selector, state: State, style: &Style, motion: Motion) -> Vec<RowRule> {
    match state {
        State::Selected => selected_rules(select, style, &motion),
        State::Pressed => pressed_rules(select, style, &motion),
    }
}

/// [`state_rules`] for [`State::Selected`].
fn selected_rules(select: Selector, style: &Style, motion: &Motion) -> Vec<RowRule> {
    let in_surface = Selector::Any(vec![select.clone(), select.clone().within()]);
    let selected = Selector::Cell {
        prop: prop("accessibilitySelected"),
        value: Value::Bool(true),
    };
    let target = Selector::Any(vec![
        Selector::All(vec![selected.clone(), in_surface.clone()]),
        Selector::All(vec![selected.within(), select.clone()]),
    ]);
    let (eased, at_once) = style.eased(EasedBy::Selected, motion);
    let Some(eased) = eased else {
        return rules(target, style);
    };
    // A node with a worklet of the guest's keeps it, and changes at once.
    let worklet = Selector::HasCell(prop("worklet"));
    let plain = Selector::Not(Box::new(worklet.clone()));
    let marked = Selector::HasCell(prop("accessibilitySelected"));
    let mut out = vec![RowRule {
        select: Selector::All(vec![
            Selector::Any(vec![
                Selector::All(vec![marked.clone(), in_surface]),
                Selector::All(vec![marked.within(), select]),
            ]),
            plain.clone(),
        ]),
        action: RowAction::Eased(eased),
    }];
    let eased_target = Selector::All(vec![target.clone(), plain]);
    // The text inside a row the state changes at once: its colour eases on
    // a text node the rule selects.
    if let Some(c) = eased.color {
        out.push(RowRule {
            select: Selector::All(vec![
                Selector::Kind(ElementKind::TEXT),
                eased_target.clone().within(),
                Selector::Not(Box::new(eased_target.clone())),
            ]),
            action: RowAction::Cells(vec![Cell::new(prop("color"), Value::color(c))]),
        });
    }
    out.extend(rules(eased_target, &at_once));
    out.extend(rules(Selector::All(vec![target, worklet]), style));
    out
}

/// [`state_rules`] for [`State::Pressed`].
fn pressed_rules(select: Selector, style: &Style, motion: &Motion) -> Vec<RowRule> {
    let in_surface = Selector::Any(vec![select.clone(), select.within()]);
    let pressable = Selector::Any(vec![
        Selector::HasCell(prop("activeBackground")),
        Selector::cell(prop("role"), "button"),
    ]);
    let worklet = Selector::HasCell(prop("worklet"));
    let (eased, at_once) = style.eased(EasedBy::Pressed, motion);
    let mut out = Vec::new();
    let cells = at_once.pressed_cells();
    if !cells.is_empty() {
        out.push(RowRule {
            select: Selector::All(vec![pressable.clone(), in_surface.clone()]),
            action: RowAction::Cells(cells),
        });
    }
    if let Some(eased) = eased {
        // A button keeps the `active` cells of what its own worklet eases.
        let own = Style {
            background: eased.background.and(style.background),
            border: eased.border.and(style.border),
            radius: eased.radius,
            opacity: eased.opacity,
            ..Style::default()
        };
        let cells = own.pressed_cells();
        if !cells.is_empty() {
            out.push(RowRule {
                select: Selector::All(vec![pressable.clone(), worklet.clone(), in_surface.clone()]),
                action: RowAction::Cells(cells),
            });
        }
        out.push(RowRule {
            select: Selector::All(vec![
                pressable,
                Selector::Not(Box::new(worklet.clone())),
                in_surface.clone(),
            ]),
            action: RowAction::Eased(eased),
        });
    }
    let pressed = Pressed {
        background: style.fill_color(),
        border: style.border.map(|(_, c)| c),
        opacity: style.opacity,
        // Without a transition of the theme's the radius is the `active`
        // cells', which change at once.
        radius: eased.and_then(|e| e.radius),
        radius_rest: eased.and_then(|e| e.radius.and(e.rest.radius)),
        press: motion.press,
        release: motion.release,
    };
    if !style.hidden && pressed.draws() {
        out.push(RowRule {
            select: Selector::All(vec![worklet, in_surface]),
            action: RowAction::Pressed(pressed),
        });
    }
    out
}

/// The room a hidden node took beside its siblings, for
/// [`RowAction::CloseGap`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gap {
    pub(crate) width: Option<f32>,
    pub(crate) height: Option<f32>,
    /// The size is in the node's own cells, not measured by a child.
    pub(crate) own: bool,
}

/// A sibling's `margin` with the edges that kept clear of the hidden node
/// at 0, or `None` when no edge did. `after` is whether the sibling comes
/// after the hidden node among its parent's children.
pub(crate) fn closed_margin(
    gap: Gap,
    after: bool,
    absolute: bool,
    margin: [f32; 4],
) -> Option<[f32; 4]> {
    if !(gap.own || absolute && after) {
        return None;
    }
    let (across, down) = if after { (0, 1) } else { (2, 3) };
    let mut out = margin;
    let mut closed = false;
    for (edge, size) in [(across, gap.width), (down, gap.height)] {
        if size.is_some_and(|s| s > 0.0 && (out[edge] - s).abs() < 0.5) {
            out[edge] = 0.0;
            closed = true;
        }
    }
    closed.then_some(out)
}

/// The rules that draw `style` on the guest's nodes `select` finds: drop
/// them when hidden, else place them among their siblings, write the
/// style's cells, and the text colour on the text under them too. Empty
/// for a style that sets nothing.
///
/// A hidden node's siblings close the room they kept clear of it. The
/// guest lays a panel out over its parent and moves it clear of the node
/// beside it with a margin: the phones' channel list is 72 px in from the
/// left, the server rail's width, and would leave that strip blank with
/// the rail gone. Only a margin edge that faces the hidden node and equals
/// its `width` or `height` becomes 0: the left or top edge of a sibling
/// after it, the right or bottom edge of one before it. Other margins stay.
///
/// The engine has no layout, so the size comes from cells. A hidden node
/// without a number in its own `width` or `height` is measured by the
/// only child under it that has one, and then only an `absolute` sibling
/// after it loses its left or top edge. A node sized by flex or by its
/// content closes no gap.
pub fn rules(select: Selector, style: &Style) -> Vec<RowRule> {
    if style.hidden {
        return vec![
            RowRule {
                select: select.clone(),
                action: RowAction::Drop,
            },
            RowRule {
                select,
                action: RowAction::CloseGap,
            },
        ];
    }
    let mut out = Vec::new();
    if let Some(n) = style.order {
        out.push(RowRule {
            select: select.clone(),
            action: RowAction::Order(n),
        });
    }
    if let Some(c) = style.color {
        out.push(RowRule {
            select: Selector::All(vec![
                Selector::Kind(ElementKind::TEXT),
                Selector::Within(Box::new(select.clone())),
            ]),
            action: RowAction::Cells(vec![Cell::new(prop("color"), Value::color(c))]),
        });
    }
    if style.width.is_some() && !style.hidden {
        out.push(RowRule {
            select: Selector::All(vec![
                select.clone(),
                Selector::HasCell(prop("flex")),
                Selector::ChildOf(Box::new(Selector::cell(prop("direction"), "row"))),
            ]),
            action: RowAction::Cells(vec![Cell::new(prop("flex"), num(0.0))]),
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

/// A gradient over the client's own nodes: `colors` spread evenly, along
/// `angle` (CSS degrees) or, when `radial`, from the centre out.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    pub colors: Vec<u32>,
    pub angle: f32,
    pub radial: bool,
}

/// A layer the size of `under`'s node, put after its last child so it
/// draws over them, holding `overlay`'s gradient. It takes no touches
/// (`pointerEvents` `none`). Its id is `root`.
pub fn overlay(under: Selector, root: NodeId, overlay: &Overlay) -> Mount {
    let n = overlay.colors.len().max(2);
    let positions = (0..overlay.colors.len())
        .map(|i| num(i as f32 / (n - 1) as f32))
        .collect();
    let mut fields = vec![
        (
            "colors",
            Value::Array(overlay.colors.iter().map(|c| Value::color(*c)).collect()),
        ),
        ("positions", Value::Array(positions)),
    ];
    if overlay.radial {
        fields.push(("radial", Value::Bool(true)));
    } else {
        fields.insert(0, ("angle", num(overlay.angle)));
    }
    Mount {
        under,
        after: None,
        before: None,
        root,
        nodes: vec![MountNode {
            id: root,
            kind: ElementKind::VIEW,
            cells: vec![
                Cell::new(prop("absolute"), Value::Bool(true)),
                Cell::new(prop("width"), Value::Str("fill".into())),
                Cell::new(prop("height"), Value::Str("fill".into())),
                Cell::new(prop("pointerEvents"), Value::Str("none".into())),
                Cell::new(prop("backgroundGradient"), record(&fields)),
            ],
            children: Vec::new(),
            on_press: None,
        }],
    }
}

/// A layer the size of its parent, which `extra` adds cells to.
fn layer(id: NodeId, kind: ElementKind, mut extra: Vec<Cell>, children: Vec<NodeId>) -> MountNode {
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
}

/// Any child: before it, the first one.
fn any_child() -> Selector {
    Selector::Not(Box::new(Selector::Kind(ElementKind::new("-"))))
}

/// A theme's picture as a [`backdrop`] or a [`glass`] draws it: an image
/// from `uri` (any URI the platform's image loader takes, a `data:` URI
/// too), scaled by `fit`, at `opacity`, under black at `dim` (both 0 to
/// 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub uri: String,
    pub fit: String,
    pub opacity: f32,
    pub dim: f32,
}

impl Picture {
    /// The image and the black over it, as two layers `root` and the id
    /// after it.
    fn layers(&self, root: NodeId) -> [MountNode; 2] {
        let dim = (self.dim.clamp(0.0, 1.0) * 255.0).round() as u32;
        [
            layer(
                root,
                ElementKind::IMAGE,
                vec![
                    Cell::new(prop("uri"), Value::Str(self.uri.clone())),
                    Cell::new(prop("scale"), Value::Str(self.fit.clone())),
                    Cell::new(prop("opacity"), num(self.opacity.clamp(0.0, 1.0))),
                ],
                Vec::new(),
            ),
            layer(
                root + 1,
                ElementKind::VIEW,
                vec![Cell::new(prop("background"), Value::color(dim << 24))],
                Vec::new(),
            ),
        ]
    }
}

/// A picture behind the client's own nodes: a layer the size of `under`'s
/// node, put before its first child, holding `picture`. The ids are `root`
/// and the two after it. The guest's surfaces over it need translucent
/// fills for it to show. A `tag` is the layer's fill, which the picture
/// covers, so a platform's own drawing can find the layer by it.
pub fn backdrop(under: Selector, root: NodeId, picture: &Picture, tag: Option<u32>) -> Mount {
    let fill = tag
        .map(|t| vec![Cell::new(prop("background"), Value::color(t))])
        .unwrap_or_default();
    let [image, dim] = picture.layers(root + 1);
    Mount {
        under,
        after: None,
        before: Some(any_child()),
        root,
        nodes: vec![
            layer(root, ElementKind::VIEW, fill, vec![root + 1, root + 2]),
            image,
            dim,
        ],
    }
}

/// Where a [`Glass`]'s copy of the picture sits: the glass's place on the
/// picture's layer, and the layer's size, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What a [`glass`] holds on a platform that blurs a view's own content
/// and not what is behind it: a copy of the [`backdrop`]'s picture, placed
/// where it lines up with the picture under the surface and blurred by
/// `blur` logical pixels, the guest's `contentBlur` at twice that. It shows
/// once it is `placed`. The copy covers the surface's own fill, so `veil`,
/// that fill, is drawn again over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Glass {
    pub picture: Picture,
    pub blur: f32,
    pub placed: Option<Placed>,
    pub veil: Option<u32>,
}

/// Frosted glass at the back of the surface `under` finds: a layer the
/// size of its node, put before its first child, that takes no touches and
/// that screen readers skip. Its fill is `tag`, a colour of alpha 1 the
/// platform's own drawing finds the layer by, to put its blur there. With
/// `copy`, it holds a copy of the picture, clipped to the layer. The ids
/// are `root` and the four after it.
pub fn glass(under: Selector, root: NodeId, tag: u32, copy: Option<&Glass>) -> Mount {
    let mut nodes = vec![layer(
        root,
        ElementKind::VIEW,
        vec![
            Cell::new(prop("pointerEvents"), Value::Str("none".into())),
            Cell::new(prop("accessibilityHidden"), Value::Bool(true)),
            Cell::new(prop("clip"), Value::Bool(true)),
            Cell::new(prop("background"), Value::color(tag)),
        ],
        Vec::new(),
    )];
    if let Some(copy) = copy {
        nodes[0].children.push(root + 1);
        let p = copy.placed.unwrap_or_default();
        let size = |v: f32| {
            if copy.placed.is_some() {
                num(v)
            } else {
                Value::Str("fill".into())
            }
        };
        let [image, dim] = copy.picture.layers(root + 2);
        nodes.push(MountNode {
            id: root + 1,
            kind: ElementKind::VIEW,
            cells: vec![
                Cell::new(prop("absolute"), Value::Bool(true)),
                Cell::new(prop("width"), size(p.width)),
                Cell::new(prop("height"), size(p.height)),
                Cell::new(prop("translateX"), num(-p.x)),
                Cell::new(prop("translateY"), num(-p.y)),
                Cell::new(prop("contentBlur"), num(copy.blur * 2.0)),
                Cell::new(
                    prop("opacity"),
                    num(if copy.placed.is_some() { 1.0 } else { 0.0 }),
                ),
            ],
            children: vec![root + 2, root + 3],
            on_press: None,
        });
        nodes.push(image);
        nodes.push(dim);
        if let Some(veil) = copy.veil {
            nodes[0].children.push(root + 4);
            nodes.push(layer(
                root + 4,
                ElementKind::VIEW,
                vec![Cell::new(prop("background"), Value::color(veil))],
                Vec::new(),
            ));
        }
    }
    Mount {
        under,
        after: None,
        before: Some(any_child()),
        root,
        nodes,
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
            width: None,
            order: None,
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
        let picture = Picture {
            uri: "data:image/png;base64,AA".into(),
            fit: "cover".into(),
            opacity: 1.0,
            dim: 0.35,
        };
        let m = backdrop(
            Selector::Label("x".into()),
            crate::RESERVED + 0x10,
            &picture,
            None,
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
    fn a_glass_shows_its_copy_once_placed() {
        let picture = Picture {
            uri: "data:image/png;base64,AA".into(),
            fit: "cover".into(),
            opacity: 1.0,
            dim: 0.1,
        };
        let mut copy = Glass {
            picture,
            blur: 14.0,
            placed: None,
            veil: None,
        };
        let at = crate::RESERVED + 0x40;
        let bare = glass(Selector::Label("x".into()), at, 0x0152_4b01, None);
        assert_eq!(bare.nodes.len(), 1);
        assert!(
            bare.nodes[0]
                .cells
                .contains(&Cell::new(prop("background"), Value::color(0x0152_4b01)))
        );
        let cell = |m: &Mount, name: &str| {
            m.nodes[1]
                .cells
                .iter()
                .find(|c| c.prop == prop(name))
                .map(|c| c.value.clone())
        };
        let waiting = glass(Selector::Label("x".into()), at, 0x0152_4b01, Some(&copy));
        assert_eq!(cell(&waiting, "opacity"), Some(num(0.0)));
        assert_eq!(cell(&waiting, "contentBlur"), Some(num(28.0)));
        copy.placed = Some(Placed {
            x: 72.0,
            y: 40.0,
            width: 390.0,
            height: 844.0,
        });
        let placed = glass(Selector::Label("x".into()), at, 0x0152_4b01, Some(&copy));
        crate::Work {
            mounts: vec![placed.clone()],
            ..crate::Work::default()
        }
        .check()
        .unwrap();
        assert_eq!(placed.nodes.len(), 4);
        assert_eq!(cell(&placed, "translateX"), Some(num(-72.0)));
        assert_eq!(cell(&placed, "width"), Some(num(390.0)));
        assert_eq!(cell(&placed, "opacity"), Some(num(1.0)));
        // The surface's fill, drawn again over the copy.
        copy.veil = Some(0x660f_0f1a);
        let veiled = glass(Selector::Label("x".into()), at, 0x0152_4b01, Some(&copy));
        assert_eq!(veiled.nodes[0].children, [at + 1, at + 4]);
        assert_eq!(
            veiled.nodes[4].cells.last().unwrap().value,
            Value::color(0x660f_0f1a)
        );
    }

    #[test]
    fn a_pressed_style_is_the_active_mirror_and_the_press_look() {
        let style = Style {
            background: Some(Fill::Solid(0xff8a_6dff)),
            border: Some((1.0, 0xff00_ff00)),
            shadow: Some(Shadow {
                x: 0.0,
                y: 2.0,
                blur: 4.0,
                color: 0x8000_0000,
            }),
            color: Some(0xffff_ffff),
            ..Style::default()
        };
        assert_eq!(
            names(&style.pressed_cells()),
            [
                "activeBackground",
                "activeBackgroundGradient",
                "activeBorderColor",
                "activeBorderWidth",
                "activeShadow"
            ]
        );
        let rules = state_rules(
            Selector::Label("x".into()),
            State::Pressed,
            &style,
            Motion::default(),
        );
        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules[1].action,
            RowAction::Pressed(Pressed {
                background: Some(0xff8a_6dff),
                border: Some(0xff00_ff00),
                ..Pressed::default()
            })
        );
    }

    #[test]
    fn an_overlay_is_a_gradient_that_takes_no_touches() {
        let m = overlay(
            Selector::Label("x".into()),
            crate::RESERVED + 0x20,
            &Overlay {
                colors: vec![0x268a_6dff, 0],
                angle: 0.0,
                radial: true,
            },
        );
        let work = crate::Work {
            mounts: vec![m.clone()],
            ..crate::Work::default()
        };
        work.check().unwrap();
        assert_eq!(m.before, None);
        let cells = &m.nodes[0].cells;
        assert!(cells.contains(&Cell::new(prop("pointerEvents"), Value::Str("none".into()))));
        let Value::Object(g) = &cells[4].value else {
            panic!("a gradient is a record")
        };
        assert_eq!(g[2], (prop("radial"), Value::Bool(true)));
        assert_eq!(g[1].1, Value::Array(vec![num(0.0), num(1.0)]));
    }

    #[test]
    fn hidden_drops_and_empty_makes_no_rule() {
        let sel = Selector::Label("x".into());
        let hidden = Style {
            hidden: true,
            opacity: Some(0.5),
            ..Style::default()
        };
        let dropped = rules(sel.clone(), &hidden);
        assert_eq!(dropped[0].action, RowAction::Drop);
        assert_eq!(dropped[1].action, RowAction::CloseGap);
        assert!(rules(sel.clone(), &Style::default()).is_empty());
        let coloured = Style {
            color: Some(0xffff_0000),
            ..Style::default()
        };
        // The text under the node, then the node.
        assert_eq!(rules(sel, &coloured).len(), 2);
    }

    #[test]
    fn a_hidden_nodes_sibling_loses_only_the_margin_that_kept_clear_of_it() {
        // The phones' server rail, 72 wide, and the channel list laid over
        // the home screen after it.
        let rail = Gap {
            width: Some(72.0),
            height: None,
            own: true,
        };
        assert_eq!(
            closed_margin(rail, true, true, [72.0, 0.0, 0.0, 0.0]),
            Some([0.0; 4])
        );
        // Ordinary spacing stays: an 8 px margin, and a 72 px margin on
        // the edge away from the rail.
        assert_eq!(closed_margin(rail, true, false, [8.0; 4]), None);
        assert_eq!(
            closed_margin(rail, true, true, [8.0, 72.0, 72.0, 8.0]),
            None
        );
        assert_eq!(
            closed_margin(rail, false, false, [8.0, 0.0, 72.0, 0.0]),
            Some([8.0, 0.0, 0.0, 0.0])
        );
        // Measured by a child: only an absolute sibling after the node.
        let measured = Gap { own: false, ..rail };
        assert_eq!(
            closed_margin(measured, true, false, [72.0, 0.0, 0.0, 0.0]),
            None
        );
        assert_eq!(
            closed_margin(measured, false, true, [0.0, 0.0, 72.0, 0.0]),
            None
        );
        assert_eq!(
            closed_margin(measured, true, true, [72.0, 8.0, 0.0, 0.0]),
            Some([0.0, 8.0, 0.0, 0.0])
        );
    }
}
