//! A theme's thumbnail: a small picture of the client drawn in the theme's
//! colours, for the theme catalog and a theme's page.
//!
//! [`Preview`] is the dozen colours the picture needs, read from a theme
//! ([`Preview::of_theme`]). The release channel carries one for each theme
//! it lists, so the catalog shows a theme before it is downloaded.
//! [`render`] draws one: the server rail, the channel list with a selected
//! row and the user panel, the chat with messages, an embed and the
//! composer, and the member list, at [`WIDTH`] by [`HEIGHT`] pixels.
//! [`png`] encodes it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::Color;
use crate::model::ThemeValue;
use crate::model::style::{Fill, Mode};
use crate::theme::{Layer, Theme};

/// The thumbnail's size in pixels. Shown at four times that.
pub const WIDTH: u32 = 64;
pub const HEIGHT: u32 = 40;

/// The colours of one mode of a theme's thumbnail, by role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    /// The server rail and the title bar.
    pub rail: Color,
    /// The channel and member lists.
    pub sidebar: Color,
    pub chat: Color,
    /// Embeds, popouts and modals.
    pub elevated: Color,
    pub composer: Color,
    pub user_area: Color,
    pub accent: Color,
    pub link: Color,
    pub text: Color,
    pub strong: Color,
    pub muted: Color,
    pub border: Color,
    /// A selected row.
    pub selected: Color,
    pub online: Color,
    /// Whether the member list is shown.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub members: bool,
}

fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_true(b: &bool) -> bool {
    *b
}

/// A theme's thumbnail colours: for the dark themes, and for the light
/// one when the theme has values of its own for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub dark: Palette,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Palette>,
}

impl Palette {
    /// The client's own look, before a theme: Discord's dark or light
    /// colours.
    pub fn client(mode: Mode) -> Palette {
        let c = |v: u32| Color::hex(v);
        let a = |v: u32, alpha: u8| Color {
            a: alpha,
            ..Color::hex(v)
        };
        match mode {
            Mode::Dark => Palette {
                rail: c(0x121214),
                sidebar: c(0x18181b),
                chat: c(0x1a1a1e),
                elevated: c(0x242429),
                composer: c(0x222327),
                user_area: c(0x202024),
                accent: c(0x5865f2),
                link: c(0x00a8fc),
                text: c(0xdbdee1),
                strong: c(0xf2f3f5),
                muted: c(0x949ba4),
                border: a(0xffffff, 0x14),
                selected: a(0xffffff, 0x1f),
                online: c(0x23a55a),
                members: true,
            },
            Mode::Light => Palette {
                rail: c(0xe3e5e8),
                sidebar: c(0xf2f3f5),
                chat: c(0xffffff),
                elevated: c(0xf2f3f5),
                composer: c(0xebedef),
                user_area: c(0xebedef),
                accent: c(0x5865f2),
                link: c(0x006ce7),
                text: c(0x313338),
                strong: c(0x060607),
                muted: c(0x5c5e66),
                border: a(0x000000, 0x1f),
                selected: a(0x000000, 0x14),
                online: c(0x23a55a),
                members: true,
            },
        }
    }

    /// `layer` in `mode`, over the client's own look: its tokens, then its
    /// style rules' backgrounds on the surfaces the picture shows.
    pub fn of(layer: &Layer, mode: Mode) -> Palette {
        let l = layer.for_mode(mode);
        let mut p = Palette::client(mode);
        let tok = |names: &[&str]| {
            names.iter().find_map(|n| match l.tokens.get(*n) {
                Some(ThemeValue::Color(c)) => Some(*c),
                _ => None,
            })
        };
        let put = |slot: &mut Color, names: &[&str]| {
            if let Some(c) = tok(names) {
                *slot = c;
            }
        };
        put(
            &mut p.rail,
            &["background-base-lowest", "app-frame-background"],
        );
        put(&mut p.sidebar, &["background-base-lower"]);
        put(&mut p.chat, &["chat-background", "background-base-low"]);
        put(
            &mut p.elevated,
            &[
                "background-surface-high",
                "embed-background",
                "modal-background",
            ],
        );
        put(
            &mut p.composer,
            &[
                "channeltextarea-background",
                "input-background-default",
                "background-surface-high",
            ],
        );
        put(
            &mut p.user_area,
            &["background-base-lowest", "app-frame-background"],
        );
        put(
            &mut p.accent,
            &["background-brand", "control-primary-background-default"],
        );
        put(&mut p.link, &["text-link"]);
        put(&mut p.text, &["text-default"]);
        put(&mut p.strong, &["text-strong", "text-default"]);
        put(&mut p.muted, &["text-muted", "channels-default"]);
        put(&mut p.border, &["border-subtle", "border-normal"]);
        put(
            &mut p.selected,
            &["interactive-background-selected", "background-mod-normal"],
        );
        put(&mut p.online, &["text-status-online", "status-online"]);
        for s in &l.surfaces {
            let (name, style) = s;
            let slot = match name.as_str() {
                "guild-list" => Some(&mut p.rail),
                "channel-list" | "member-list" => Some(&mut p.sidebar),
                "user-area" => Some(&mut p.user_area),
                _ => None,
            };
            if let (Some(slot), Some(bg)) = (slot, style.background) {
                *slot = bg;
            }
            if name == "member-list" && style.hidden {
                p.members = false;
            }
        }
        for r in l.styles.iter().filter(|r| r.select.state.is_none()) {
            let slot = match r.select.surface.as_str() {
                "guild-list" => Some(&mut p.rail),
                "channel-list" => Some(&mut p.sidebar),
                "user-area" => Some(&mut p.user_area),
                _ => None,
            };
            if let (Some(slot), Some(fill)) = (slot, r.props.background) {
                *slot = match fill {
                    Fill::Solid(c) => c,
                    f @ Fill::Linear { .. } => f.solid(),
                };
            }
            if r.select.surface == "member-list" && r.props.hidden {
                p.members = false;
            }
        }
        p
    }
}

impl Preview {
    /// A theme's thumbnail colours, with its default variant.
    pub fn of_theme(theme: &Theme) -> Preview {
        Preview::of_layer(&theme.resolved(None))
    }

    pub fn of_layer(layer: &Layer) -> Preview {
        let light = layer
            .modes
            .contains_key(&Mode::Light)
            .then(|| Palette::of(layer, Mode::Light));
        Preview {
            dark: Palette::of(layer, Mode::Dark),
            light,
        }
    }

    /// The palette for the client's `mode`.
    pub fn for_mode(&self, mode: Mode) -> &Palette {
        match (mode, &self.light) {
            (Mode::Light, Some(l)) => l,
            _ => &self.dark,
        }
    }
}

/// A picture: [`WIDTH`] by [`HEIGHT`], four bytes a pixel, row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    fn new(width: u32, height: u32) -> Image {
        Image {
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        }
    }

    /// `c` over the rectangle `[x0, x1) x [y0, y1)`, blended by its alpha.
    fn fill(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, c: Color) {
        for y in y0..y1.min(self.height) {
            for x in x0..x1.min(self.width) {
                let at = ((y * self.width + x) * 4) as usize;
                let px = &mut self.rgba[at..at + 4];
                let a = u32::from(c.a);
                let mix =
                    |d: u8, s: u8| ((u32::from(s) * a + u32::from(d) * (255 - a)) / 255) as u8;
                px[0] = mix(px[0], c.r);
                px[1] = mix(px[1], c.g);
                px[2] = mix(px[2], c.b);
                px[3] = 255;
            }
        }
    }

    /// The picture with each pixel a `k` by `k` square.
    pub fn scaled(&self, k: u32) -> Image {
        let mut out = Image::new(self.width * k, self.height * k);
        for y in 0..out.height {
            for x in 0..out.width {
                let from = (((y / k) * self.width + x / k) * 4) as usize;
                let to = ((y * out.width + x) * 4) as usize;
                out.rgba[to..to + 4].copy_from_slice(&self.rgba[from..from + 4]);
            }
        }
        out
    }

    /// The colour at `(x, y)`.
    pub fn at(&self, x: u32, y: u32) -> Color {
        let at = ((y * self.width + x) * 4) as usize;
        let p = &self.rgba[at..at + 4];
        Color {
            r: p[0],
            g: p[1],
            b: p[2],
            a: p[3],
        }
    }
}

/// Draw `p`.
pub fn render(p: &Palette) -> Image {
    let mut img = Image::new(WIDTH, HEIGHT);
    let (w, h) = (WIDTH, HEIGHT);
    let members_at = if p.members { 52 } else { w };
    // The window: rail and title bar.
    img.fill(0, 0, w, h, p.rail);
    // Servers: the home button in the accent, then three servers.
    for (i, y) in [4u32, 10, 15, 20].into_iter().enumerate() {
        let c = if i == 0 { p.accent } else { p.elevated };
        img.fill(1, y, 5, y + 4, c);
    }
    img.fill(1, 9, 5, 9 + 1, p.border);
    // The channel list, its header and rows, one selected.
    img.fill(6, 2, 20, h, p.sidebar);
    img.fill(7, 3, 15, 4, p.strong);
    img.fill(6, 5, 20, 6, p.border);
    for (i, (y, len)) in [
        (8u32, 8u32),
        (11, 10),
        (14, 7),
        (17, 9),
        (20, 6),
        (23, 8),
        (26, 9),
    ]
    .into_iter()
    .enumerate()
    {
        if i == 2 {
            img.fill(7, y - 1, 19, y + 2, p.selected);
            img.fill(8, y, 8 + len, y + 1, p.strong);
        } else {
            img.fill(8, y, 8 + len, y + 1, p.muted);
        }
    }
    // The user panel.
    img.fill(6, 34, 20, h, p.user_area);
    img.fill(7, 35, 10, 38, p.accent);
    img.fill(9, 37, 10, 38, p.online);
    img.fill(11, 35, 17, 36, p.strong);
    img.fill(11, 37, 15, 38, p.muted);
    // The chat: header, messages, an embed and the composer.
    img.fill(20, 2, members_at, h, p.chat);
    img.fill(22, 3, 30, 4, p.strong);
    img.fill(20, 5, members_at, 6, p.border);
    let msg = |img: &mut Image, y: u32, avatar: Color, lines: &[u32]| {
        img.fill(22, y, 25, y + 3, avatar);
        img.fill(27, y, 34, y + 1, p.strong);
        img.fill(35, y, 38, y + 1, p.muted);
        for (i, len) in lines.iter().enumerate() {
            let ly = y + 2 + 2 * i as u32;
            img.fill(27, ly, 27 + len, ly + 1, p.text);
        }
    };
    msg(&mut img, 8, p.accent, &[20, 14]);
    msg(&mut img, 15, p.online, &[17]);
    img.fill(37, 17, 45, 18, p.link);
    msg(&mut img, 21, p.link, &[12]);
    img.fill(27, 25, 46, 31, p.elevated);
    img.fill(27, 25, 28, 31, p.accent);
    img.fill(30, 26, 38, 27, p.strong);
    img.fill(30, 28, 43, 29, p.text);
    img.fill(22, 33, members_at.saturating_sub(2), 38, p.composer);
    img.fill(24, 35, 34, 36, p.muted);
    // The member list.
    if p.members {
        img.fill(52, 2, w, h, p.sidebar);
        img.fill(53, 4, 59, 5, p.muted);
        for y in [7u32, 11, 15, 19] {
            img.fill(53, y, 55, y + 2, p.elevated);
            img.fill(54, y + 1, 55, y + 2, p.online);
            img.fill(56, y, 62, y + 1, p.text);
        }
    }
    img
}

/// `img` as a PNG: RGBA, uncompressed.
pub fn png(img: &Image) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((img.width * 4 + 1) * img.height) as usize);
    for row in img.rgba.chunks_exact((img.width * 4) as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(0xffff).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push(u8::from(i + 1 == chunks.len()));
        let len = c.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(c);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&img.width.to_be_bytes());
    ihdr.extend_from_slice(&img.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, *b"IHDR", &ihdr);
    chunk(&mut out, *b"IDAT", &z);
    chunk(&mut out, *b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for b in bytes {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for x in bytes {
        a = (a + u32::from(*x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// The colours of a [`Palette`] by role, for a table.
pub fn roles(p: &Palette) -> BTreeMap<&'static str, Color> {
    BTreeMap::from([
        ("rail", p.rail),
        ("sidebar", p.sidebar),
        ("chat", p.chat),
        ("elevated", p.elevated),
        ("composer", p.composer),
        ("user-area", p.user_area),
        ("accent", p.accent),
        ("link", p.link),
        ("text", p.text),
        ("strong", p.strong),
        ("muted", p.muted),
        ("border", p.border),
        ("selected", p.selected),
        ("online", p.online),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_draws_its_colours_where_the_client_shows_them() {
        let (l, _) = crate::theme::parse_layer(
            r##"{"tokens": {"background-base-low": "#102030", "background-brand": "#ff0080", "background-base-lower": "#0a0a0a"},
                 "light": {"tokens": {"background-base-low": "#f0f0f0"}},
                 "styles": [{"select": "member-list", "hidden": true}]}"##,
        )
        .unwrap();
        let p = Preview::of_layer(&l);
        assert_eq!(p.dark.chat, Color::hex(0x102030));
        assert_eq!(p.light.as_ref().unwrap().chat, Color::hex(0xf0f0f0));
        assert!(!p.dark.members);
        let img = render(&p.dark);
        assert_eq!((img.width, img.height), (WIDTH, HEIGHT));
        // The home button, the chat behind the messages, the channel list.
        assert_eq!(img.at(2, 5), Color::hex(0xff0080));
        assert_eq!(img.at(50, 12), Color::hex(0x102030));
        assert_eq!(img.at(18, 30), Color::hex(0x0a0a0a));
        // The member list is hidden, so the chat reaches the edge.
        assert_eq!(img.at(60, 12), Color::hex(0x102030));
        // Unset colours are the client's.
        assert_eq!(p.dark.muted, Palette::client(Mode::Dark).muted);

        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json["dark"]["chat"], "#102030");
        assert_eq!(json["dark"]["members"], false);
        let back: Preview = serde_json::from_value(json).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn png_has_its_header_and_checksums() {
        let img = render(&Palette::client(Mode::Dark));
        let png = png(&img);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        assert!(png.ends_with(&[0xae, 0x42, 0x60, 0x82]));
        let big = img.scaled(3);
        assert_eq!((big.width, big.height), (WIDTH * 3, HEIGHT * 3));
        assert_eq!(big.at(7, 13), img.at(2, 4));
    }
}
