//! Accent: a UI-panel plugin.
//!
//! A settings panel with a color picker for the accent, a toggle + slider that
//! tint the whole theme towards it (one `theme::tint` call, like a custom
//! client theme), and a reset button. Every change is applied live and
//! persisted.

use rekindle_sdk::components::{Node, button, color_picker, page, separator, slider, switch};
use rekindle_sdk::prelude::*;

const PANEL: &str = "settings";
const DEFAULT_ACCENT: Color = Color::rgb(0xeb, 0x45, 0x9e);

struct Accent {
    color: Color,
    tint: bool,
    /// Percent, 0..=40.
    strength: f64,
}

impl Accent {
    fn load() -> Self {
        Self {
            color: storage::get("accent")
                .and_then(|h| Color::from_hex(&h))
                .unwrap_or(DEFAULT_ACCENT),
            tint: storage::get_or("tint", false),
            strength: storage::get_or("strength", 12.0f64).clamp(0.0, 40.0),
        }
    }

    fn save(&self) {
        let results = [
            storage::set("accent", self.color.to_hex()),
            storage::set("tint", self.tint),
            storage::set("strength", self.strength),
        ];
        if results.iter().any(Result::is_err) {
            warn!("could not save settings: {results:?}");
        }
    }

    fn apply(&self) {
        theme::set("background-brand", self.color);
        if self.tint {
            theme::tint(self.color, (self.strength / 100.0) as f32);
        } else {
            theme::clear_tint();
        }
    }

    /// Saves and applies a change the page made.
    fn changed(&mut self) {
        self.save();
        self.apply();
    }

    fn page(&self) -> Node<Self> {
        let mut p = page()
            .title("Accent")
            .child(
                color_picker()
                    .id("accent")
                    .label("Accent color")
                    .value(self.color)
                    .on_change(|s: &mut Self, c| {
                        s.color = c;
                        s.changed();
                    }),
            )
            .child(
                switch()
                    .id("tint")
                    .label("Tint backgrounds")
                    .on(self.tint)
                    .on_change(|s: &mut Self, on| {
                        s.tint = on;
                        s.changed();
                    }),
            );
        if self.tint {
            p = p.child(
                slider()
                    .id("strength")
                    .label("Tint strength (%)")
                    .min(0.0)
                    .max(40.0)
                    .step(1.0)
                    .value(self.strength)
                    .on_change(|s: &mut Self, n: f64| {
                        s.strength = n.clamp(0.0, 40.0);
                        s.changed();
                    }),
            );
        }
        p.child(separator())
            .child(
                button()
                    .id("reset")
                    .label("Reset to defaults")
                    .on_press(|s: &mut Self, _| {
                        s.color = DEFAULT_ACCENT;
                        s.tint = false;
                        s.strength = 12.0;
                        s.changed();
                    }),
            )
            .into()
    }
}

impl Plugin for Accent {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let a = Accent::load();
        a.apply();
        ui::page(PANEL, Self::page);
        Ok(a)
    }
}

rekindle_sdk::plugin!(Accent);
