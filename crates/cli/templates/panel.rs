use rekindle_sdk::components::*;
use rekindle_sdk::prelude::*;

struct Settings {
    accent: Color,
    enabled: bool,
}

impl Settings {
    fn apply(&self) {
        let _ = storage::set("enabled", self.enabled);
        let _ = storage::set("accent", self.accent.to_hex());
        if self.enabled {
            theme::set("background-brand", self.accent);
        } else {
            theme::reset("background-brand");
        }
    }

    /// The plugin's page. The SDK runs it again after every change and
    /// sends the client only what changed.
    fn page(&self) -> Node<Self> {
        page()
            .title("{{TITLE}}")
            .child(text().content("Pick an accent color for the client."))
            .child(
                switch()
                    .id("enabled")
                    .label("Enabled")
                    .on(self.enabled)
                    .on_change(|s: &mut Self, on| {
                        s.enabled = on;
                        s.apply();
                    }),
            )
            .child(
                color_picker()
                    .id("accent")
                    .label("Accent")
                    .value(self.accent)
                    .on_change(|s: &mut Self, c| {
                        s.accent = c;
                        s.apply();
                    }),
            )
            .into()
    }
}

impl Plugin for Settings {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        let s = Settings {
            accent: storage::get("accent").and_then(|h| Color::from_hex(&h)).unwrap_or(Color::rgb(0xeb, 0x45, 0x9e)),
            enabled: storage::get_or("enabled", true),
        };
        s.apply();
        ui::page("settings", Self::page);
        Ok(s)
    }
}

rekindle_sdk::plugin!(Settings);
