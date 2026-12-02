//! A look: the cells each part of rekindle's rows gets on a client that is
//! split across a wire, read from the rows the client's guest builds.
//!
//! The wire hosts mount rows with these cells as they are (`rows`). A
//! client drawn in-process has no cells to write, and reads the numbers
//! and colours of the same look with [`Look::number`], [`Look::colour`]
//! and [`Look::edges`], so its rows can't drift from the phones'.

use std::collections::BTreeMap;

use rekindle_wire::{PropId, Value};
use rekindle_wire_inject::{Cell, Selector};
use serde::Deserialize;

/// The cells each part of a row gets, and where the menu, pages and
/// modals go. Read from the client's own rows, so a mount looks like them.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// The node the menu is mounted under.
    pub under: Selector,
    /// The child of that node the menu goes before, if not last.
    #[serde(default)]
    pub before: Option<Selector>,
    /// The child of that node the menu goes after, if `before` finds none.
    #[serde(default)]
    pub after: Option<Selector>,
    /// The node a page or modal is mounted under: one whose children are
    /// drawn over each other, so the last is on top. Without one, pages and
    /// modals aren't shown.
    #[serde(default)]
    pub modal_under: Option<Selector>,
    /// The node a page is mounted under instead, when the client shows its
    /// settings screen in a layer of its own that `modal_under` is behind,
    /// as iOS shows a sheet. Pages open from the settings screen.
    #[serde(default)]
    pub page_under: Option<Selector>,
    /// A group's header with the group under it.
    pub section: Vec<Cell>,
    /// A group's header text.
    pub header: Vec<Cell>,
    /// A group of rows.
    pub group: Vec<Cell>,
    /// A row, and what its group's first and last rows add.
    pub row: Vec<Cell>,
    /// The binding's part that is a held row's colour, on a client whose
    /// rows take another in its light themes. Without one it is the row's
    /// own in every theme.
    #[serde(default)]
    pub row_pressed: Option<String>,
    #[serde(default)]
    pub first: Vec<Cell>,
    #[serde(default)]
    pub last: Vec<Cell>,
    /// The row's content: icon, the title column and what ends the row.
    pub inner: Vec<Cell>,
    pub icon: Vec<Cell>,
    pub column: Vec<Cell>,
    pub title: Vec<Cell>,
    pub subtitle: Vec<Cell>,
    /// A text field under the title. Without these it takes the title's
    /// cells, and its placeholder the subtitle's colour.
    #[serde(default)]
    pub input: Vec<Cell>,
    pub chevron_box: Vec<Cell>,
    pub chevron: Vec<Cell>,
    /// A switch: its box, its track and thumb, and what each adds when on
    /// and when off.
    pub switch_box: Vec<Cell>,
    pub track: Vec<Cell>,
    pub track_on: Vec<Cell>,
    pub track_off: Vec<Cell>,
    /// What a track adds when a press on it does something of its own.
    #[serde(default)]
    pub track_press: Vec<Cell>,
    pub thumb: Vec<Cell>,
    pub thumb_on: Vec<Cell>,
    pub thumb_off: Vec<Cell>,
    /// Between two rows: a box holding a rule.
    pub divider: Vec<Cell>,
    pub rule: Vec<Cell>,
    /// A modal: the layer over the screen, which lays the card out, and the
    /// card on it.
    #[serde(default)]
    pub scrim: Vec<Cell>,
    #[serde(default)]
    pub card: Vec<Cell>,
    /// A plugin's popout: the cells of the guest's own `sheet`, as its
    /// message actions sheet has them. Without these they're made from the
    /// card's fill, the rule's colour and the scrim's.
    #[serde(default)]
    pub sheet: Vec<Cell>,
    /// A page: the layer over the screen, its bar, the bar's back button
    /// and its icon, the title, the scroll and the column in it.
    #[serde(default)]
    pub page: Vec<Cell>,
    #[serde(default)]
    pub page_bar: Vec<Cell>,
    #[serde(default)]
    pub page_back: Vec<Cell>,
    #[serde(default)]
    pub page_back_icon: Vec<Cell>,
    #[serde(default)]
    pub page_title: Vec<Cell>,
    #[serde(default)]
    pub page_scroll: Vec<Cell>,
    #[serde(default)]
    pub page_content: Vec<Cell>,
    /// The toasts: the layer over the screen that lays them out, takes no
    /// press and lets one through to the screen, a toast's card, its text,
    /// and the bar at its start, by style (`info`, `success`, `warning`,
    /// `error`). Without a layer, toasts aren't shown.
    #[serde(default)]
    pub toast_layer: Vec<Cell>,
    #[serde(default)]
    pub toast: Vec<Cell>,
    #[serde(default)]
    pub toast_text: Vec<Cell>,
    #[serde(default)]
    pub toast_bar: BTreeMap<String, Vec<Cell>>,
    /// The cells a toast's card has in the client's light themes and in its
    /// dark ones, over its cells of the same prop, where the client's own
    /// toast differs between them: its shadow is softer and wider in a
    /// light theme.
    #[serde(default)]
    pub toast_light: Vec<Cell>,
    #[serde(default)]
    pub toast_dark: Vec<Cell>,
    /// The `uri` of each row's icon, by the row's key: the key itself, then
    /// `<verb>:*` for a key `<verb>:<id>`. In the menu, `*` is the icon of a
    /// row with neither. A row with none has no icon.
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
}

impl Look {
    pub fn from_json(json: &str) -> anyhow::Result<Look> {
        let mut look: Look = serde_json::from_str(json)?;
        // The guest paints its switch over its cells from its worklet's own
        // values, which no recolour reaches. The fill of one that is on is
        // the exception: it shows the theme's accent.
        let switch = [
            &mut look.thumb,
            &mut look.thumb_on,
            &mut look.thumb_off,
            &mut look.track_off,
            &mut look.track_on,
        ];
        for c in switch.into_iter().flatten() {
            c.fixed = true;
        }
        for c in &mut look.track_on {
            c.fixed = c.prop.name() != Some("background");
        }
        // A toast's edge is what raises it over a sheet of its own fill, so
        // it stays the client's when a theme sets the borders'.
        for c in &mut look.toast {
            c.fixed = c.prop.name() == Some("borderColor");
        }
        Ok(look)
    }

    /// The look in another of the client's themes. `color` gives a token's
    /// colour there, `0xAARRGGBB`, and a part whose token it has none for
    /// keeps the colour it was read with. In the theme the look was read
    /// in, every part with a token does.
    #[must_use]
    pub fn painted(&self, color: impl Fn(&str) -> Option<u32>) -> Look {
        let mut look = self.clone();
        for (cells, prop, token) in look.parts() {
            paint(cells, prop, color(token));
        }
        paint(&mut look.scrim, "background", color("scrim"));
        if let Some(part) = &look.row_pressed {
            paint(&mut look.row, "activeBackground", color(part));
        }
        let off = &mut look.track_off;
        paint(off, "background", color("switch-off-track"));
        paint(off, "borderColor", color("switch-off-border"));
        paint(&mut look.thumb_off, "background", color("switch-off-thumb"));
        paint(&mut look.toast, "borderColor", color("toast-border"));
        look
    }

    /// The look in one of the client's light themes, or one of its dark
    /// ones.
    #[must_use]
    pub fn in_mode(&self, dark: bool) -> Look {
        let mut look = self.clone();
        let over = if dark {
            &look.toast_dark
        } else {
            &look.toast_light
        };
        for o in over.clone() {
            match look.toast.iter_mut().rev().find(|c| c.prop == o.prop) {
                Some(c) => c.value = o.value,
                None => look.toast.push(o),
            }
        }
        look
    }

    /// The cells that hold a token's colour, with the prop and the token.
    fn parts(&mut self) -> [(&mut Vec<Cell>, &'static str, &'static str); 13] {
        [
            (&mut self.title, "color", "text-strong"),
            (&mut self.icon, "tint", "text-strong"),
            (&mut self.page_title, "color", "text-strong"),
            (&mut self.toast_text, "color", "text-strong"),
            (&mut self.header, "color", "text-subtle"),
            (&mut self.subtitle, "color", "text-subtle"),
            (&mut self.chevron, "tint", "text-subtle"),
            (&mut self.page_back_icon, "tint", "text-subtle"),
            (&mut self.rule, "background", "border-subtle"),
            (&mut self.track_on, "borderColor", "border-subtle"),
            (&mut self.card, "background", "background-surface-high"),
            (&mut self.page, "background", "background-surface-high"),
            (&mut self.toast, "background", "background-surface-highest"),
        ]
    }
}

/// Set the colour `cells` give `prop`, if they give it one.
fn paint(cells: &mut [Cell], prop: &str, color: Option<u32>) {
    let (Some(id), Some(color)) = (PropId::from_name(prop), color) else {
        return;
    };
    if let Some(cell) = cells.iter_mut().rev().find(|c| c.prop == id) {
        cell.value = Value::color(color);
    }
}

/// The value `cells` give `prop`, the last one if more than one does.
fn value<'a>(cells: &'a [Cell], prop: &str) -> Option<&'a Value> {
    let id = PropId::from_name(prop)?;
    cells.iter().rev().find(|c| c.prop == id).map(|c| &c.value)
}

impl Look {
    /// The number `cells` give `prop`, an `f64` or an integer cell.
    #[must_use]
    pub fn number(cells: &[Cell], prop: &str) -> Option<f32> {
        match value(cells, prop)? {
            Value::F64(v) => Some(*v as f32),
            v => v.as_int().map(|v| v as f32),
        }
    }

    /// The colour `cells` give `prop`, `0xAARRGGBB`.
    #[must_use]
    pub fn colour(cells: &[Cell], prop: &str) -> Option<u32> {
        value(cells, prop)?.as_color()
    }

    /// The edge insets `cells` give `prop` (`padding`, `margin`): left,
    /// top, right and bottom, as the wire orders them.
    #[must_use]
    pub fn edges(cells: &[Cell], prop: &str) -> Option<[f32; 4]> {
        match value(cells, prop)? {
            Value::Quad(q) => Some(*q),
            _ => None,
        }
    }

    /// The string `cells` give `prop`, such as an image's `uri`.
    #[must_use]
    pub fn text<'a>(cells: &'a [Cell], prop: &str) -> Option<&'a str> {
        match value(cells, prop)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The `uri` of the icon of a row with this key: the key's own, then
    /// `<verb>:*` for a key `<verb>:<id>`, then `*` if `fallback` is set.
    #[must_use]
    pub fn icon(&self, key: &str, fallback: bool) -> Option<&str> {
        let icons = &self.icons;
        icons
            .get(key)
            .or_else(|| {
                let (verb, _) = key.split_once(':')?;
                icons.get(&format!("{verb}:*"))
            })
            .or_else(|| fallback.then(|| icons.get("*")).flatten())
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_keeps_its_colours_but_its_accent() {
        let look = crate::rows::test_look();
        assert!(look.thumb_on.iter().all(|c| c.fixed));
        assert!(look.track_off.iter().all(|c| c.fixed));
        assert!(look.track_on.iter().all(|c| !c.fixed), "its fill");
        assert!(look.section.iter().chain(&look.first).all(|c| !c.fixed));
    }

    #[test]
    fn a_held_row_takes_the_part_the_look_names() {
        let (mut look, _) = themed();
        let held = |t: &str| (t == "row-pressed").then_some(0x1f00_0000);
        let colour = |l: &Look| Look::colour(&l.row, "activeBackground");
        assert_eq!(colour(&look.painted(held)), colour(&look), "it names none");
        look.row_pressed = Some("row-pressed".into());
        assert_eq!(colour(&look.painted(held)), Some(0x1f00_0000));
        assert_eq!(colour(&look.painted(|_| None)), colour(&look));
    }

    #[test]
    fn a_scrim_takes_the_palettes_and_the_rest_stays() {
        let (mut look, [dark, _]) = themed();
        look.scrim = look.card.clone();
        let p = look.painted(|t| match t {
            "scrim" => Some(0xa300_0000),
            _ => dark.get(t).copied(),
        });
        assert_eq!(Look::colour(&p.scrim, "background"), Some(0xa300_0000));
        assert_eq!(format!("{:?}", p.toast), format!("{:?}", look.toast));
    }

    #[test]
    fn a_toasts_edge_is_the_palettes_and_no_themes() {
        let (look, [dark, _]) = themed();
        let p = look.painted(|t| match t {
            "toast-border" => Some(0x6697_979f),
            _ => dark.get(t).copied(),
        });
        assert_eq!(Look::colour(&p.toast, "borderColor"), Some(0x6697_979f));
        assert_eq!(Look::colour(&p.toast, "background"), Some(0xff2c_2d32));
        let read = crate::rows::test_look();
        let edge = |c: &&Cell| c.prop.name() == Some("borderColor");
        assert!(read.toast.iter().find(edge).unwrap().fixed);
        assert!(read.toast.iter().filter(|c| !edge(c)).all(|c| !c.fixed));
    }

    #[test]
    fn a_toasts_shadow_is_the_modes() {
        let shadow = |opacity: f64, radius: f64| {
            Value::Object(vec![
                (PropId::from_name("opacity").unwrap(), Value::F64(opacity)),
                (PropId::from_name("radius").unwrap(), Value::F64(radius)),
            ])
        };
        let prop = PropId::from_name("shadow").unwrap();
        let mut look = crate::rows::test_look();
        look.toast.push(Cell::new(prop, shadow(0.24, 24.0)));
        let of = |l: &Look| {
            l.toast
                .iter()
                .rev()
                .find(|c| c.prop == prop)
                .unwrap()
                .value
                .clone()
        };
        assert_eq!(of(&look.in_mode(false)), shadow(0.24, 24.0), "no modes");
        look.toast_light = vec![Cell::new(prop, shadow(0.12, 36.0))];
        look.toast_dark = vec![Cell::new(prop, shadow(0.24, 24.0))];
        assert_eq!(of(&look.in_mode(false)), shadow(0.12, 36.0));
        assert_eq!(of(&look.in_mode(false).in_mode(true)), shadow(0.24, 24.0));
        let n = look.toast.len();
        assert_eq!(look.in_mode(false).toast.len(), n, "replaced, not added");
    }

    #[test]
    fn a_looks_numbers_colours_and_edges_read_back() {
        let cells: Vec<Cell> = serde_json::from_str(
            r#"[{"prop": "fontSize", "value": {"f64": 12.0}},
                {"prop": "fontWeight", "value": {"i32": 500}},
                {"prop": "background", "value": {"rgba": "97979f14"}},
                {"prop": "padding", "value": {"quad": [56, 0, 0, 0]}}]"#,
        )
        .unwrap();
        assert_eq!(Look::number(&cells, "fontSize"), Some(12.0));
        assert_eq!(Look::number(&cells, "fontWeight"), Some(500.0));
        assert_eq!(Look::colour(&cells, "background"), Some(0x1497_979f));
        assert_eq!(Look::edges(&cells, "padding"), Some([56.0, 0.0, 0.0, 0.0]));
        assert_eq!(Look::number(&cells, "minHeight"), None);
        let uri: Vec<Cell> =
            serde_json::from_str(r#"[{"prop": "uri", "value": {"str": "res://back"}}]"#).unwrap();
        assert_eq!(Look::text(&uri, "uri"), Some("res://back"));
        assert_eq!(Look::text(&cells, "fontSize"), None);
    }

    /// A look with the colours of a client's dark theme, and the theme's
    /// tokens, then its light theme's.
    fn themed() -> (Look, [BTreeMap<&'static str, u32>; 2]) {
        let mut look = crate::rows::test_look();
        let cell =
            |prop: &str, c| vec![Cell::new(PropId::from_name(prop).unwrap(), Value::color(c))];
        look.title = cell("color", 0xfffb_fbfb);
        look.icon = cell("tint", 0xfffb_fbfb);
        look.page_title = cell("color", 0xfffb_fbfb);
        look.toast_text = cell("color", 0xfffb_fbfb);
        look.header = cell("color", 0xffab_acb2);
        look.subtitle = cell("color", 0xffab_acb2);
        look.chevron = cell("tint", 0xffab_acb2);
        look.page_back_icon = cell("tint", 0xffab_acb2);
        look.rule = cell("background", 0x1f97_979f);
        look.card = cell("background", 0xff24_2429);
        look.page = cell("background", 0xff24_2429);
        look.toast = [
            cell("background", 0xff2c_2d32),
            cell("borderColor", 0x3397_979f),
        ]
        .concat();
        look.row = [
            cell("background", 0x1497_979f),
            cell("activeBackground", 0x1f97_979f),
        ]
        .concat();
        let tokens = |strong, subtle, border, high, highest| {
            BTreeMap::from([
                ("text-strong", strong),
                ("text-subtle", subtle),
                ("border-subtle", border),
                ("background-surface-high", high),
                ("background-surface-highest", highest),
            ])
        };
        (
            look,
            [
                tokens(
                    0xfffb_fbfb,
                    0xffab_acb2,
                    0x1f97_979f,
                    0xff24_2429,
                    0xff2c_2d32,
                ),
                tokens(
                    0xff28_282d,
                    0xff59_5a63,
                    0x4797_979f,
                    0xffff_ffff,
                    0xffff_ffff,
                ),
            ],
        )
    }

    #[test]
    fn a_look_keeps_its_colours_in_its_own_theme() {
        let (look, [dark, _]) = themed();
        let painted = look.painted(|t| dark.get(t).copied());
        assert_eq!(format!("{painted:?}"), format!("{look:?}"));
        let painted = look.painted(|_| None);
        assert_eq!(format!("{painted:?}"), format!("{look:?}"));
    }

    #[test]
    fn a_look_takes_another_themes_colours() {
        let (look, [dark, light]) = themed();
        let p = look.painted(|t| light.get(t).copied());
        let colour = |cells: &[Cell], prop| Look::colour(cells, prop);
        assert_eq!(colour(&p.title, "color"), Some(0xff28_282d));
        assert_eq!(colour(&p.icon, "tint"), Some(0xff28_282d));
        assert_eq!(colour(&p.page_title, "color"), Some(0xff28_282d));
        assert_eq!(colour(&p.toast_text, "color"), Some(0xff28_282d));
        assert_eq!(colour(&p.header, "color"), Some(0xff59_5a63));
        assert_eq!(colour(&p.subtitle, "color"), Some(0xff59_5a63));
        assert_eq!(colour(&p.chevron, "tint"), Some(0xff59_5a63));
        assert_eq!(colour(&p.page_back_icon, "tint"), Some(0xff59_5a63));
        assert_eq!(colour(&p.rule, "background"), Some(0x4797_979f));
        assert_eq!(colour(&p.card, "background"), Some(0xffff_ffff));
        assert_eq!(colour(&p.page, "background"), Some(0xffff_ffff));
        assert_eq!(colour(&p.toast, "background"), Some(0xffff_ffff));
        assert_eq!(colour(&p.row, "background"), Some(0x1497_979f));
        assert_eq!(colour(&p.row, "activeBackground"), Some(0x1f97_979f));
        // And back.
        let back = p.painted(|t| dark.get(t).copied());
        assert_eq!(format!("{:?}", back.title), format!("{:?}", look.title));
        assert_eq!(format!("{:?}", back.rule), format!("{:?}", look.rule));
        assert_eq!(format!("{:?}", back.toast), format!("{:?}", look.toast));
    }

    #[test]
    fn a_rows_icon_is_its_keys_then_its_verbs_then_the_fallback() {
        let look = crate::rows::test_look();
        assert_eq!(look.icon("developer-mode", false), Some("res://warning"));
        assert_eq!(look.icon("open:x", false), Some("res://card"));
        assert_eq!(look.icon("b", false), None);
        assert_eq!(look.icon("b", true), Some("res://plugin"));
    }
}
