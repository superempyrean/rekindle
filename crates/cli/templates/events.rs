use rekindle_sdk::components::*;
use rekindle_sdk::prelude::*;

#[derive(Default)]
struct Watcher {
    switches: u32,
    last: Option<String>,
}

impl Watcher {
    fn page(&self) -> Node<Self> {
        let last = self.last.as_deref().unwrap_or("(none yet)");
        page()
            .title("{{TITLE}}")
            .child(text().content(&format!("Channel switches this session: {}", self.switches)))
            .child(text().content(&format!("Current channel: {last}")))
            .into()
    }
}

impl Plugin for Watcher {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        // Only these kinds; without this you get every kind you're granted.
        events::subscribe(&[EventKind::SelectionChanged, EventKind::MyPresence]);
        ui::page("status", Self::page);
        Ok(Watcher::default())
    }

    fn on_event(&mut self, event: Event) {
        match event {
            Event::SelectionChanged(sel) => {
                self.switches += 1;
                self.last = sel.channel.and_then(state::channel).map(|ch| format!("#{}", ch.name));
            }
            Event::MyPresence(status) => info!("presence is now {status}"),
            // Events are added as the contract grows; always keep a catch-all.
            _ => {}
        }
    }
}

rekindle_sdk::plugin!(Watcher);
