//! Style rules on named surfaces (theme format 2's `styles`), and what each
//! platform draws of them.
//!
//! A rule picks a surface from [`SURFACES`](super::SURFACES), optionally in
//! a [`State`], and sets up to six properties, and a [`Transition`] into
//! them. Each platform's host draws a property fully, approximately or not
//! at all ([`support`]). The runtime reduces every rule to what the running
//! platform draws ([`for_platform`]) before a backend sees it, so a backend
//! only draws what its table says.

use serde::{Deserialize, Serialize};

use super::Color;
use super::motion::{self, Transition};

/// A state of a surface a rule can apply in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Hover,
    Pressed,
    Selected,
    Focused,
}

impl State {
    pub const ALL: [State; 4] = [
        State::Hover,
        State::Pressed,
        State::Selected,
        State::Focused,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            State::Hover => "hover",
            State::Pressed => "pressed",
            State::Selected => "selected",
            State::Focused => "focused",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|st| st.as_str() == s)
    }
}

/// `surface` or `surface:state`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Selector {
    pub surface: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
}

impl Selector {
    /// `channel-list` or `channel-list:hover`. The surface isn't checked.
    pub fn parse(s: &str) -> Result<Selector, String> {
        let (surface, state) = match s.split_once(':') {
            None => (s, None),
            Some((surface, state)) => match State::parse(state) {
                Some(st) => (surface, Some(st)),
                None => {
                    return Err(format!(
                        "`{state}` isn't a state (hover, pressed, selected or focused)"
                    ));
                }
            },
        };
        if surface.is_empty() {
            return Err("the selector names no surface".into());
        }
        Ok(Selector {
            surface: surface.to_string(),
            state,
        })
    }
}

impl std::fmt::Display for Selector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.state {
            Some(s) => write!(f, "{}:{}", self.surface, s.as_str()),
            None => f.write_str(&self.surface),
        }
    }
}

/// A fill: a colour, or a linear gradient between two colours.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    Solid(Color),
    /// `angle` in degrees, CSS's: 0 runs bottom to top, 90 left to right,
    /// 180 top to bottom.
    Linear {
        angle: f32,
        from: Color,
        to: Color,
    },
}

impl Fill {
    /// The one colour closest to the fill: a gradient's midpoint.
    pub fn solid(self) -> Color {
        match self {
            Fill::Solid(c) => c,
            Fill::Linear { from, to, .. } => {
                let mid = |a: u8, b: u8| u16::midpoint(u16::from(a), u16::from(b)) as u8;
                Color {
                    r: mid(from.r, to.r),
                    g: mid(from.g, to.g),
                    b: mid(from.b, to.b),
                    a: mid(from.a, to.a),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Border {
    /// Logical pixels, on every side.
    pub width: f32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// The six properties a rule sets. `None` leaves the client's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StyleProps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Fill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Border>,
    /// Every corner, logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// 0-1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The colour of the surface's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The radius, in logical pixels, of the blur over what is behind the
    /// surface. The surface's own fill draws over the blur, so a
    /// translucent `background` lets it show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_blur: Option<f32>,
    /// The surface's width in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// The surface's place among its siblings, lowest first, as CSS's
    /// `order`. A sibling without one is 0, and siblings with the same
    /// order keep the client's order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
    /// Where the surface is drawn instead of its own place: one of the
    /// [`MOVES`] for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_to: Option<Place>,
}

/// A place a surface can move to (`move-to`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Left,
    Top,
}

impl Place {
    pub const ALL: [Place; 2] = [Place::Left, Place::Top];

    pub fn as_str(self) -> &'static str {
        match self {
            Place::Left => "left",
            Place::Top => "top",
        }
    }

    pub fn parse(s: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// The moves a theme can make, each a surface and the place it goes. A
/// move moves the whole region, its input and its keyboard focus order
/// with it.
///
/// - `member-list` to `left`: the member list on the left side of the
///   chat, between the channel list and the messages.
/// - `guild-list` to `top`: the server list as a row across the top of
///   the window, above the channel list and the chat.
pub const MOVES: &[(&str, Place)] = &[("member-list", Place::Left), ("guild-list", Place::Top)];

/// Whether `surface` can move to `place`.
pub fn is_move(surface: &str, place: Place) -> bool {
    MOVES.iter().any(|(s, p)| *s == surface && *p == place)
}

impl StyleProps {
    pub fn is_empty(&self) -> bool {
        *self == StyleProps::default()
    }

    /// The properties set, by name.
    pub fn properties(&self) -> Vec<Property> {
        let mut out = Vec::new();
        if self.background.is_some() {
            out.push(Property::Background);
        }
        if self.border.is_some() {
            out.push(Property::Border);
        }
        if self.radius.is_some() {
            out.push(Property::Radius);
        }
        if self.shadow.is_some() {
            out.push(Property::Shadow);
        }
        if self.opacity.is_some() {
            out.push(Property::Opacity);
        }
        if self.hidden {
            out.push(Property::Hidden);
        }
        if self.color.is_some() {
            out.push(Property::Color);
        }
        if self.backdrop_blur.is_some() {
            out.push(Property::BackdropBlur);
        }
        if self.width.is_some() {
            out.push(Property::Width);
        }
        if self.order.is_some() {
            out.push(Property::Order);
        }
        if self.move_to.is_some() {
            out.push(Property::MoveTo);
        }
        out
    }

    fn clear(&mut self, p: Property) {
        match p {
            Property::Background => self.background = None,
            Property::Border => self.border = None,
            Property::Radius => self.radius = None,
            Property::Shadow => self.shadow = None,
            Property::Opacity => self.opacity = None,
            Property::Hidden => self.hidden = false,
            Property::Color => self.color = None,
            Property::BackdropBlur => self.backdrop_blur = None,
            Property::Width => self.width = None,
            Property::Order => self.order = None,
            Property::MoveTo => self.move_to = None,
        }
    }

    /// Take property `p` from `other`.
    fn take(&mut self, p: Property, other: &StyleProps) {
        match p {
            Property::Background => self.background = other.background,
            Property::Border => self.border = other.border,
            Property::Radius => self.radius = other.radius,
            Property::Shadow => self.shadow = other.shadow,
            Property::Opacity => self.opacity = other.opacity,
            Property::Hidden => self.hidden = other.hidden,
            Property::Color => self.color = other.color,
            Property::BackdropBlur => self.backdrop_blur = other.backdrop_blur,
            Property::Width => self.width = other.width,
            Property::Order => self.order = other.order,
            Property::MoveTo => self.move_to = other.move_to,
        }
    }

    /// `over`'s properties over these: each one it sets wins, and `hidden`
    /// stays once either sets it.
    pub fn merge(&mut self, over: &StyleProps) {
        for p in over.properties() {
            if p == Property::Hidden {
                self.hidden = true;
            } else {
                self.take(p, over);
            }
        }
    }
}

/// One rule of a theme's `styles`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleRule {
    pub select: Selector,
    pub props: StyleProps,
    /// What the author wants instead where a property isn't drawn in full.
    #[serde(default, skip_serializing_if = "StyleProps::is_empty")]
    pub fallback: StyleProps,
    /// How the surface changes into this rule's state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
}

/// A style property, by its name in a theme file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Property {
    Background,
    Border,
    Radius,
    Shadow,
    Opacity,
    Hidden,
    Color,
    BackdropBlur,
    Width,
    Order,
    MoveTo,
}

impl Property {
    pub const ALL: [Property; 11] = [
        Property::Background,
        Property::Border,
        Property::Radius,
        Property::Shadow,
        Property::Opacity,
        Property::Hidden,
        Property::Color,
        Property::BackdropBlur,
        Property::Width,
        Property::Order,
        Property::MoveTo,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Property::Background => "background",
            Property::Border => "border",
            Property::Radius => "radius",
            Property::Shadow => "shadow",
            Property::Opacity => "opacity",
            Property::Hidden => "hidden",
            Property::Color => "color",
            Property::BackdropBlur => "backdrop-blur",
            Property::Width => "width",
            Property::Order => "order",
            Property::MoveTo => "move-to",
        }
    }

    /// Whether it changes where the surface is or how much room it takes,
    /// not how it looks.
    pub fn is_layout(self) -> bool {
        matches!(self, Property::Width | Property::Order | Property::MoveTo)
    }
}

/// Whether the client shows a dark theme or the light one. A theme's
/// `dark` and `light` values apply only in their mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }

    /// The mode of one of the client's themes, by its name: `light` is
    /// light, and every other (`dark`, `darker`, `midnight`) is dark.
    pub fn of_theme(name: &str) -> Mode {
        if name.eq_ignore_ascii_case("light") {
            Mode::Light
        } else {
            Mode::Dark
        }
    }
}

/// A platform whose host draws themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Desktop,
    Android,
    Ios,
    /// The mock client and `rekindle dev`'s preview.
    Preview,
}

/// How much of a property a platform draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Support {
    Full,
    Approximate,
    None,
}

impl Support {
    pub fn as_str(self) -> &'static str {
        match self {
            Support::Full => "full",
            Support::Approximate => "approximate",
            Support::None => "none",
        }
    }
}

/// One entry of a platform's support table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertySupport {
    /// A [`Property`] name, or `state:<state>` for a [`State`].
    pub property: String,
    pub level: Support,
    /// What the platform draws instead, for anything but `full`. The
    /// theme's settings page shows it.
    pub fallback: String,
}

/// What `platform` draws of `property`, and what it draws instead.
pub fn property_support(platform: Option<Platform>, property: Property) -> (Support, &'static str) {
    use Platform::{Android, Desktop, Ios};
    use Property::{BackdropBlur, Color, Hidden, Shadow};
    use Support::{Approximate, Full};
    let Some(platform) = platform else {
        return (Support::None, "This client draws no style rules.");
    };
    match (platform, property) {
        // The guest's own `backdropBlur` is for sheets and overlays, and
        // Android blurs a view's own content only. Its host blurs a copy of
        // the theme's picture in a layer at the back of the surface, where
        // a theme puts one under the app, from Android 12 on; elsewhere the
        // blur becomes a denser translucent fill.
        (Android, BackdropBlur) => (
            Approximate,
            "On Android 12 and later the theme's background picture is blurred under the surface, without the client's own fills between them. Without a picture, or before Android 12, the blur is a denser translucent fill.",
        ),
        // iOS blurs what is behind the surface with one of UIKit's
        // materials.
        (Ios, BackdropBlur) => (
            Approximate,
            "The blur is the nearest of the system's materials to its radius, which tints it lightly.",
        ),
        // The desktop blurs what the client drew under the surface, from a
        // copy it takes in the middle of the client's draw. The copy finds
        // the surface by a tag in its solid fill, so a gradient fill isn't
        // blurred.
        (Desktop, BackdropBlur) => (
            Approximate,
            "Backdrop blur isn't drawn on a surface with a gradient fill on this device.",
        ),
        // Text the client lays out with its HTML renderer takes a rule's
        // colour through the element above it; a message's time does, and
        // a channel's or a member's name is unchecked.
        (Desktop, Color) => (
            Approximate,
            "Text the client draws as HTML, such as a channel's name, may keep its colour; a token sets it.",
        ),
        // A surface inside one of the client's components is drawn
        // invisible: its parent lays it out before rekindle can take it out.
        (Desktop, Hidden) => (
            Approximate,
            "The inbox, the Nitro bar and the gift, sticker and app buttons keep their space when hidden.",
        ),
        // The phones draw the guest's own shadow cell, which has an offset,
        // a blur and a colour but no spread.
        (Android | Ios, Shadow) => (Approximate, "Shadows are drawn without their spread."),
        (Platform::Preview, p) if p.is_layout() => {
            (Support::None, "The preview keeps the client's layout.")
        }
        // The host writes the server list's width into its view's cached
        // style, and the channel list's where the client keeps it. The
        // member list is sized by its own root inside a view the client
        // renders in place, before any hook sees it; the parts of a row and
        // the buttons by what they hold.
        (Desktop, Property::Width) => (
            Approximate,
            "Width is drawn on the server and channel lists; the member list and other surfaces keep the client's sizes.",
        ),
        // The width is the guest's own `width` cell on the surface's node;
        // a region its parent sizes can keep the parent's size.
        (Ios, Property::Width) => (
            Approximate,
            "Width is drawn on every surface but a message, which keeps the list's width. The server list's column keeps its room.",
        ),
        (Android, Property::Width) => (
            Approximate,
            "Width is written on the surface's own node; a region the screen around it sizes may keep its size.",
        ),
        // Only the composer's buttons are siblings of each other.
        (Desktop, Property::Order) => (
            Approximate,
            "`order` places the composer's buttons, plugins' buttons at 0 among them; other surfaces keep their place.",
        ),
        (Android | Ios, Property::Order) => (
            Approximate,
            "`order` places the composer's gift and emoji buttons, plugins' buttons at 0 among them; other surfaces keep their place.",
        ),
        // Each move has its own entry, `move-to:<surface>:<place>`.
        (Android | Ios, Property::MoveTo) => {
            (Approximate, "Only the moves this device lists are made.")
        }
        _ => (Full, ""),
    }
}

/// What `platform` draws of moving `surface` to `place`. A pair that isn't
/// one of the [`MOVES`] is never made.
pub fn move_support(
    platform: Option<Platform>,
    surface: &str,
    place: Place,
) -> (Support, &'static str) {
    use Platform::{Android, Desktop, Ios, Preview};
    if !is_move(surface, place) {
        return (Support::None, "rekindle doesn't make this move.");
    }
    match (platform, surface) {
        // The desktop client's server list is a list that lays its icons
        // out down its height as it scrolls, so no style turns it into a
        // row. The host takes it out and draws a row of its own.
        (Some(Desktop), "guild-list") => (
            Support::Approximate,
            "The server list becomes a row of rekindle's own across the top: Home, then the servers in the user's order with their icons, unread marks and mentions. A folder opens into the row. Unread direct messages and the buttons that add or find a server aren't in it.",
        ),
        (Some(Desktop), _) => (Support::Full, ""),
        // The phones show the members on their own screen, not beside the
        // chat.
        (Some(Android | Ios), "member-list") => (
            Support::None,
            "The member list has a screen of its own on this device, so it stays there.",
        ),
        // Nothing on the phones draws a row of servers across the top.
        (Some(Android | Ios), _) => (
            Support::None,
            "The server list stays in the side drawer on this device, which has no row across the top for it.",
        ),
        (Some(Preview), _) => (Support::None, "The preview keeps the client's layout."),
        (None, _) => (Support::None, "This client draws no style rules."),
    }
}

/// What `platform` draws of property `p` of a rule on `surface` that sets
/// `props`: a move is looked up as the move it makes.
fn rule_support(
    platform: Option<Platform>,
    surface: &str,
    props: &StyleProps,
    p: Property,
) -> (Support, &'static str) {
    match (p, props.move_to) {
        (Property::MoveTo, Some(place)) => move_support(platform, surface, place),
        _ => property_support(platform, p),
    }
}

/// What `platform` draws of rules in `state`.
pub fn state_support(platform: Option<Platform>, state: State) -> (Support, &'static str) {
    use Platform::{Android, Desktop, Ios, Preview};
    let none = (
        Support::None,
        "Rules for a state aren't drawn; the surface keeps the client's look in it.",
    );
    match (platform, state) {
        // The phones draw the client's own selection, and its pressed look
        // on the buttons and rows in the surface.
        (Some(Preview), _) | (Some(Android | Ios), State::Selected) => (Support::Full, ""),
        (Some(Android | Ios), State::Pressed) => (
            Support::Approximate,
            "A pressed style is drawn on the surface's buttons and rows, without its text colour.",
        ),
        (Some(Android | Ios), State::Hover) => (
            Support::None,
            "A phone has no pointer, so a hover style isn't drawn.",
        ),
        // The host decides both from the pointer over the surface's own
        // shapes, not from what the client draws over them.
        (Some(Desktop), State::Hover) => (
            Support::Approximate,
            "`:hover` follows the pointer over the surface even where a popout or a menu covers it.",
        ),
        (Some(Desktop), State::Pressed) => (
            Support::Approximate,
            "`:pressed` follows a press on the surface even where a popout or a menu covers it.",
        ),
        // Only the channel list says which of its rows is open.
        (Some(Desktop), State::Selected) => (
            Support::Approximate,
            "`:selected` is drawn on channel.name, the open channel's name, and on no other surface.",
        ),
        (Some(Desktop), State::Focused) => (
            Support::Approximate,
            "`:focused` is drawn while the keyboard focus is in the surface. A focused part with more than two children, such as a list, isn't seen.",
        ),
        _ => none,
    }
}

/// What `platform` draws of a theme's `radius-scale`.
pub fn radius_scale_support(platform: Option<Platform>) -> (Support, &'static str) {
    match platform {
        Some(Platform::Desktop | Platform::Preview | Platform::Android | Platform::Ios) => {
            (Support::Full, "")
        }
        _ => (
            Support::None,
            "Corner radii keep the client's sizes on this device.",
        ),
    }
}

/// The support table of `platform`: every property, then every state, then
/// each property a transition animates (`transition:background` and the
/// rest), then every kind of asset (`asset:background` and the rest), then
/// `radius-scale`, then each of the [`MOVES`]
/// (`move-to:member-list:left`).
pub fn support(platform: Option<Platform>) -> Vec<PropertySupport> {
    let props = Property::ALL.into_iter().map(|p| {
        let (level, fallback) = property_support(platform, p);
        (p.as_str().to_string(), level, fallback)
    });
    let states = State::ALL.into_iter().map(|s| {
        let (level, fallback) = state_support(platform, s);
        (format!("state:{}", s.as_str()), level, fallback)
    });
    let transitions = motion::ANIMATED.into_iter().map(|p| {
        let (level, fallback) = motion::transition_support(platform, p);
        (format!("transition:{}", p.as_str()), level, fallback)
    });
    let assets = super::assets::AssetKind::ALL.into_iter().map(|k| {
        let (level, fallback) = super::assets::asset_support(platform, k);
        (format!("asset:{}", k.as_str()), level, fallback)
    });
    // The placeholders an emoji pack's URL may use, each drawn as the
    // pack's emoji are.
    let emoji_urls = super::assets::EMOJI_PLACEHOLDERS.into_iter().map(|p| {
        let (level, fallback) =
            super::assets::asset_support(platform, super::assets::AssetKind::Emoji);
        (format!("emoji-url:{p}"), level, fallback)
    });
    let scale = std::iter::once({
        let (level, fallback) = radius_scale_support(platform);
        ("radius-scale".to_string(), level, fallback)
    });
    let moves = MOVES.iter().map(|(surface, place)| {
        let (level, fallback) = move_support(platform, surface, *place);
        (
            format!("move-to:{surface}:{}", place.as_str()),
            level,
            fallback,
        )
    });
    props
        .chain(states)
        .chain(transitions)
        .chain(assets)
        .chain(emoji_urls)
        .chain(scale)
        .chain(moves)
        .map(|(property, level, fallback)| PropertySupport {
            property,
            level,
            fallback: fallback.to_string(),
        })
        .collect()
}

/// `rules` as `platform` draws them, and a line for each property or state
/// it draws approximately or not at all.
///
/// When the platform doesn't draw one of a rule's properties in full, the
/// rule's `fallback` properties are drawn over it, with no note for the
/// ones they set. Otherwise an approximate property is kept for the backend
/// to approximate, and one the platform doesn't draw is dropped. A rule for
/// a state the platform doesn't draw is dropped, and one it approximates is
/// kept. A transition keeps the properties the platform animates.
pub fn for_platform(
    platform: Option<Platform>,
    rules: &[StyleRule],
) -> (Vec<StyleRule>, Vec<String>) {
    let mut notes: Vec<String> = Vec::new();
    let mut note = |line: &str| {
        if !line.is_empty() && !notes.iter().any(|n| n == line) {
            notes.push(line.to_string());
        }
    };
    if platform.is_none() {
        if !rules.is_empty() {
            note(property_support(None, Property::Background).1);
        }
        return (Vec::new(), notes);
    }
    let mut out = Vec::new();
    for r in rules {
        if let Some(st) = r.select.state {
            let (level, why) = state_support(platform, st);
            note(why);
            if level == Support::None {
                continue;
            }
        }
        let transition = r.transition.as_ref().and_then(|t| {
            let properties: Vec<Property> = t
                .properties
                .iter()
                .copied()
                .filter(|p| {
                    let (level, why) = motion::transition_support(platform, *p);
                    note(why);
                    level != Support::None
                })
                .collect();
            (!properties.is_empty()).then_some(Transition {
                properties,
                timing: t.timing,
            })
        });
        let surface = r.select.surface.as_str();
        let mut props = r.props;
        let degraded = r
            .props
            .properties()
            .into_iter()
            .any(|p| rule_support(platform, surface, &r.props, p).0 != Support::Full);
        let chosen = if degraded {
            r.fallback.properties()
        } else {
            Vec::new()
        };
        for p in &chosen {
            props.take(*p, &r.fallback);
        }
        for p in props.properties() {
            let (level, why) = rule_support(platform, surface, &props, p);
            if level == Support::Full {
                continue;
            }
            if !chosen.contains(&p) {
                note(why);
            }
            if level == Support::None {
                props.clear(p);
            }
        }
        if !props.is_empty() || transition.is_some() {
            out.push(StyleRule {
                select: r.select.clone(),
                props,
                fallback: StyleProps::default(),
                transition,
            });
        }
    }
    (out, notes)
}

/// Max rules in one layer.
pub const MAX_RULES: usize = 128;

/// Read a theme file's `styles` (or a layer's): an array of rules. A
/// surface rekindle doesn't name, or a property this version doesn't draw,
/// is a warning and is skipped; a bad value is an error.
pub fn parse_rules(
    at: &str,
    raw: &serde_json::Value,
    warnings: &mut Vec<String>,
) -> Result<Vec<StyleRule>, String> {
    let list = raw
        .as_array()
        .ok_or_else(|| format!("{at}styles must be an array of rules"))?;
    if list.len() > MAX_RULES {
        return Err(format!(
            "{at}styles: {} rules; the limit is {MAX_RULES}",
            list.len()
        ));
    }
    let mut out = Vec::new();
    for (i, r) in list.iter().enumerate() {
        let here = format!("{at}styles[{i}]");
        let obj = r
            .as_object()
            .ok_or_else(|| format!("{here} must be an object"))?;
        let select = obj
            .get("select")
            .and_then(|s| s.as_str())
            .ok_or_else(|| format!("{here} has no `select`"))?;
        let select = Selector::parse(select).map_err(|e| format!("{here}.select: {e}"))?;
        if !super::SURFACES.contains(&select.surface.as_str()) {
            warnings.push(format!(
                "{here}: rekindle has no surface `{}`; the rule is skipped",
                select.surface
            ));
            continue;
        }
        let surface = select.surface.as_str();
        let mut set = props(&here, surface, obj, true, warnings)?;
        if select.state.is_some() {
            for p in set.properties().into_iter().filter(|p| p.is_layout()) {
                warnings.push(format!(
                    "{here}: `{}` applies to a surface, not to one of its states; it is skipped",
                    p.as_str()
                ));
                set.clear(p);
            }
        }
        let fallback = match obj.get("fallback") {
            None => StyleProps::default(),
            Some(f) => {
                let f = f
                    .as_object()
                    .ok_or_else(|| format!("{here}.fallback must be an object"))?;
                props(&format!("{here}.fallback"), surface, f, false, warnings)?
            }
        };
        let transition = obj
            .get("transition")
            .map(|t| motion::parse(&format!("{here}.transition"), t, warnings))
            .transpose()?;
        out.push(StyleRule {
            select,
            props: set,
            fallback,
            transition,
        });
    }
    Ok(out)
}

/// Properties of later format versions, skipped with a warning.
const LATER: &[&str] = &["keyframes", "font", "text"];

/// The widest surface a rule sets, in logical pixels.
pub const MAX_WIDTH: f32 = 2000.0;
/// The largest `order`, either way.
pub const MAX_ORDER: i64 = 99;

fn props(
    at: &str,
    surface: &str,
    obj: &serde_json::Map<String, serde_json::Value>,
    top: bool,
    warnings: &mut Vec<String>,
) -> Result<StyleProps, String> {
    let mut p = StyleProps::default();
    for (key, v) in obj {
        let here = format!("{at}.{key}");
        match key.as_str() {
            "select" | "fallback" | "transition" if top => {}
            "transition" => return Err(format!("{at} can't hold a `transition`")),
            "background" => p.background = Some(fill(&here, v)?),
            "border" => {
                let o = v
                    .as_object()
                    .ok_or_else(|| format!("{here} must be {{\"width\": n, \"color\": c}}"))?;
                let width = number(&format!("{here}.width"), o.get("width"), 0.0, 16.0)?;
                let color = color(&format!("{here}.color"), o.get("color"))?;
                if let Some(extra) = o.keys().find(|k| *k != "width" && *k != "color") {
                    return Err(format!("{here}: unknown field `{extra}`"));
                }
                p.border = Some(Border { width, color });
            }
            "radius" => p.radius = Some(number(&here, Some(v), 0.0, 999.0)?),
            "shadow" => {
                let a = v
                    .as_array()
                    .filter(|a| a.len() == 5)
                    .ok_or_else(|| format!("{here} must be [x, y, blur, spread, \"#rrggbbaa\"]"))?;
                p.shadow = Some(Shadow {
                    x: number(&here, a.first(), -64.0, 64.0)?,
                    y: number(&here, a.get(1), -64.0, 64.0)?,
                    blur: number(&here, a.get(2), 0.0, 128.0)?,
                    spread: number(&here, a.get(3), -64.0, 64.0)?,
                    color: color(&here, a.get(4))?,
                });
            }
            "opacity" => p.opacity = Some(number(&here, Some(v), 0.0, 1.0)?),
            "backdrop-blur" => p.backdrop_blur = Some(number(&here, Some(v), 0.0, 64.0)?),
            "hidden" => {
                p.hidden = v
                    .as_bool()
                    .ok_or_else(|| format!("{here} must be true or false"))?;
            }
            "color" => p.color = Some(color(&here, Some(v))?),
            "width" => p.width = Some(number(&here, Some(v), 0.0, MAX_WIDTH)?),
            "order" => {
                let n = v.as_i64().filter(|n| n.abs() <= MAX_ORDER).ok_or_else(|| {
                    format!("{here} must be a whole number from -{MAX_ORDER} to {MAX_ORDER}")
                })?;
                p.order = Some(n as i32);
            }
            "move-to" => {
                let name = v
                    .as_str()
                    .ok_or_else(|| format!("{here} must be a place, such as \"left\""))?;
                match Place::parse(name) {
                    Some(place) if is_move(surface, place) => p.move_to = Some(place),
                    _ => warnings.push(format!(
                        "{here}: rekindle doesn't move `{surface}` to `{name}` (it moves {}); the move is skipped",
                        MOVES
                            .iter()
                            .map(|(s, p)| format!("{s} to {}", p.as_str()))
                            .collect::<Vec<_>>()
                            .join(" and ")
                    )),
                }
            }
            k if LATER.contains(&k) => warnings.push(format!(
                "{here}: this version of rekindle doesn't draw `{k}`; it is skipped"
            )),
            k => return Err(format!("{at}: unknown property `{k}`")),
        }
    }
    Ok(p)
}

fn number(at: &str, v: Option<&serde_json::Value>, lo: f32, hi: f32) -> Result<f32, String> {
    let x = v
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| format!("{at} must be a number"))? as f32;
    if !(lo..=hi).contains(&x) {
        return Err(format!("{at} must be between {lo} and {hi}, not {x}"));
    }
    Ok(x)
}

fn color(at: &str, v: Option<&serde_json::Value>) -> Result<Color, String> {
    let s = v
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{at} must be a colour like \"#0b0d12\""))?;
    Color::parse(s)
        .ok_or_else(|| format!("{at}: `{s}` is not a color (write #rrggbb or #rrggbbaa)"))
}

fn fill(at: &str, v: &serde_json::Value) -> Result<Fill, String> {
    if v.is_string() {
        return Ok(Fill::Solid(color(at, Some(v))?));
    }
    let o = v.as_object().ok_or_else(|| {
        format!("{at} must be a colour or {{\"linear\": degrees, \"stops\": [from, to]}}")
    })?;
    if let Some(extra) = o.keys().find(|k| *k != "linear" && *k != "stops") {
        return Err(format!("{at}: unknown field `{extra}`"));
    }
    let angle = number(&format!("{at}.linear"), o.get("linear"), -360.0, 360.0)?;
    let stops = o
        .get("stops")
        .and_then(|s| s.as_array())
        .filter(|s| s.len() == 2)
        .ok_or_else(|| format!("{at}.stops must be two colours"))?;
    Ok(Fill::Linear {
        angle,
        from: color(&format!("{at}.stops[0]"), stops.first())?,
        to: color(&format!("{at}.stops[1]"), stops.get(1))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(json: &str) -> (Result<Vec<StyleRule>, String>, Vec<String>) {
        let mut w = Vec::new();
        let r = parse_rules("", &serde_json::from_str(json).unwrap(), &mut w);
        (r, w)
    }

    #[test]
    fn reads_all_six_properties() {
        let (r, w) = rules(
            r##"[{"select": "channel-list", "background": {"linear": 180, "stops": ["#0b0d12e6", "#0b0d1299"]},
                  "border": {"width": 1, "color": "#ffffff22"}, "radius": 12,
                  "shadow": [0, 4, 24, 0, "#00000066"], "opacity": 0.9},
                 {"select": "nitro-upsell", "hidden": true},
                 {"select": "guild-list:hover", "background": "#ffffff0a"}]"##,
        );
        let r = r.unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(r.len(), 3);
        assert_eq!(
            r[0].props.properties(),
            [
                Property::Background,
                Property::Border,
                Property::Radius,
                Property::Shadow,
                Property::Opacity
            ]
        );
        assert!(
            matches!(r[0].props.background, Some(Fill::Linear { angle, .. }) if (angle - 180.0).abs() < f32::EPSILON)
        );
        assert!(r[1].props.hidden);
        assert_eq!(r[2].select.state, Some(State::Hover));
        assert_eq!(r[2].select.to_string(), "guild-list:hover");
    }

    #[test]
    fn bad_values_are_errors_unknown_names_warnings() {
        let err = |j: &str| rules(j).0.unwrap_err();
        assert!(err(r#"[{"select": "channel-list", "opacity": 2}]"#).contains("between 0 and 1"));
        assert!(err(r#"[{"select": "channel-list", "shadow": [1, 2]}]"#).contains("[x, y"));
        assert!(
            err(r##"[{"select": "channel-list", "colour": "#fff"}]"##).contains("unknown property")
        );
        assert!(err(r#"[{"select": "channel-list:wiggle"}]"#).contains("isn't a state"));
        assert!(
            err(r##"[{"select": "channel-list", "background": {"linear": 90, "stops": ["#000000"]}}]"##)
                .contains("two colours")
        );
        let (r, w) = rules(
            r#"[{"select": "sidebar-of-doom", "hidden": true},
                 {"select": "channel-list", "keyframes": {"on": "press"}, "radius": 4}]"#,
        );
        let r = r.unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[1].contains("keyframes"));
        assert!(
            err(r#"[{"select": "channel-list", "transition": {"properties": ["background"]}}]"#)
                .contains("needs `ms` or `spring`")
        );
        assert!(
            err(r##"[{"select": "channel-list", "shadow": [0, 2, 8, 0, "#000000"], "fallback": {"transition": {"ms": 9}}}]"##)
                .contains("can't hold")
        );
        assert!(err(r#"[{"select": "channel-list", "backdrop-blur": 80}]"#).contains("between 0"));
    }

    #[test]
    fn backdrop_blur_is_a_property() {
        let (r, w) = rules(r#"[{"select": "channel-list", "backdrop-blur": 18}]"#);
        let r = r.unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(r[0].props.backdrop_blur, Some(18.0));
        assert_eq!(r[0].props.properties(), [Property::BackdropBlur]);
        // Desktop blurs what the client drew under it, but not under a
        // gradient fill; Android blurs the theme's picture, and iOS with
        // the system's materials.
        let (desktop, notes) = for_platform(Some(Platform::Desktop), &r);
        assert_eq!(desktop[0].props.backdrop_blur, Some(18.0));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("gradient fill"), "{notes:?}");
        let (android, notes) = for_platform(Some(Platform::Android), &r);
        // Approximate properties are kept for the backend; a note explains.
        assert_eq!(android[0].props.backdrop_blur, Some(18.0));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("Android 12"), "{notes:?}");
        let (ios, notes) = for_platform(Some(Platform::Ios), &r);
        assert_eq!(ios[0].props.backdrop_blur, Some(18.0));
        assert!(notes[0].contains("materials"), "{notes:?}");
    }

    #[test]
    fn rules_are_reduced_to_what_the_platform_draws() {
        let (r, _) = rules(
            r##"[{"select": "channel-list", "background": {"linear": 90, "stops": ["#000000", "#ffffff"]},
                  "shadow": [0, 4, 24, 0, "#00000066"]},
                 {"select": "member-list", "shadow": [0, 2, 8, 0, "#000000"], "fallback": {"border": {"width": 1, "color": "#000000"}, "shadow": [0, 1, 2, 0, "#00000080"]}},
                 {"select": "guild-list:hover", "radius": 8}]"##,
        );
        let r = r.unwrap();

        let (desktop, notes) = for_platform(Some(Platform::Desktop), &r);
        // Desktop draws hover rules, with a note.
        assert_eq!(desktop.len(), 3);
        assert_eq!(notes.len(), 1, "{notes:?}");

        let (ios, notes) = for_platform(Some(Platform::Ios), &r);
        // The gradient is drawn; the hover rule is dropped.
        assert_eq!(ios.len(), 2);
        assert!(matches!(ios[0].props.background, Some(Fill::Linear { .. })));
        // The author's fallback shadow replaces the rule's, with no note for it.
        assert_eq!(ios[1].props.shadow.map(|s| s.blur), Some(2.0));
        assert!(ios[1].props.border.is_some());
        assert_eq!(notes.len(), 2, "{notes:?}");

        let (none, notes) = for_platform(None, &r);
        assert!(none.is_empty());
        assert_eq!(notes.len(), 1, "{notes:?}");

        // The phones draw pressed and selected, pressed with a note.
        let (r, _) = rules(
            r##"[{"select": "channel-list:pressed", "background": "#ffffff"},
                 {"select": "channel-list:selected", "background": "#000000"}]"##,
        );
        let (android, notes) = for_platform(Some(Platform::Android), &r.unwrap());
        assert_eq!(android.len(), 2);
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn states_and_transitions_are_reduced_per_platform() {
        let (r, w) = rules(
            r##"[{"select": "message", "background": "#00000000", "transition": {"ms": 160, "easing": "ease-in-out"}},
                 {"select": "message:hover", "background": "#8a6dff33", "radius": 8},
                 {"select": "channel.name:selected", "color": "#ffffff"},
                 {"select": "guild-list:focused", "opacity": 0.5},
                 {"select": "user-area", "opacity": 0.8, "transition": {"properties": ["opacity"], "spring": "gentle"}}]"##,
        );
        let r = r.unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(
            r[0].transition.as_ref().map(|t| t.timing),
            Some(motion::Timing::Curve {
                ms: 160,
                easing: motion::Easing::EaseInOut
            })
        );
        let (desktop, notes) = for_platform(Some(Platform::Desktop), &r);
        // Every rule is kept: hover, selected and focus are approximate,
        // and so is the opacity transition.
        assert_eq!(desktop.len(), 5);
        assert_eq!(desktop[3].select.state, Some(State::Focused));
        assert_eq!(desktop[0].transition.as_ref().unwrap().properties.len(), 5);
        // Opacity's transition, hover, selected, focus and the HTML text's
        // colour.
        assert_eq!(notes.len(), 5, "{notes:?}");
        // The phones draw selected but no hover or focus, and ease a fill,
        // a border's colour, a radius, opacity and a text's colour.
        let (android, notes) = for_platform(Some(Platform::Android), &r);
        assert_eq!(android.len(), 3);
        assert_eq!(android[1].select.state, Some(State::Selected));
        assert_eq!(
            android[0].transition.as_ref().map(|t| t.properties.len()),
            Some(5)
        );
        assert!(android[2].transition.is_some());
        // The border's width, the radius, the text inside a row, hover and
        // focus.
        assert_eq!(notes.len(), 5, "{notes:?}");
    }

    #[test]
    fn layout_properties_and_the_fixed_moves() {
        let (r, w) = rules(
            r#"[{"select": "member-list", "move-to": "left", "width": 220},
                 {"select": "guild-list", "move-to": "top"},
                 {"select": "chat.emoji-button", "order": -1},
                 {"select": "channel-list", "move-to": "top"},
                 {"select": "member-list:hover", "width": 300, "opacity": 0.5}]"#,
        );
        let r = r.unwrap();
        assert_eq!(r[0].props.move_to, Some(Place::Left));
        assert_eq!(r[0].props.width, Some(220.0));
        assert_eq!(r[1].props.move_to, Some(Place::Top));
        assert_eq!(r[2].props.order, Some(-1));
        // A move that isn't on the list, and a width in a state, are
        // skipped with a warning; the rest of the rule stays.
        assert_eq!(r[3].props.move_to, None);
        assert_eq!(r[4].props.width, None);
        assert_eq!(r[4].props.opacity, Some(0.5));
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("member-list to left"), "{w:?}");
        let err = |j: &str| rules(j).0.unwrap_err();
        assert!(err(r#"[{"select": "chat.gif-button", "order": 1.5}]"#).contains("whole number"));
        assert!(err(r#"[{"select": "member-list", "width": -4}]"#).contains("between"));

        // Desktop moves the member list, and draws the server list as a
        // row of its own.
        let (desktop, notes) = for_platform(Some(Platform::Desktop), &r);
        assert_eq!(desktop[0].props.move_to, Some(Place::Left));
        assert!(
            desktop
                .iter()
                .any(|r| r.select.surface == "guild-list" && r.props.move_to == Some(Place::Top))
        );
        assert!(
            notes.iter().any(|n| n.contains("row of rekindle's own")),
            "{notes:?}"
        );
        let (ios, notes) = for_platform(Some(Platform::Ios), &r);
        assert_eq!(ios[0].props.move_to, None);
        assert_eq!(ios[0].props.width, Some(220.0));
        assert!(ios.iter().all(|r| r.props.move_to.is_none()));
        assert!(
            notes.iter().any(|n| n.contains("screen of its own")),
            "{notes:?}"
        );
        let emoji = ios
            .iter()
            .find(|r| r.select.surface == "chat.emoji-button")
            .unwrap();
        assert_eq!(emoji.props.order, Some(-1));
    }

    #[test]
    fn the_table_covers_every_property_and_state() {
        let t = support(Some(Platform::Android));
        assert_eq!(t.len(), 30);
        assert!(
            t.iter()
                .any(|s| s.property == "emoji-url:{codepoints_noto}")
        );
        assert!(
            t.iter()
                .any(|s| s.property == "move-to:member-list:left" && s.level == Support::None)
        );
        assert!(
            support(Some(Platform::Desktop))
                .iter()
                .any(|s| s.property == "move-to:member-list:left" && s.level == Support::Full)
        );
        assert!(
            t.iter()
                .any(|s| s.property == "transition:radius" && s.level == Support::Approximate)
        );
        let desktop = support(Some(Platform::Desktop));
        assert!(
            desktop
                .iter()
                .any(|s| s.property == "state:hover" && s.level == Support::Approximate)
        );
        let shadow = t.iter().find(|s| s.property == "shadow").unwrap();
        assert_eq!(shadow.level, Support::Approximate);
        assert!(!shadow.fallback.is_empty());
        assert!(
            t.iter()
                .any(|s| s.property == "state:pressed" && s.level == Support::Approximate)
        );
        assert!(
            t.iter()
                .any(|s| s.property == "state:hover" && s.level == Support::None)
        );
        assert!(support(None).iter().all(|s| s.level == Support::None));
    }
}
