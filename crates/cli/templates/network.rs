use rekindle_sdk::components::*;
use rekindle_sdk::prelude::*;

// Every host you contact must be listed under `network` in Cargo.toml; the
// plugin can reach those and no others.
const URL: &str = "https://httpbin.org/uuid";

struct Fetcher {
    last: String,
}

impl Fetcher {
    fn page(&self) -> Node<Self> {
        page()
            .title("{{TITLE}}")
            .child(text().content(&format!("Last response: {}", self.last)))
            .child(button().id("fetch").label("Fetch").on_press(|s: &mut Self, _| s.fetch()))
            .into()
    }

    fn fetch(&mut self) {
        self.last = match http::get(URL) {
            Ok(r) if r.ok() => r.text(),
            Ok(r) => format!("HTTP {}", r.status()),
            Err(e) => format!("error: {e:?}"),
        };
    }
}

impl Plugin for Fetcher {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        ui::page("main", Self::page);
        Ok(Fetcher { last: "(nothing yet)".into() })
    }
}

rekindle_sdk::plugin!(Fetcher);
