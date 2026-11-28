//! Typography: theming v2 beyond colors.
//!
//! Bundles two fonts inside the plugin (IBM Plex Sans and Lilex, both under
//! the SIL Open Font License; see `assets/`) and exposes a panel for the
//! interface font, the code font, chat avatar size, corner radius and density.
//! Nothing is fetched from the network.

use rekindle_sdk::components::{Node, button, page, select, separator, slider, switch, text};
use rekindle_sdk::prelude::*;
use rekindle_sdk::theme::Density;

const PLEX: &[u8] = include_bytes!("../assets/IBMPlexSans-Regular.ttf");
const LILEX: &[u8] = include_bytes!("../assets/Lilex-Regular.ttf");

// Family names as stored inside the font files (clients match on these).
const PLEX_FAMILY: &str = "IBM Plex Sans";
const LILEX_FAMILY: &str = "Lilex";

const PANEL: &str = "typography";
const DENSITIES: &[&str] = &["compact", "default", "cozy"];

struct Typography {
    plex: bool,
    lilex: bool,
    avatar: f64,
    radius: f64,
    density: u32,
    fonts_ok: bool,
}

impl Typography {
    fn load() -> Self {
        Self {
            plex: storage::get_or("plex", true),
            lilex: storage::get_or("lilex", true),
            avatar: storage::get_or("avatar", 40.0f64).clamp(16.0, 80.0),
            radius: storage::get_or("radius", 8.0f64).clamp(0.0, 24.0),
            density: storage::get_or("density", 1u32).min(2),
            fonts_ok: true,
        }
    }

    fn save(&self) {
        let r = [
            storage::set("plex", self.plex),
            storage::set("lilex", self.lilex),
            storage::set("avatar", self.avatar),
            storage::set("radius", self.radius),
            storage::set("density", self.density),
        ];
        if r.iter().any(Result::is_err) {
            warn!("could not save settings: {r:?}");
        }
    }

    fn apply(&self) {
        let font = |token: &str, on: bool, family: &str| {
            if on && self.fonts_ok {
                if let Err(e) = theme::set_font(token, family) {
                    warn!("{token} = {family}: {e:?}");
                }
            } else {
                theme::reset(token);
            }
        };
        font("font-primary", self.plex, PLEX_FAMILY);
        font("font-headline", self.plex, PLEX_FAMILY);
        font("font-code", self.lilex, LILEX_FAMILY);

        let mut results = vec![(
            "chat-avatar-size",
            theme::set_length("chat-avatar-size", self.avatar as f32),
        )];
        // Scale the whole radius ladder from one "medium" value.
        for (token, factor) in [
            ("radius-xs", 0.25),
            ("radius-sm", 0.5),
            ("radius-md", 1.0),
            ("radius-lg", 1.5),
            ("radius-xl", 2.0),
        ] {
            let px = (self.radius * factor).min(64.0) as f32;
            results.push((token, theme::set_radius(token, px)));
        }
        let d = [Density::Compact, Density::Default, Density::Cozy][self.density as usize];
        results.push(("density", theme::set_density(d)));
        for (token, r) in results {
            if let Err(e) = r {
                warn!("{token}: {e:?}");
            }
        }
    }

    /// Saves and applies a change the page made.
    fn changed(&mut self) {
        self.save();
        self.apply();
    }

    fn reset(&mut self) {
        let radius = theme::group("radius");
        let tokens = [
            "font-primary",
            "font-headline",
            "font-code",
            "chat-avatar-size",
            "density",
        ];
        for t in tokens.into_iter().chain(radius.iter().map(String::as_str)) {
            theme::reset(t);
        }
        for k in storage::keys() {
            storage::delete(&k);
        }
        let fonts_ok = self.fonts_ok;
        *self = Typography {
            fonts_ok,
            ..Typography::load()
        };
        // The fonts stay off after a restart too.
        self.plex = false;
        self.lilex = false;
        self.save();
    }

    fn page(&self) -> Node<Self> {
        let mut p = page().title("Typography");
        if !self.fonts_ok {
            p = p.child(
                text()
                    .content("This client couldn't load the bundled fonts; font options are off."),
            );
        }
        p.child(
            switch()
                .id("plex")
                .label("Interface font: IBM Plex Sans")
                .on(self.plex)
                .on_change(|s: &mut Self, on| {
                    s.plex = on;
                    s.changed();
                }),
        )
        .child(
            switch()
                .id("lilex")
                .label("Code font: Lilex")
                .on(self.lilex)
                .on_change(|s: &mut Self, on| {
                    s.lilex = on;
                    s.changed();
                }),
        )
        .child(separator())
        .child(
            slider()
                .id("avatar")
                .label("Chat avatar size (px)")
                .min(16.0)
                .max(80.0)
                .step(2.0)
                .value(self.avatar)
                .on_change(|s: &mut Self, n: f64| {
                    s.avatar = n.clamp(16.0, 80.0);
                    s.changed();
                }),
        )
        .child(
            slider()
                .id("radius")
                .label("Corner radius (px)")
                .min(0.0)
                .max(24.0)
                .step(1.0)
                .value(self.radius)
                .on_change(|s: &mut Self, n: f64| {
                    s.radius = n.clamp(0.0, 24.0);
                    s.changed();
                }),
        )
        .child(
            select()
                .id("density")
                .label("Density")
                .options(DENSITIES.iter().map(|d| (*d).to_string()))
                .selected(f64::from(self.density))
                .on_change(|s: &mut Self, i: u32| {
                    if (i as usize) < DENSITIES.len() {
                        s.density = i;
                        s.changed();
                    }
                }),
        )
        .child(separator())
        .child(
            button()
                .id("reset")
                .label("Reset to client defaults")
                .on_press(|s: &mut Self, _| s.reset()),
        )
        .child(
            text()
                .muted()
                .content("Fonts: IBM Plex Sans and Lilex, SIL Open Font License 1.1."),
        )
        .into()
    }
}

impl Plugin for Typography {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let mut t = Typography::load();
        for (family, data) in [(PLEX_FAMILY, PLEX), (LILEX_FAMILY, LILEX)] {
            if let Err(e) = theme::register_font(family, data) {
                warn!("could not register {family}: {e}");
                t.fonts_ok = false;
            }
        }
        t.apply();
        ui::page(PANEL, Self::page);
        Ok(t)
    }
}

rekindle_sdk::plugin!(Typography);
