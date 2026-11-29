//! The Themes page and what it opens: the catalog of themes from the
//! release channel, importing a BetterDiscord or Vencord theme, the user's
//! own themes, and the theme editor.
//!
//! The user's own themes are theme files in the home's `themes` folder,
//! `local.<name>.theme.json`, with ids in the `local` namespace
//! ([`theme_import::LOCAL_NAMESPACE`]). An import or the editor writes
//! them, and the client loads them as the quick theme is loaded, from the
//! folder. One that isn't in use ends in `.off`.
//!
//! One theme is in use at a time: using a theme turns the others off,
//! installed or the user's own. The quick theme stays over all of them, and
//! plugins that also set colours stay as they are.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::{Map, Value as Json, json};

use super::{Effect, Manager, View, button, card, header, switch, text};
use crate::channel::ChannelPlugin;
use crate::home::Installed;
use crate::model::style::Mode;
use crate::model::{Card, Element, SURFACES};
use crate::store;
use crate::theme::{self, Theme};
use crate::theme_export;
use crate::theme_import::{self, Fetches, LOCAL_NAMESPACE};
use crate::theme_preview::{self, Preview};
use crate::tokens::{self, TokenKind};

/// The size a thumbnail is shown at.
const THUMB: (u32, u32) = (256, 160);

/// One of the user's own themes.
pub(super) struct LocalTheme {
    pub(super) id: String,
    pub(super) path: PathBuf,
    /// In use: its file doesn't end in `.off`.
    pub(super) on: bool,
    pub(super) theme: Option<Theme>,
}

/// What the client found under the user's click in inspect mode.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inspected {
    /// The tokens that drew the element, each with what it drew (`fill`,
    /// `text`, `border`).
    pub tokens: Vec<(String, String)>,
    /// The named surface the element is in, if the client knows one.
    pub surface: Option<String>,
    /// What the client couldn't tell, if anything.
    pub note: Option<String>,
}

/// Which of a theme's blocks the editor writes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditMode {
    Both,
    Dark,
    Light,
}

/// The editor's groups: a token group of the catalog, the palette, the
/// surfaces, or `shape` (radius, sizes, fonts, density).
const GROUPS: &[(&str, &str)] = &[
    ("palette", "Palette"),
    ("background", "Backgrounds"),
    ("text", "Text"),
    ("icon", "Icons"),
    ("interactive", "Rows and menus"),
    ("control", "Buttons"),
    ("input", "Fields and switches"),
    ("border", "Borders"),
    ("chat", "Chat"),
    ("container", "Modals, cards and toasts"),
    ("status", "Status"),
    ("scrollbar", "Scrollbars"),
    ("shape", "Corners, sizes and fonts"),
    ("surfaces", "Surfaces"),
];

/// The palette's colours and what each sets.
const PALETTE: &[(&str, &str)] = &[
    ("tertiary", "Server list and window frame"),
    ("secondary", "Channel list"),
    ("base", "Chat"),
    ("elevated", "Popouts, cards and modals"),
    ("accent", "Accent"),
    ("text", "Text"),
    ("muted", "Muted text"),
    ("border", "Borders"),
];

/// The theme the editor is working on.
pub(super) struct Editor {
    pub(super) id: String,
    /// The theme file, format 2.
    pub(super) json: Json,
    pub(super) mode: EditMode,
    pub(super) group: usize,
    /// What the user typed in a field that isn't a value yet, by element.
    pub(super) typed: BTreeMap<String, String>,
    pub(super) picked: Option<Inspected>,
    /// The text of the last export, to copy.
    pub(super) exported: Option<String>,
}

impl Editor {
    /// The block edits go to: the theme, or its `dark` or `light`.
    fn block_mut(&mut self) -> &mut Map<String, Json> {
        let root = self.json.as_object_mut().expect("a theme is an object");
        match self.mode {
            EditMode::Both => root,
            EditMode::Dark | EditMode::Light => {
                let key = if self.mode == EditMode::Dark {
                    "dark"
                } else {
                    "light"
                };
                let v = root.entry(key).or_insert_with(|| Json::Object(Map::new()));
                v.as_object_mut().expect("a mode's values are an object")
            }
        }
    }

    fn block(&self) -> Option<&Map<String, Json>> {
        let root = self.json.as_object()?;
        match self.mode {
            EditMode::Both => Some(root),
            EditMode::Dark => root.get("dark")?.as_object(),
            EditMode::Light => root.get("light")?.as_object(),
        }
    }

    /// The value of `key` in `section` of the block, as text.
    fn value(&self, section: &str, key: &str) -> String {
        match self
            .block()
            .and_then(|b| b.get(section))
            .and_then(|s| s.get(key))
        {
            Some(Json::String(s)) => s.clone(),
            Some(Json::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    }

    /// Set `key` in `section` of the block, or take it out with `None`.
    fn set(&mut self, section: &str, key: &str, value: Option<Json>) {
        let block = self.block_mut();
        let entry = block
            .entry(section)
            .or_insert_with(|| Json::Object(Map::new()));
        let map = entry.as_object_mut().expect("a section is an object");
        match value {
            Some(v) => {
                map.insert(key.to_string(), v);
            }
            None => {
                map.remove(key);
            }
        }
        if map.is_empty() {
            block.remove(section);
        }
    }

    /// The block's rule for `surface` with no state, made if it is missing.
    fn rule_mut(&mut self, surface: &str) -> &mut Map<String, Json> {
        let block = self.block_mut();
        let styles = block
            .entry("styles")
            .or_insert_with(|| Json::Array(Vec::new()))
            .as_array_mut()
            .expect("styles are an array");
        let at = styles
            .iter()
            .position(|r| r.get("select").and_then(Json::as_str) == Some(surface));
        let at = at.unwrap_or_else(|| {
            styles.push(json!({ "select": surface }));
            styles.len() - 1
        });
        styles[at].as_object_mut().expect("a rule is an object")
    }

    fn rule_value(&self, surface: &str, key: &str) -> Option<&Json> {
        self.block()?
            .get("styles")?
            .as_array()?
            .iter()
            .find(|r| r.get("select").and_then(Json::as_str) == Some(surface))?
            .get(key)
    }

    /// Drop rules that set nothing, and an empty `styles`.
    fn tidy_rules(&mut self) {
        let block = self.block_mut();
        if let Some(Json::Array(rules)) = block.get_mut("styles") {
            rules.retain(|r| r.as_object().is_some_and(|o| o.len() > 1));
            if rules.is_empty() {
                block.remove("styles");
            }
        }
    }

    fn name(&self) -> &str {
        self.json["name"].as_str().unwrap_or("Theme")
    }
}

/// A colour the user typed, in any CSS syntax a theme uses, as `#rrggbb[aa]`.
fn colour(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    crate::model::Color::parse(t)
        .filter(|_| t.starts_with('#'))
        .map(crate::model::Color::to_hex)
        .or_else(|| theme_import::css_colour(t))
}

impl Manager {
    // ---- the user's own themes ----

    /// The user's own themes in the home's `themes` folder.
    pub(super) fn local_themes(&self) -> Vec<LocalTheme> {
        let Ok(entries) = std::fs::read_dir(self.home.themes_dir()) else {
            return Vec::new();
        };
        let mut out: Vec<LocalTheme> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let prefix = format!("{LOCAL_NAMESPACE}.");
                let (stem, on) = match name.strip_suffix(".off") {
                    Some(s) => (s.to_string(), false),
                    None => (name.clone(), true),
                };
                let id = stem.strip_suffix(".theme.json")?.to_string();
                if !id.starts_with(&prefix) {
                    return None;
                }
                let theme = std::fs::read(e.path())
                    .ok()
                    .and_then(|b| theme::parse(&b).ok());
                Some(LocalTheme {
                    id,
                    path: e.path(),
                    on,
                    theme,
                })
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    fn local_theme(&self, id: &str) -> Option<LocalTheme> {
        self.local_themes().into_iter().find(|t| t.id == id)
    }

    /// Where the user's theme `id` is kept, in use or not.
    fn local_path(&self, id: &str, on: bool) -> PathBuf {
        let off = if on { "" } else { ".off" };
        self.home.themes_dir().join(format!("{id}.theme.json{off}"))
    }

    /// Write the user's theme `id`, keeping whether it is in use.
    fn write_local(&self, id: &str, bytes: &[u8]) -> Result<PathBuf> {
        let on = self.local_theme(id).is_none_or(|t| t.on);
        let path = self.local_path(id, on);
        std::fs::create_dir_all(self.home.themes_dir())?;
        std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }

    /// Put `id` in use, an installed theme or one of the user's own, and
    /// every other theme out of use.
    pub(super) fn use_theme(&mut self, id: &str) -> Result<Vec<Effect>> {
        self.set_theme_in_use(Some(id))
    }

    /// Take `id` out of use.
    pub(super) fn stop_theme(&mut self, id: &str) -> Result<Vec<Effect>> {
        let mut sync = Vec::new();
        if let Some(t) = self.local_theme(id) {
            if t.on {
                std::fs::rename(&t.path, self.local_path(id, false))?;
            }
        } else {
            self.home.set_enabled(id, false)?;
            sync.push(id.to_string());
        }
        Ok(vec![
            Effect::Sync {
                ids: sync,
                reload: false,
            },
            Effect::ThemesChanged,
        ])
    }

    fn set_theme_in_use(&mut self, id: Option<&str>) -> Result<Vec<Effect>> {
        let mut sync = Vec::new();
        for inst in self.home.installed().unwrap_or_default() {
            let is_theme = inst.manifest.as_ref().is_some_and(|m| m.theme);
            if !is_theme {
                continue;
            }
            let want = Some(inst.id.as_str()) == id;
            let on = inst.record.as_ref().is_some_and(|r| r.enabled);
            if want != on {
                self.home.set_enabled(&inst.id, want)?;
                sync.push(inst.id.clone());
            }
        }
        for t in self.local_themes() {
            let want = Some(t.id.as_str()) == id;
            if want != t.on {
                std::fs::rename(&t.path, self.local_path(&t.id, want))
                    .with_context(|| format!("renaming {}", t.path.display()))?;
            }
        }
        Ok(vec![
            Effect::Sync {
                ids: sync,
                reload: false,
            },
            Effect::ThemesChanged,
        ])
    }

    // ---- previews ----

    /// The thumbnails the panel shows now, as PNGs, by image id. The client
    /// registers each with the panel's images.
    pub fn images(&self) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut add = |id: &str, p: &Preview| {
            out.push((image_id(id, Mode::Dark), png(&p.dark)));
            if let Some(l) = &p.light {
                out.push((image_id(id, Mode::Light), png(l)));
            }
        };
        match &self.view {
            View::Catalog => {
                for (p, _) in self.catalog() {
                    if let Some(preview) = p.preview.clone().or_else(|| self.cached_preview(&p)) {
                        add(&p.id, &preview);
                    }
                }
            }
            View::Detail(id) => {
                if let Some(p) = self.preview_of(id) {
                    add(id, &p);
                }
            }
            View::Editor => {
                if let Some(e) = &self.editor
                    && let Ok(t) = theme::parse(&serde_json::to_vec(&e.json).unwrap_or_default())
                {
                    add(&e.id, &Preview::of_theme(&t));
                }
            }
            _ => {}
        }
        out
    }

    /// The thumbnail colours of theme `id`: the user's own, installed, or
    /// listed in the channel.
    fn preview_of(&self, id: &str) -> Option<Preview> {
        if let Some(t) = self.local_theme(id).and_then(|t| t.theme) {
            return Some(Preview::of_theme(&t));
        }
        if let Ok(Some(inst)) = self.home.get(id) {
            return inst
                .manifest
                .as_ref()
                .filter(|m| m.theme)
                .and_then(|_| inst.read_wasm().ok())
                .and_then(|b| theme::parse(&b).ok())
                .map(|t| Preview::of_theme(&t));
        }
        let (p, _) = self.catalog().into_iter().find(|(p, _)| p.id == id)?;
        p.preview.clone().or_else(|| self.cached_preview(&p))
    }

    /// Where the thumbnail colours of a listed file without them in the
    /// channel are kept, once its file was fetched.
    fn preview_path(&self, sha256: &str) -> PathBuf {
        self.home
            .root()
            .join("cache")
            .join("theme-previews")
            .join(format!("{sha256}.json"))
    }

    fn cached_preview(&self, p: &ChannelPlugin) -> Option<Preview> {
        let bytes = std::fs::read(self.preview_path(&p.sha256)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The themes the catalog lists without thumbnail colours, which an
    /// older channel doesn't carry: the client fetches each theme
    /// ([`crate::store::download`]) and passes it to
    /// [`Manager::theme_fetched`].
    pub fn previews_wanted(&self) -> Vec<String> {
        if !matches!(self.view, View::Catalog) {
            return Vec::new();
        }
        self.catalog()
            .into_iter()
            .filter(|(p, _)| p.preview.is_none() && self.cached_preview(p).is_none())
            .map(|(p, _)| p.id)
            .collect()
    }

    /// A theme of the catalog's was fetched for its thumbnail: keep its
    /// thumbnail colours.
    pub fn theme_fetched(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        let (p, _) = self
            .catalog()
            .into_iter()
            .find(|(p, _)| p.id == id)
            .with_context(|| format!("{id} isn't listed"))?;
        let t = theme::parse(bytes)?;
        let path = self.preview_path(&p.sha256);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, serde_json::to_vec(&Preview::of_theme(&t))?)?;
        Ok(())
    }

    /// The thumbnails of a theme, as image elements.
    fn thumbnails(&self, id: &str, el: &mut Vec<Element>) {
        let Some(p) = self.preview_of(id) else {
            return;
        };
        el.push(image(id, Mode::Dark));
        if p.light.is_some() {
            el.push(image(id, Mode::Light));
        }
    }

    // ---- the Themes page ----

    /// What the Themes page adds under the installed themes' cards.
    pub(super) fn themes_page(&self, el: &mut Vec<Element>) {
        let local = self.local_themes();
        if !local.is_empty() {
            el.push(Element::Heading {
                text: "Your themes".into(),
            });
            let cards = local.iter().map(local_card).collect();
            el.push(Element::Cards { cards });
        }
        el.push(Element::Separator);
        el.push(button("themes-browse", "Browse themes", false));
        el.push(button(
            "themes-import",
            "Import a BetterDiscord or Vencord theme",
            false,
        ));
        el.push(button("themes-new", "Make a theme", false));
    }

    /// The themes the release channel lists, rekindle's and the community
    /// index's, newest version each, with who it is by.
    pub(super) fn catalog(&self) -> Vec<(ChannelPlugin, String)> {
        let mut out: Vec<(ChannelPlugin, String)> = store::first_party(&self.home)
            .into_iter()
            .map(|(p, _)| (p, "rekindle".to_string()))
            .chain(
                store::list(&self.home)
                    .into_iter()
                    .map(|i| (i.entry.plugin, i.entry.author)),
            )
            .filter(|(p, _)| p.preview.is_some() || p.url.ends_with(".theme.json"))
            .collect();
        out.sort_by_key(|a| a.0.name.to_lowercase());
        out
    }

    pub(super) fn catalog_view(&self, el: &mut Vec<Element>) {
        let items = self.catalog();
        el.push(header(
            "Browse themes".into(),
            format!("{} from rekindle and its community index", items.len()),
            None,
            None,
        ));
        if items.is_empty() {
            el.push(text(
                "Nothing to show yet. Check for updates in Settings to fetch the list.",
            ));
            return;
        }
        let installed: BTreeMap<String, Installed> = self
            .home
            .installed()
            .unwrap_or_default()
            .into_iter()
            .map(|i| (i.id.clone(), i))
            .collect();
        for (p, author) in &items {
            if p.preview.is_some() || self.cached_preview(p).is_some() {
                el.push(image(&p.id, Mode::Dark));
            }
            let first_party = author == "rekindle";
            let (state, action) = match installed.get(&p.id) {
                Some(i) if i.is_ready() => ("In use", None),
                Some(_) => ("Installed", Some((format!("use:{}", p.id), "Use"))),
                None if first_party => ("", Some((format!("add:{}", p.id), "Install"))),
                None => ("", Some((format!("get:{}", p.id), "Install…"))),
            };
            el.push(Element::Cards {
                cards: vec![card(
                    &p.id,
                    &p.name,
                    Self::listed_meta(p, &format!("by {author}")),
                    &p.description,
                    state,
                    action,
                )],
            });
        }
    }

    /// A theme's page in the catalog or among the installed ones: its
    /// thumbnails and what can be done with it.
    pub(super) fn theme_extras(&self, id: &str, installed: bool, el: &mut Vec<Element>) {
        self.thumbnails(id, el);
        if installed {
            let in_use = self
                .home
                .get(id)
                .ok()
                .flatten()
                .is_some_and(|i| i.is_ready());
            if !in_use {
                el.push(button(format!("use:{id}"), "Use this theme", false));
            }
            el.push(button(format!("edit:{id}"), "Edit a copy", false));
        }
    }

    /// The page of one of the user's own themes.
    pub(super) fn local_detail(&self, t: &LocalTheme, el: &mut Vec<Element>) {
        let (name, version, description) = t.theme.as_ref().map_or_else(
            || (t.id.clone(), String::new(), String::new()),
            |th| (th.name.clone(), th.version.clone(), th.description.clone()),
        );
        el.push(header(
            format!("{name} {version}").trim().to_string(),
            "Your theme, kept in rekindle's themes folder".into(),
            Some(switch(format!("on:{}", t.id), t.on)),
            Some((format!("edit:{}", t.id), "Edit")),
        ));
        if t.theme.is_none() {
            el.push(text("This file doesn't load as a theme any more."));
        }
        if !description.is_empty() {
            el.push(text(description));
        }
        self.thumbnails(&t.id, el);
        if let Some((id, lines)) = &self.import_report
            && *id == t.id
        {
            el.push(Element::Heading {
                text: "What the import carried over".into(),
            });
            el.extend(lines.iter().cloned().map(text));
        }
        el.push(button(
            format!("export-json:{}", t.id),
            "Export as .theme.json",
            false,
        ));
        el.push(button(
            format!("export-css:{}", t.id),
            "Export as .theme.css",
            false,
        ));
        el.push(button(format!("delete-local:{}", t.id), "Delete", true));
    }

    // ---- importing ----

    pub(super) fn import_view(&self, el: &mut Vec<Element>) {
        el.push(header(
            "Import a theme".into(),
            "From BetterDiscord or Vencord".into(),
            None,
            None,
        ));
        el.push(text(
            "Paste a theme's CSS, or the https link to its .theme.css file. rekindle fetches the stylesheets the theme imports and reads the colours it sets. Discord's web classes don't exist in this client, so rules on them are left out, and the page after the import lists what didn't carry over.",
        ));
        el.push(Element::TextInput {
            id: "import-css".into(),
            label: "CSS or link".into(),
            value: self.import_text.clone(),
            placeholder: "/** @name ... */ or https://...".into(),
            multiline: true,
        });
        el.push(button("import-run", "Import", false));
    }

    /// The stylesheets of an import were fetched ([`Effect::Import`]):
    /// make the theme, keep it among the user's own, use it and open its
    /// page with what didn't carry over.
    pub fn imported(&mut self, text: &str, fetched: &Fetches) -> Vec<Effect> {
        self.notice = None;
        let result = (|| -> Result<Vec<Effect>> {
            let i = theme_import::import_with(text, fetched)?;
            let id = i.id().to_string();
            self.write_local(&id, &i.bytes())?;
            self.import_report = Some((id.clone(), i.report.lines()));
            self.import_text.clear();
            self.view = View::Detail(id.clone());
            self.notice = Some(format!("Imported {}. It's in use.", i.report.name));
            self.use_theme(&id)
        })();
        self.or_notice(result)
    }

    // ---- the editor ----

    /// Open the editor on the user's theme `id`, or on a copy of the
    /// installed or listed theme `id`, which becomes one of the user's.
    pub(super) fn edit(&mut self, id: &str) -> Result<Vec<Effect>> {
        let (local_id, json) = if let Some(t) = self.local_theme(id) {
            let bytes = std::fs::read(&t.path)?;
            (t.id, serde_json::from_slice::<Json>(&bytes)?)
        } else {
            let inst = self
                .home
                .get(id)?
                .with_context(|| format!("{id} is not installed"))?;
            let bytes = inst.read_wasm()?;
            let t = theme::parse(&bytes)?;
            let mut json: Json = serde_json::from_str(&theme_export::to_json(&bytes)?.text)?;
            let copy = self.free_id(&theme_import::slug(&format!("{} copy", t.name)));
            json["id"] = json!(copy);
            json["name"] = json!(format!("{} (copy)", t.name));
            json.as_object_mut().map(|o| o.remove("updates"));
            let bytes = serde_json::to_vec_pretty(&json)?;
            self.write_local(&copy, &bytes)?;
            (copy, json)
        };
        self.open_editor(&local_id, json)
    }

    /// Start a new theme of the user's, with nothing set.
    pub(super) fn new_theme(&mut self) -> Result<Vec<Effect>> {
        let id = self.free_id("my-theme");
        let json = json!({
            "rekindle-theme": theme::FORMAT,
            "id": id,
            "name": "My theme",
            "version": "1.0.0",
        });
        self.write_local(&id, &serde_json::to_vec_pretty(&json)?)?;
        self.open_editor(&id, json)
    }

    fn open_editor(&mut self, id: &str, json: Json) -> Result<Vec<Effect>> {
        self.editor = Some(Editor {
            id: id.to_string(),
            json,
            mode: EditMode::Both,
            group: 0,
            typed: BTreeMap::new(),
            picked: None,
            exported: None,
        });
        self.view = View::Editor;
        // Edits show as they are made, so the theme is in use.
        self.use_theme(id)
    }

    /// `local.<slug>`, or `local.<slug>-2` and on if that is taken.
    fn free_id(&self, slug: &str) -> String {
        let taken: Vec<String> = self.local_themes().into_iter().map(|t| t.id).collect();
        let base = format!("{LOCAL_NAMESPACE}.{slug}");
        (1..=u32::MAX)
            .map(|n| {
                if n == 1 {
                    base.clone()
                } else {
                    format!("{base}-{n}")
                }
            })
            .find(|id| !taken.contains(id))
            .expect("an unused id")
    }

    /// Whether the client can tell what drew an element the user clicks
    /// ([`Effect::Inspect`]).
    pub fn set_inspect_supported(&mut self, on: bool) {
        self.inspect_supported = on;
    }

    /// The client's current value of each token, shown in the editor's
    /// empty fields.
    pub fn set_client_tokens(&mut self, values: BTreeMap<String, String>) {
        self.client_tokens = values;
    }

    /// Whether the editor is open, so the client can keep the values in its
    /// fields' placeholders current.
    pub fn editor_open(&self) -> bool {
        matches!(self.view, View::Editor)
    }

    /// The client found what drew the element the user clicked: the
    /// editor shows those tokens first.
    pub fn inspected(&mut self, found: Inspected) {
        if let Some(e) = &mut self.editor {
            e.picked = Some(found);
            e.typed.clear();
            self.view = View::Editor;
            self.notice = None;
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the editor's page top to bottom: its picture, mode, pick, group and export"
    )]
    pub(super) fn editor_view(&self, el: &mut Vec<Element>) {
        let Some(e) = &self.editor else {
            el.push(text("Nothing is being edited."));
            return;
        };
        el.push(header(
            format!("Edit {}", e.name()),
            "Changes show in the client as you make them".into(),
            None,
            None,
        ));
        // What the user picked in the client first, where a modal shows
        // it without scrolling.
        if let Some(p) = &e.picked {
            el.push(Element::Heading {
                text: "Picked in the client".into(),
            });
            let mut line = match &p.surface {
                Some(s) => format!("In {s}."),
                None => String::new(),
            };
            if p.tokens.is_empty() {
                line.push_str(" No token of rekindle's drew it.");
            }
            if let Some(n) = &p.note {
                line.push(' ');
                line.push_str(n);
            }
            if !line.trim().is_empty() {
                el.push(text(line.trim().to_string()));
            }
            for (token, role) in &p.tokens {
                self.token_field(e, token, Some(role), el);
            }
            if let Some(s) = &p.surface {
                Self::surface_fields(e, s, el);
            }
        }
        el.push(image(&e.id, Mode::Dark));
        el.push(Element::TextInput {
            id: "editor-name".into(),
            label: "Name".into(),
            value: e.name().to_string(),
            placeholder: "My theme".into(),
            multiline: false,
        });
        el.push(Element::Select {
            id: "editor-mode".into(),
            label: "Values for".into(),
            options: vec![
                "Dark and light".into(),
                "Dark only".into(),
                "Light only".into(),
            ],
            selected: match e.mode {
                EditMode::Both => 0,
                EditMode::Dark => 1,
                EditMode::Light => 2,
            },
        });
        // Inspect mode.
        if self.inspect_supported {
            el.push(button(
                "editor-inspect",
                "Pick an element in the client",
                false,
            ));
        } else {
            el.push(text(
                "Picking an element by clicking it is on desktop only. A tap on a phone reaches rekindle only on the elements the client takes presses on, so most backgrounds can't be picked. Find the colour in the groups below.",
            ));
        }
        el.push(Element::Select {
            id: "editor-group".into(),
            label: "Group".into(),
            options: GROUPS.iter().map(|(_, l)| (*l).to_string()).collect(),
            selected: e.group as u32,
        });
        let (group, _) = GROUPS[e.group.min(GROUPS.len() - 1)];
        match group {
            "palette" => {
                el.push(text(
                    "Eight colours that set every surface, accent and text token. A token set in its own group wins over them.",
                ));
                for (k, label) in PALETTE {
                    el.push(Element::TextInput {
                        id: format!("pal:{k}"),
                        label: (*label).to_string(),
                        value: e
                            .typed
                            .get(&format!("pal:{k}"))
                            .cloned()
                            .unwrap_or_else(|| e.value("palette", k)),
                        placeholder: "#rrggbb".into(),
                        multiline: false,
                    });
                }
            }
            "surfaces" => {
                for s in SURFACES {
                    el.push(Element::Heading { text: s.into() });
                    Self::surface_fields(e, s, el);
                }
            }
            group => {
                let shape = ["radius", "size", "font", "density"];
                for (info, _) in tokens::default_tokens() {
                    let mine = if group == "shape" {
                        shape.contains(&info.group.as_str())
                    } else {
                        info.group == group
                    };
                    if mine {
                        self.token_field(e, &info.name, None, el);
                    }
                }
            }
        }
        el.push(Element::Separator);
        el.push(button("editor-export-json", "Export as .theme.json", false));
        el.push(button("editor-export-css", "Export as .theme.css", false));
        if let Some(x) = &e.exported {
            el.push(Element::TextInput {
                id: "export-text".into(),
                label: "Exported".into(),
                value: x.clone(),
                placeholder: String::new(),
                multiline: true,
            });
        }
    }

    fn token_field(&self, e: &Editor, token: &str, role: Option<&str>, el: &mut Vec<Element>) {
        let id = format!("tok:{token}");
        let label = match role {
            Some(r) => format!("{token} ({r})"),
            None => token.to_string(),
        };
        el.push(Element::TextInput {
            value: e
                .typed
                .get(&id)
                .cloned()
                .unwrap_or_else(|| e.value("tokens", token)),
            placeholder: self
                .client_tokens
                .get(token)
                .cloned()
                .unwrap_or_else(|| "the client's own".into()),
            id,
            label,
            multiline: false,
        });
    }

    fn surface_fields(e: &Editor, s: &str, el: &mut Vec<Element>) {
        let bg = format!("sbg:{s}");
        el.push(Element::TextInput {
            value: e.typed.get(&bg).cloned().unwrap_or_else(|| {
                e.rule_value(s, "background")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string()
            }),
            id: bg,
            label: format!("{s} background"),
            placeholder: "#rrggbb".into(),
            multiline: false,
        });
        let radius = format!("srad:{s}");
        el.push(Element::TextInput {
            value: e.typed.get(&radius).cloned().unwrap_or_else(|| {
                e.rule_value(s, "radius")
                    .and_then(Json::as_f64)
                    .map(|r| r.to_string())
                    .unwrap_or_default()
            }),
            id: radius,
            label: format!("{s} corner radius"),
            placeholder: "px".into(),
            multiline: false,
        });
        el.push(Element::Toggle {
            id: format!("shide:{s}"),
            label: format!("Hide {s}"),
            value: e
                .rule_value(s, "hidden")
                .and_then(Json::as_bool)
                .unwrap_or(false),
        });
    }

    /// A typed value of the editor's: `tok:`, `pal:`, `sbg:` or `srad:`.
    /// A value that reads is saved and shown at once.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per kind of field, each reading its value its own way"
    )]
    pub(super) fn editor_input(&mut self, element: &str, value: &str) -> Result<Vec<Effect>> {
        let Some(e) = &mut self.editor else {
            return Ok(Vec::new());
        };
        if element == "editor-name" {
            if value.trim().is_empty() {
                return Ok(Vec::new());
            }
            e.json["name"] = json!(value.trim());
            return self.save_editor();
        }
        let (kind, key) = element.split_once(':').unwrap_or(("", ""));
        let empty = value.trim().is_empty();
        let ok = match kind {
            "tok" => {
                let info = tokens::default_tokens()
                    .into_iter()
                    .map(|(i, _)| i)
                    .find(|i| i.name == key)
                    .with_context(|| format!("rekindle has no token `{key}`"))?;
                let v = if empty {
                    Some(None)
                } else {
                    match info.kind {
                        TokenKind::Color => colour(value).map(|c| Some(json!(c))),
                        TokenKind::Length => value
                            .trim()
                            .trim_end_matches("px")
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|n| {
                                info.range.is_none_or(|(lo, hi)| {
                                    (f64::from(lo)..=f64::from(hi)).contains(n)
                                })
                            })
                            .map(|n| Some(json!(n))),
                        TokenKind::Font => Some(Some(json!(value.trim()))),
                        TokenKind::Choice => info
                            .choices
                            .contains(&value.trim().to_string())
                            .then(|| Some(json!(value.trim()))),
                    }
                };
                v.map(|v| e.set("tokens", key, v)).is_some()
            }
            "pal" => {
                let v = if empty {
                    Some(None)
                } else {
                    colour(value).map(|c| Some(json!(c)))
                };
                v.map(|v| e.set("palette", key, v)).is_some()
            }
            "sbg" => {
                let v = if empty {
                    Some(None)
                } else {
                    colour(value).map(Some)
                };
                v.map(|v| {
                    let rule = e.rule_mut(key);
                    match v {
                        Some(c) => rule.insert("background".into(), json!(c)),
                        None => rule.remove("background"),
                    };
                    e.tidy_rules();
                })
                .is_some()
            }
            "srad" => {
                let v = if empty {
                    Some(None)
                } else {
                    value
                        .trim()
                        .trim_end_matches("px")
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|n| (0.0..=999.0).contains(n))
                        .map(Some)
                };
                v.map(|v| {
                    let rule = e.rule_mut(key);
                    match v {
                        Some(n) => rule.insert("radius".into(), json!(n)),
                        None => rule.remove("radius"),
                    };
                    e.tidy_rules();
                })
                .is_some()
            }
            _ => return Ok(Vec::new()),
        };
        if ok {
            e.typed.remove(element);
            self.save_editor()
        } else {
            e.typed.insert(element.to_string(), value.to_string());
            Ok(Vec::new())
        }
    }

    /// A switch of the editor's: `shide:<surface>`.
    pub(super) fn editor_toggle(&mut self, surface: &str, on: bool) -> Result<Vec<Effect>> {
        let Some(e) = &mut self.editor else {
            return Ok(Vec::new());
        };
        let rule = e.rule_mut(surface);
        if on {
            rule.insert("hidden".into(), json!(true));
        } else {
            rule.remove("hidden");
        }
        e.tidy_rules();
        self.save_editor()
    }

    pub(super) fn editor_select(&mut self, element: &str, i: u32) {
        if let Some(e) = &mut self.editor {
            match element {
                "editor-mode" => {
                    e.mode = match i {
                        1 => EditMode::Dark,
                        2 => EditMode::Light,
                        _ => EditMode::Both,
                    };
                }
                _ => e.group = (i as usize).min(GROUPS.len() - 1),
            }
            e.typed.clear();
        }
    }

    /// Write the editor's theme to its file, which the client reloads.
    fn save_editor(&mut self) -> Result<Vec<Effect>> {
        let Some(e) = &mut self.editor else {
            return Ok(Vec::new());
        };
        // Empty `dark` and `light` blocks are left out.
        if let Some(o) = e.json.as_object_mut() {
            for k in ["dark", "light"] {
                if o.get(k)
                    .and_then(Json::as_object)
                    .is_some_and(Map::is_empty)
                {
                    o.remove(k);
                }
            }
        }
        let bytes = serde_json::to_vec_pretty(&e.json)?;
        theme::parse(&bytes).context("the theme")?;
        let id = e.id.clone();
        self.write_local(&id, &bytes)?;
        Ok(vec![Effect::ThemesChanged])
    }

    /// Export the theme `id` (the user's, or installed) as `.theme.json` or
    /// `.theme.css` into the home's `themes/exports` folder.
    pub(super) fn export(&mut self, id: &str, css: bool) -> Result<Vec<Effect>> {
        let bytes = match self.local_theme(id) {
            Some(t) => std::fs::read(&t.path)?,
            None => self
                .home
                .get(id)?
                .with_context(|| format!("{id} isn't a theme here"))?
                .read_wasm()?,
        };
        let t = theme::parse(&bytes)?;
        let e = if css {
            theme_export::to_css(&t)
        } else {
            theme_export::to_json(&bytes)?
        };
        let dir = self.home.themes_dir().join("exports");
        std::fs::create_dir_all(&dir)?;
        let name = id.strip_prefix("local.").unwrap_or(id);
        let ext = if css { "theme.css" } else { "theme.json" };
        let path = dir.join(format!("{name}.{ext}"));
        std::fs::write(&path, &e.text).with_context(|| format!("writing {}", path.display()))?;
        let mut notice = format!("Saved {}.", path.display());
        for d in &e.dropped {
            notice.push(' ');
            notice.push_str(d);
        }
        self.notice = Some(notice);
        if let Some(ed) = self.editor.as_mut().filter(|ed| ed.id == id) {
            ed.exported = Some(e.text);
        }
        Ok(Vec::new())
    }

    pub(super) fn delete_local(&mut self, id: &str) -> Result<Vec<Effect>> {
        let t = self
            .local_theme(id)
            .with_context(|| format!("{id} isn't one of your themes"))?;
        std::fs::remove_file(&t.path)?;
        if self.editor.as_ref().is_some_and(|e| e.id == id) {
            self.editor = None;
        }
        self.view = View::List(super::List::Themes);
        self.list = Some(super::List::Themes);
        self.notice = Some(format!(
            "Deleted {}.",
            t.theme.map_or_else(|| id.to_string(), |t| t.name)
        ));
        Ok(vec![Effect::ThemesChanged])
    }

    /// Whether `id` is a theme: the user's, or an installed or listed one.
    pub(super) fn is_theme(&self, id: &str) -> bool {
        id.starts_with("local.")
            || self
                .home
                .get(id)
                .ok()
                .flatten()
                .and_then(|i| i.manifest)
                .is_some_and(|m| m.theme)
            || self.catalog().iter().any(|(p, _)| p.id == id)
    }
}

/// The image id of a theme's thumbnail.
fn image_id(theme: &str, mode: Mode) -> String {
    format!("theme-preview:{theme}:{}", mode.as_str())
}

fn image(theme: &str, mode: Mode) -> Element {
    Element::Image {
        image: image_id(theme, mode),
        width: THUMB.0,
        height: THUMB.1,
    }
}

/// A thumbnail as a PNG, each pixel drawn as a square of [`SCALE`], so a
/// client that smooths a picture as it scales it keeps the edges.
fn png(p: &theme_preview::Palette) -> Vec<u8> {
    theme_preview::png(&theme_preview::render(p).scaled(SCALE))
}

const SCALE: u32 = 3;

fn local_card(t: &LocalTheme) -> Card {
    let (name, version, description) = t.theme.as_ref().map_or_else(
        || (t.id.clone(), "?".to_string(), String::new()),
        |th| (th.name.clone(), th.version.clone(), th.description.clone()),
    );
    let action = if t.on {
        (format!("disable:{}", t.id), "Stop using")
    } else {
        (format!("enable:{}", t.id), "Use")
    };
    card(
        &t.id,
        &name,
        format!("{version} · yours"),
        &description,
        if t.on { "In use" } else { "" },
        Some(action),
    )
}

/// What a theme the user typed into the import field is: CSS, or a link to
/// fetch first.
pub fn import_link(text: &str) -> Option<&str> {
    let t = text.trim();
    (t.starts_with("https://") && !t.contains(char::is_whitespace)).then_some(t)
}
