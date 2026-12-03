//! The [`ClientBackend`] the plugin runtime drives inside the client.
//!
//! [`DetourBackend`] holds what plugins contributed and hands it to the
//! detours that put it on screen: theme colours to [`ThemeState`] (the theme
//! detour and framework recolouring read it), commands and chat-bar buttons
//! to the [`Driver`](crate::Driver), which publishes them, and menu rows,
//! profile sections, panels, modals and toasts straight to
//! `rekindle-ui-hook`. Overlay sprites go to [`OverlayState`], and the
//! styles of named surfaces to [`SurfaceStyles`], which the host puts on a
//! client's wire.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rekindle_plugin_host::api;
use rekindle_plugin_host::backend::cache::CacheStore;
use rekindle_plugin_host::backend::{ClientBackend, lowered};
use rekindle_plugin_host::model::{
    Action, ActionError, Element, Icon, OverlaySprite, Panel, Platform, SLOT_CHANNEL_MENU,
    SLOT_CHANNEL_TOOLBAR, SLOT_CHAT_BAR_BUTTON, SLOT_EXPRESSION_PICKER_TAB, SLOT_GUILD_MENU,
    SLOT_MESSAGE_MENU, SLOT_PROFILE_SECTION, SLOT_USER_AREA_BUTTON, SLOT_USER_MENU, SlotError,
    SlotItem, StyleRule, SurfaceStyle, ThemeValue, Tint, ToastKind, TreeRoot, Tweak, TweakError,
    UiError, UiOp,
};
use rekindle_plugin_host::tokens::{self, ThemeError, TokenInfo};
use rekindle_ui_hook::registry::Surfaces;
use rekindle_ui_hook::{Button, MenuItem, MenuKind, PanelItem, ProfileSectionItem};

use crate::convert::{glyph, lines_of, widgets_of};
use crate::key;
use crate::overlay::OverlayState;
use crate::theme::ThemeState;

/// A command a plugin registered, with its routing key.
#[derive(Clone)]
pub(crate) struct CommandReg {
    pub(crate) plugin: String,
    pub(crate) key: String,
    pub(crate) title: String,
}

/// The state the [`Driver`](crate::Driver) shares with the backend.
#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) theme: Arc<Mutex<ThemeState>>,
    pub(crate) commands: Arc<Mutex<Vec<CommandReg>>>,
    /// Chat-bar buttons, as (plugin, button).
    pub(crate) buttons: Arc<Mutex<Vec<(String, Button)>>>,
    /// The plugins' tabs in the client's emoji picker, in the order they
    /// were added. `None` when the host draws none.
    pub(crate) picker_tabs: Arc<Mutex<Option<Vec<PickerTab>>>>,
    pub(crate) overlay: Arc<Mutex<OverlayState>>,
    pub(crate) surfaces: Arc<Mutex<SurfaceStyles>>,
    /// Slash commands, as (plugin, command). `None` when the host runs
    /// none.
    pub(crate) slash: Arc<Mutex<Option<SlashCommands>>>,
    /// The client's elements by name, and what the plugins did to them.
    pub(crate) elements: Arc<Mutex<rekindle_plugin_host::model::NamedElements>>,
}

/// A plugin's tab in the client's emoji picker. Its body is the plugin's
/// panel with the tab's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerTab {
    pub plugin: String,
    pub id: String,
    pub title: String,
}

/// The plugins' slash commands, as (plugin, command).
pub(crate) type SlashCommands = Vec<(String, rekindle_plugin_host::api::SlashCommand)>;

/// The plugins' styles for the client's named surfaces
/// (`theming.set-surface`).
#[derive(Default)]
pub(crate) struct SurfaceStyles {
    /// The surfaces this build can restyle. Empty when it can restyle none.
    pub(crate) available: Vec<String>,
    /// Per surface, (plugin, style) in the order they were set. The last
    /// one applies.
    pub(crate) styles: BTreeMap<String, Vec<(String, SurfaceStyle)>>,
    /// The platform whose support table the plugins' style rules are
    /// reduced to. `None` when the host draws no style rules.
    pub(crate) platform: Option<Platform>,
    /// Each plugin's style rules, in the order the plugins set them.
    pub(crate) rules: Vec<(String, Vec<StyleRule>)>,
    /// Each theme's background image, icons and sounds, in the same order.
    pub(crate) assets: Vec<(String, rekindle_plugin_host::model::assets::ThemeAssets)>,
    /// Each theme's post-processing effects, already reduced to this
    /// platform, in the order they were set.
    pub(crate) effects: Vec<(String, Vec<rekindle_plugin_host::model::effects::Effect>)>,
    /// Each plugin's corner radius scale, the last set last.
    pub(crate) radius_scales: Vec<(String, f32)>,
    /// Font files plugins and themes registered: (plugin, family, bytes).
    pub(crate) fonts: Vec<(String, String, std::sync::Arc<[u8]>)>,
}

impl SurfaceStyles {
    fn update(&mut self, plugin: &str, op: UiOp) -> Result<(), UiError> {
        match op {
            UiOp::SetSurface { surface, style } => {
                if self.available.is_empty() {
                    return Err(UiError::Unavailable);
                }
                if !self.available.contains(&surface) {
                    return Err(UiError::NotFound);
                }
                let stack = self.styles.entry(surface).or_default();
                stack.retain(|(p, _)| p != plugin);
                stack.push((plugin.to_string(), style));
                Ok(())
            }
            UiOp::ResetSurface { surface } => {
                if let Some(stack) = self.styles.get_mut(&surface) {
                    stack.retain(|(p, _)| p != plugin);
                }
                self.styles.retain(|_, s| !s.is_empty());
                Ok(())
            }
            UiOp::SetRadiusScale { scale } => {
                if self.platform.is_none() {
                    return Err(UiError::Unavailable);
                }
                self.radius_scales.retain(|(p, _)| p != plugin);
                if let Some(s) = scale {
                    self.radius_scales.push((plugin.to_string(), s));
                }
                Ok(())
            }
            UiOp::SetThemeAssets { assets } => {
                if self.platform.is_none() {
                    return Err(UiError::Unavailable);
                }
                self.assets.retain(|(p, _)| p != plugin);
                if !assets.is_empty() {
                    self.assets.push((plugin.to_string(), assets));
                }
                Ok(())
            }
            UiOp::SetEffects { effects } => {
                if self.platform.is_none() {
                    return Err(UiError::Unavailable);
                }
                self.effects.retain(|(p, _)| p != plugin);
                if !effects.is_empty() {
                    self.effects.push((plugin.to_string(), effects));
                }
                Ok(())
            }
            UiOp::SetStyles { rules } => {
                if self.platform.is_none() {
                    return Err(UiError::Unavailable);
                }
                self.rules.retain(|(p, _)| p != plugin);
                if !rules.is_empty() {
                    self.rules.push((plugin.to_string(), rules));
                }
                Ok(())
            }
            _ => Err(UiError::Unavailable),
        }
    }

    fn plugin_unloaded(&mut self, plugin: &str) {
        for stack in self.styles.values_mut() {
            stack.retain(|(p, _)| p != plugin);
        }
        self.styles.retain(|_, s| !s.is_empty());
        self.rules.retain(|(p, _)| p != plugin);
        self.assets.retain(|(p, _)| p != plugin);
        self.effects.retain(|(p, _)| p != plugin);
        self.radius_scales.retain(|(p, _)| p != plugin);
    }

    /// The style that applies to each surface a plugin restyled.
    pub(crate) fn applied(&self) -> Vec<(String, SurfaceStyle)> {
        self.styles
            .iter()
            .filter_map(|(s, stack)| stack.last().map(|(_, style)| (s.clone(), *style)))
            .collect()
    }
}

/// The client's cache store, when the host reads client state from one.
static CACHE: Mutex<Option<Arc<CacheStore>>> = Mutex::new(None);

/// Answer the plugins' `client-state` queries from `store`, the client's
/// cache store, from now on.
pub fn read_cache(store: CacheStore) {
    *CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(store));
}

/// A setting's value by its `my-setting` key, read from the client's cache
/// store, for a platform whose [`OwnSettings`] reads it there.
pub fn cached_setting(key: &str) -> Option<String> {
    cache()?.my_setting(key)
}

pub(crate) fn cache() -> Option<Arc<CacheStore>> {
    CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// A message the client shows, as the platform reads it from the screen:
/// its content and its author's name.
pub type ShownMessage = fn(u64) -> Option<(String, String)>;

static SHOWN: Mutex<Option<ShownMessage>> = Mutex::new(None);

/// Answer a query for a message the store doesn't hold yet from what the
/// client shows, with `read`. The client writes a new message to its store
/// a few seconds after it shows it, so without this an edit or a delete
/// that soon after has no earlier copy for the plugins.
pub fn read_shown(read: ShownMessage) {
    *SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(read);
}

/// Message `id` as the client shows it in `channel`, the channel open.
fn shown_message(cache: &CacheStore, channel: u64, id: u64) -> Option<api::Message> {
    use rekindle_plugin_host::backend::gateway::{convert, wire};
    let read = (*SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))?;
    let (guild, open) = cache.selection()?;
    if open != Some(channel) {
        return None;
    }
    let (content, author) = read(id)?;
    let m: wire::Message = serde_json::from_value(serde_json::json!({
        "id": id.to_string(),
        "channel_id": channel.to_string(),
        "content": content,
        "author": {"id": "0", "username": author},
    }))
    .ok()?;
    Some(convert::message(
        &m,
        guild,
        None,
        &|_, _| author.clone(),
        &|_, _| None,
    ))
}

/// What the client shows as selected, read by the platform when a plugin
/// asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveSelection {
    /// The guild open, or `None` for the DM list.
    pub guild: Option<u64>,
    /// The channel or DM open, or `None` when none is.
    pub channel: Option<u64>,
    /// The open channel's name, without its `#` or `@`.
    pub channel_name: Option<String>,
    /// The open guild's name.
    pub guild_name: Option<String>,
}

/// The user's own settings, as the platform reads and writes them in the
/// client: `client-state.my-setting` and `presence.set-activity-sharing`.
#[derive(Clone, Copy)]
pub struct OwnSettings {
    /// A setting's value by its `my-setting` key, read from the client.
    pub read: fn(&str) -> Option<String>,
    /// Turn "Share my activity" on or off in the client.
    pub set_activity_sharing: fn(bool) -> Result<(), String>,
}

static OWN_SETTINGS: Mutex<Option<OwnSettings>> = Mutex::new(None);

/// The feature a platform with [`OwnSettings`] reports.
const SET_ACTIVITY_SHARING: &str = "presence.set-activity-sharing";

/// Answer `my-setting` and `set-activity-sharing` with `s` from now on.
pub fn own_settings(s: OwnSettings) {
    *OWN_SETTINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(s);
}

fn settings_access() -> Option<OwnSettings> {
    *OWN_SETTINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

static USER_AREA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The platform draws `user-area.button` items (`Extension::user_area_buttons`)
/// and reports their clicks as `Click::Slot`. Before the plugins start.
pub fn draw_user_area(on: bool) {
    USER_AREA.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn user_area_drawn() -> bool {
    USER_AREA.load(std::sync::atomic::Ordering::Relaxed)
}

static CHANNEL_TOOLBAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The platform draws `channel.toolbar` items
/// (`Driver::channel_toolbar_buttons`) and reports their clicks as
/// `Click::Slot`, whose target is the channel open. Before the plugins
/// start.
pub fn draw_channel_toolbar(on: bool) {
    CHANNEL_TOOLBAR.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn channel_toolbar_drawn() -> bool {
    CHANNEL_TOOLBAR.load(std::sync::atomic::Ordering::Relaxed)
}

/// The platform's reader of the selection, when it has one.
static SELECTION: Mutex<Option<fn() -> LiveSelection>> = Mutex::new(None);

/// Answer `get-selection` with `read`, called on every query, from now on.
/// `get-channel` and `get-guild` for the selected channel and guild come
/// from it too, when the client's cache store doesn't have them.
pub fn read_selection(read: fn() -> LiveSelection) {
    *SELECTION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(read);
}

pub(crate) fn live_selection() -> Option<LiveSelection> {
    let read = (*SELECTION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))?;
    Some(read())
}

/// The selected channel as a channel record, if it is `id` and its name is
/// known. A channel outside a guild is given kind 1 (a DM).
fn live_channel(id: u64) -> Option<api::Channel> {
    let s = live_selection()?;
    (s.channel == Some(id)).then_some(())?;
    Some(api::Channel {
        id,
        kind: u16::from(s.guild.is_none()),
        guild: s.guild,
        name: s.channel_name?,
        ..Default::default()
    })
}

/// The selected guild as a guild record, if it is `id` and its name is
/// known.
fn live_guild(id: u64) -> Option<api::Guild> {
    let s = live_selection()?;
    (s.guild == Some(id)).then_some(())?;
    Some(api::Guild {
        id,
        name: s.guild_name?,
        ..Default::default()
    })
}

/// rekindle's `ClientBackend` inside the client, built from recovered layout.
pub(crate) struct DetourBackend {
    shared: Shared,
    /// The canonical tokens the client's theme has an offset for.
    tokens: Vec<TokenInfo>,
    /// Profile section titles, from slot items: (plugin, section) -> title.
    profile_titles: BTreeMap<(String, String), String>,
    /// Profile sections with their content, from `set_profile_section`.
    profiles: Vec<ProfileSectionItem>,
    panels: Vec<PanelItem>,
    /// Context-menu rows, as (plugin, row); `None` when rekindle isn't in
    /// this build's menus registry.
    menus: Option<Vec<(String, MenuItem)>>,
    /// rekindle is in the profile popout's registry.
    profiles_available: bool,
    /// The host draws the menu rows on the client's wire, where a server
    /// has a menu too.
    wire_menus: bool,
}

impl DetourBackend {
    /// `wire_menus`: the host draws the menu rows on the client's wire.
    pub(crate) fn new(shared: Shared, surfaces: Surfaces, wire_menus: bool) -> Self {
        let names = shared.theme.lock().unwrap().token_names();
        let tokens = tokens::default_tokens()
            .into_iter()
            .map(|(i, _)| i)
            .filter(|i| names.iter().any(|n| n == &i.name))
            .collect();
        Self {
            shared,
            tokens,
            profile_titles: BTreeMap::new(),
            profiles: Vec::new(),
            panels: Vec::new(),
            menus: (surfaces.menus || wire_menus).then(Vec::new),
            // A platform that draws profile sections from the tree has them
            // whether or not rekindle is in the client's registry.
            profiles_available: surfaces.profiles
                || crate::trees::draws_kind(crate::trees::Kind::ProfileSection),
            wire_menus,
        }
    }

    fn publish_menus(&self) {
        if let Some(rows) = &self.menus {
            rekindle_ui_hook::set_menu_items(rows.iter().map(|(_, r)| r.clone()).collect());
        }
    }

    fn add_button(
        &self,
        plugin: &str,
        slot: &str,
        id: &str,
        icon: Icon,
        tooltip: &str,
        active: bool,
    ) {
        // The channel header's button shows the client's own tooltip,
        // which names no plugin.
        let tooltip = if slot == SLOT_CHANNEL_TOOLBAR {
            tooltip.to_string()
        } else {
            format!("{tooltip} · {plugin}")
        };
        let button = Button {
            key: key(plugin, id),
            glyph: glyph(icon).to_string(),
            tooltip,
            slot: slot.to_string(),
            icon: crate::convert::icon_name(icon).to_string(),
            active,
        };
        let mut b = self.shared.buttons.lock().unwrap();
        b.retain(|(p, x)| !(p == plugin && x.key == button.key && x.slot == button.slot));
        b.push((plugin.to_string(), button));
    }

    /// The menu a slot's rows go in.
    fn menu_kind(&self, slot: &str) -> MenuKind {
        match slot {
            SLOT_MESSAGE_MENU => MenuKind::Message,
            SLOT_USER_MENU => MenuKind::User,
            SLOT_GUILD_MENU if self.wire_menus => MenuKind::Guild,
            _ => MenuKind::Channel,
        }
    }

    fn add_menu_row(
        &mut self,
        plugin: &str,
        slot: &str,
        id: &str,
        label: &str,
        danger: bool,
        icon: Option<Icon>,
    ) -> Result<(), SlotError> {
        let kind = self.menu_kind(slot);
        let Some(menus) = &mut self.menus else {
            return Err(SlotError::Unavailable);
        };
        let row = MenuItem {
            key: key(plugin, id),
            kind,
            label: label.to_string(),
            danger,
            icon: icon.map(|i| crate::convert::icon_name(i).to_string()),
        };
        // One item can be in several menus, a row in each.
        menus.retain(|(_, r)| (&r.key, r.kind) != (&row.key, row.kind));
        menus.push((plugin.to_string(), row));
        self.publish_menus();
        Ok(())
    }
}

impl ClientBackend for DetourBackend {
    // ---- client state: from the client's cache store when the host reads
    // one, else from the client's memory, on its UI thread ----

    fn selection(&self) -> api::Selection {
        let (guild, channel) = if let Some(c) = cache() {
            c.selection().unwrap_or((None, None))
        } else if let Some(s) = live_selection() {
            (s.guild, s.channel)
        } else {
            let (g, c) = client::read(client::Client::selection).unwrap_or((None, 0));
            (g, (c != 0).then_some(c))
        };
        api::Selection {
            guild,
            channel,
            voice_channel: None,
            side_thread: None,
            focused: true,
            idle: false,
        }
    }

    fn me(&self) -> Option<api::User> {
        cache()?.me()
    }

    fn user(&self, id: u64) -> Option<api::User> {
        if let Some(c) = cache() {
            return c.user(id);
        }
        client::read(move |c| c.user(id))
            .flatten()
            .map(|u| user_record(&u))
    }

    fn guild_ids(&self) -> Vec<u64> {
        if let Some(c) = cache() {
            return c.guild_ids();
        }
        client::read(client::Client::guild_ids).unwrap_or_default()
    }

    fn guild_folders(&self) -> Vec<api::GuildFolder> {
        cache().map_or_else(Vec::new, |c| c.guild_folders())
    }

    fn read_state(&self, channel: u64) -> Option<api::ReadState> {
        cache()?.read_state(channel)
    }

    fn guild_read_state(&self, guild: u64) -> api::GuildReadState {
        match cache() {
            Some(c) => c.guild_read_state(guild),
            None => api::GuildReadState {
                guild,
                unread: false,
                mentions: 0,
            },
        }
    }

    fn guild(&self, id: u64) -> Option<api::Guild> {
        if let Some(c) = cache() {
            return c.guild(id);
        }
        if let Some(g) = live_guild(id) {
            return Some(g);
        }
        let g = client::read(move |c| c.guild(id)).flatten()?;
        Some(api::Guild {
            id: g.id,
            name: g.name,
            owner: g.owner,
            description: None,
            features: vec![],
            premium_tier: 0,
            premium_subscribers: 0,
            verification_level: 0,
            nsfw_level: 0,
            preferred_locale: "en-US".into(),
            member_count: Some(g.members),
            joined_ms: None,
            muted: false,
            ..Default::default()
        })
    }

    fn channel(&self, id: u64) -> Option<api::Channel> {
        match cache() {
            Some(c) => c.channel(id),
            None => live_channel(id),
        }
    }

    fn channels(&self, guild: u64, include_hidden: bool) -> Vec<api::Channel> {
        cache().map_or_else(Vec::new, |c| c.channels(guild, include_hidden))
    }

    fn threads(&self, parent: u64) -> Vec<api::Channel> {
        cache().map_or_else(Vec::new, |c| c.threads(parent))
    }

    fn private_channels(&self) -> Vec<api::Channel> {
        cache().map_or_else(Vec::new, |c| c.private_channels())
    }

    fn dm_channel(&self, user: u64) -> Option<u64> {
        cache()?.dm_channel(user)
    }

    fn roles(&self, guild: u64) -> Vec<api::Role> {
        if let Some(c) = cache() {
            return c.roles(guild);
        }
        client::read(move |c| c.roles(guild))
            .unwrap_or_default()
            .into_iter()
            .map(|r| role_record(guild, r))
            .collect()
    }

    fn role(&self, guild: u64, id: u64) -> Option<api::Role> {
        self.roles(guild).into_iter().find(|r| r.id == id)
    }

    fn my_member(&self, guild: u64) -> Option<api::Member> {
        let c = cache()?;
        c.member(guild, c.me()?.id)
    }

    fn my_permissions(&self, channel_or_guild: u64) -> u64 {
        cache().map_or(0, |c| c.my_permissions(channel_or_guild))
    }

    fn permission_overwrites(&self, channel: u64) -> Vec<api::Overwrite> {
        cache().map_or_else(Vec::new, |c| c.permission_overwrites(channel))
    }

    fn member(&self, guild: u64, user: u64) -> Option<api::Member> {
        if let Some(c) = cache() {
            return c.member(guild, user);
        }
        client::read(move |c| c.member(guild, user))
            .flatten()
            .map(|m| member_record(guild, m))
    }

    fn loaded_members(&self, guild: u64, limit: u32) -> (Vec<api::Member>, u32) {
        if let Some(c) = cache() {
            return c.loaded_members(guild, limit);
        }
        let all = client::read(move |c| c.members(guild)).unwrap_or_default();
        let total = all.len() as u32;
        let members = all
            .into_iter()
            .take(limit as usize)
            .map(|m| member_record(guild, m))
            .collect();
        (members, total)
    }

    fn member_permissions(&self, user: u64, channel_or_guild: u64) -> Option<u64> {
        if let Some(c) = cache() {
            return c.member_permissions(user, channel_or_guild);
        }
        client::read(move |c| permissions(c, channel_or_guild, user)).flatten()
    }

    fn member_color(&self, guild: u64, user: u64) -> Option<rekindle_plugin_host::model::Color> {
        let rgb = match cache() {
            Some(c) => c.member_color(guild, user)?,
            None => client::read(move |c| {
                let roles = c.roles(guild);
                let mine = c.member(guild, user)?.roles;
                roles
                    .into_iter()
                    .find(|r| r.color != 0 && mine.contains(&r.id))
                    .map(|r| r.color)
            })
            .flatten()?,
        };
        let [_, r, g, b] = rgb.to_be_bytes();
        Some(rekindle_plugin_host::model::Color { r, g, b, a: 255 })
    }

    fn relationships(&self) -> Vec<api::Relationship> {
        cache().map_or_else(Vec::new, |c| c.relationships())
    }

    fn relationship(&self, user: u64) -> Option<api::RelationshipKind> {
        cache()?.relationship(user)
    }

    fn message(&self, channel: u64, id: u64) -> Option<api::Message> {
        let cache = cache()?;
        cache
            .message(channel, id)
            .or_else(|| shown_message(&cache, channel, id))
    }

    fn loaded_messages(&self, channel: u64, before: Option<u64>, limit: u32) -> Vec<api::Message> {
        cache().map_or_else(Vec::new, |c| c.loaded_messages(channel, before, limit))
    }

    fn raw_json(&self, target: &api::Target) -> Option<String> {
        cache()?.raw_json(target)
    }

    fn theme_tokens(&self) -> Vec<TokenInfo> {
        self.tokens.clone()
    }

    fn get_value(&self, token: &str) -> Option<ThemeValue> {
        self.shared
            .theme
            .lock()
            .unwrap()
            .get_value(tokens::canonical(token))
    }

    fn set_value(
        &mut self,
        plugin: &str,
        token: &str,
        value: ThemeValue,
    ) -> Result<(), ThemeError> {
        self.shared
            .theme
            .lock()
            .unwrap()
            .set_value(plugin, tokens::canonical(token), &value)
    }

    fn reset_value(&mut self, plugin: &str, token: &str) {
        self.shared
            .theme
            .lock()
            .unwrap()
            .reset_value(plugin, tokens::canonical(token));
    }

    /// For now, only colour tokens are applied, so a tint has no effect.
    fn set_tint(&mut self, _plugin: &str, _tint: Option<Tint>) {}

    /// Kept for a platform that registers fonts with the client's text
    /// system ([`crate::Driver::fonts`]).
    fn register_font(&mut self, plugin: &str, family: &str, data: Vec<u8>) -> Result<(), String> {
        let mut s = self.shared.surfaces.lock().unwrap();
        if !s
            .fonts
            .iter()
            .any(|(_, f, d)| f == family && d.len() == data.len())
        {
            s.fonts
                .push((plugin.to_string(), family.to_string(), data.into()));
        }
        Ok(())
    }

    /// Re-showing a panel replaces it in place, keeping its position.
    fn show_panel(&mut self, plugin: &str, panel: Panel) {
        let item = PanelItem {
            plugin: plugin.to_string(),
            id: panel.id,
            title: panel.title,
            widgets: widgets_of(&panel.elements),
        };
        match self
            .panels
            .iter_mut()
            .find(|p| p.plugin == plugin && p.id == item.id)
        {
            Some(slot) => *slot = item,
            None => self.panels.push(item),
        }
        rekindle_ui_hook::set_panels(self.panels.clone());
    }

    fn remove_panel(&mut self, plugin: &str, panel_id: &str) {
        self.panels
            .retain(|p| !(p.plugin == plugin && p.id == panel_id));
        rekindle_ui_hook::set_panels(self.panels.clone());
    }

    fn register_command(&mut self, plugin: &str, id: &str, title: &str) {
        let key = key(plugin, id);
        let mut cmds = self.shared.commands.lock().unwrap();
        cmds.retain(|c| c.key != key);
        cmds.push(CommandReg {
            plugin: plugin.to_string(),
            key,
            title: title.to_string(),
        });
    }

    fn unregister_command(&mut self, plugin: &str, id: &str) {
        let key = key(plugin, id);
        self.shared
            .commands
            .lock()
            .unwrap()
            .retain(|c| c.key != key);
    }

    fn my_setting(&self, key: &str) -> Option<String> {
        match settings_access() {
            Some(s) => (s.read)(key),
            None => cache()?.my_setting(key),
        }
    }

    fn available_slots(&self) -> Vec<String> {
        let mut slots = vec![SLOT_CHAT_BAR_BUTTON.to_string()];
        if user_area_drawn() {
            slots.push(SLOT_USER_AREA_BUTTON.to_string());
        }
        if self.profiles_available {
            slots.push(SLOT_PROFILE_SECTION.to_string());
        }
        if self.menus.is_some() {
            slots.extend([SLOT_MESSAGE_MENU, SLOT_USER_MENU, SLOT_CHANNEL_MENU].map(String::from));
            if self.wire_menus {
                slots.push(SLOT_GUILD_MENU.to_string());
            }
        }
        if self.shared.picker_tabs.lock().unwrap().is_some() {
            slots.push(SLOT_EXPRESSION_PICKER_TAB.to_string());
        }
        if channel_toolbar_drawn() {
            slots.push(SLOT_CHANNEL_TOOLBAR.to_string());
        }
        slots
    }

    fn add_slot_item(&mut self, plugin: &str, slot: &str, item: SlotItem) -> Result<(), SlotError> {
        match (slot, item) {
            (
                SLOT_CHAT_BAR_BUTTON,
                SlotItem::IconButton {
                    id,
                    icon,
                    tooltip,
                    active,
                    ..
                },
            ) => {
                self.add_button(plugin, slot, &id, icon, &tooltip, active);
                Ok(())
            }
            (
                SLOT_USER_AREA_BUTTON,
                SlotItem::IconButton {
                    id,
                    icon,
                    tooltip,
                    active,
                    ..
                },
            ) if user_area_drawn() => {
                self.add_button(plugin, slot, &id, icon, &tooltip, active);
                Ok(())
            }
            (
                SLOT_CHANNEL_TOOLBAR,
                SlotItem::IconButton {
                    id,
                    icon,
                    tooltip,
                    active,
                    ..
                },
            ) if channel_toolbar_drawn() => {
                self.add_button(plugin, slot, &id, icon, &tooltip, active);
                Ok(())
            }
            (SLOT_CHANNEL_TOOLBAR, SlotItem::IconButton { .. }) => Err(SlotError::Unavailable),
            (SLOT_PROFILE_SECTION, SlotItem::ListItem { .. }) if !self.profiles_available => {
                Err(SlotError::Unavailable)
            }
            (SLOT_PROFILE_SECTION, SlotItem::ListItem { id, title }) => {
                crate::trees::put_item(crate::trees::Item {
                    plugin: plugin.to_string(),
                    slot: slot.to_string(),
                    id: id.clone(),
                    title: title.clone(),
                });
                self.profile_titles.insert((plugin.to_string(), id), title);
                Ok(())
            }
            (
                SLOT_MESSAGE_MENU | SLOT_USER_MENU | SLOT_CHANNEL_MENU | SLOT_GUILD_MENU,
                SlotItem::MenuItem {
                    id,
                    label,
                    danger,
                    icon,
                    ..
                },
            ) => self.add_menu_row(plugin, slot, &id, &label, danger, icon),
            (SLOT_EXPRESSION_PICKER_TAB, SlotItem::ListItem { id, title }) => {
                let mut tabs = self.shared.picker_tabs.lock().unwrap();
                let tabs = tabs.as_mut().ok_or(SlotError::Unavailable)?;
                crate::trees::put_item(crate::trees::Item {
                    plugin: plugin.to_string(),
                    slot: slot.to_string(),
                    id: id.clone(),
                    title: title.clone(),
                });
                let tab = PickerTab {
                    plugin: plugin.to_string(),
                    id,
                    title,
                };
                match tabs
                    .iter_mut()
                    .find(|t| t.plugin == tab.plugin && t.id == tab.id)
                {
                    Some(t) => *t = tab,
                    None => tabs.push(tab),
                }
                Ok(())
            }
            (
                SLOT_CHAT_BAR_BUTTON
                | SLOT_CHANNEL_TOOLBAR
                | SLOT_PROFILE_SECTION
                | SLOT_MESSAGE_MENU
                | SLOT_USER_MENU
                | SLOT_CHANNEL_MENU
                | SLOT_GUILD_MENU
                | SLOT_EXPRESSION_PICKER_TAB,
                _,
            ) => Err(SlotError::Invalid),
            _ => Err(SlotError::Unavailable),
        }
    }

    fn remove_slot_item(&mut self, plugin: &str, slot: &str, id: &str) {
        crate::trees::remove_item(plugin, slot, id);
        if slot == SLOT_EXPRESSION_PICKER_TAB {
            if let Some(tabs) = self.shared.picker_tabs.lock().unwrap().as_mut() {
                tabs.retain(|t| !(t.plugin == plugin && t.id == id));
            }
            return;
        }
        let key = key(plugin, id);
        self.shared
            .buttons
            .lock()
            .unwrap()
            .retain(|(_, b)| !(b.key == key && b.slot == slot));
        let menu = [
            SLOT_MESSAGE_MENU,
            SLOT_USER_MENU,
            SLOT_CHANNEL_MENU,
            SLOT_GUILD_MENU,
        ];
        if !menu.contains(&slot) {
            return;
        }
        let kind = self.menu_kind(slot);
        if let Some(menus) = &mut self.menus {
            menus.retain(|(_, r)| (&r.key, r.kind) != (&key, kind));
            self.publish_menus();
        }
    }

    fn set_profile_section(
        &mut self,
        plugin: &str,
        section: &str,
        _user: u64,
        elements: Vec<Element>,
    ) {
        let title = self
            .profile_titles
            .get(&(plugin.to_string(), section.to_string()))
            .cloned()
            .unwrap_or_else(|| section.to_string());
        self.profiles
            .retain(|i| !(i.plugin == plugin && i.id == section));
        self.profiles.push(ProfileSectionItem {
            plugin: plugin.to_string(),
            id: section.to_string(),
            title,
            lines: lines_of(&elements),
        });
        rekindle_ui_hook::set_profiles(self.profiles.clone());
    }

    fn show_toast(&mut self, _plugin: &str, text: &str, kind: ToastKind) {
        let style = match kind {
            ToastKind::Info => rekindle_ui_hook::ToastStyle::Info,
            ToastKind::Success => rekindle_ui_hook::ToastStyle::Success,
            ToastKind::Warning => rekindle_ui_hook::ToastStyle::Warning,
            ToastKind::Error => rekindle_ui_hook::ToastStyle::Error,
        };
        rekindle_ui_hook::push_toast(text, style);
    }

    fn show_modal(&mut self, plugin: &str, panel: Panel) {
        rekindle_ui_hook::set_modal(Some(rekindle_ui_hook::Modal {
            plugin: plugin.to_string(),
            key: plugin.to_string(),
            title: panel.title.clone(),
            panel: PanelItem {
                plugin: plugin.to_string(),
                id: panel.id,
                title: panel.title,
                widgets: widgets_of(&panel.elements),
            },
        }));
    }

    fn close_modal(&mut self, _plugin: &str) {
        rekindle_ui_hook::set_modal(None);
    }

    fn overlay_register_image(&mut self, plugin: &str, id: &str, png: Vec<u8>, _w: u32, _h: u32) {
        self.shared
            .overlay
            .lock()
            .unwrap()
            .register_image(plugin, id, &png);
    }

    fn overlay_remove_image(&mut self, plugin: &str, id: &str) {
        self.shared.overlay.lock().unwrap().remove_image(plugin, id);
    }

    fn overlay_draw(&mut self, sprite: OverlaySprite) {
        self.shared.overlay.lock().unwrap().draw(sprite);
    }

    fn overlay_clear(&mut self, plugin: &str, instance: &str) {
        self.shared.overlay.lock().unwrap().clear(plugin, instance);
    }

    fn viewport(&self) -> (f32, f32) {
        self.shared.overlay.lock().unwrap().viewport()
    }

    /// The runtime has checked the gesture and the size. The text waits for
    /// the client's UI thread, which owns the clipboard.
    fn write_clipboard(&mut self, _plugin: &str, text: &str) {
        rekindle_ui_hook::queue_clipboard(text.to_string());
    }

    /// For now, `insert-text` is the only action. It goes into the text
    /// field the user last typed in, at its caret.
    fn perform(&mut self, _plugin: &str, action: Action) -> Result<(), ActionError> {
        match action {
            Action::InsertText { text } => {
                rekindle_ui_hook::queue_insert(text);
                Ok(())
            }
            Action::SetActivitySharing { share } => {
                let s = settings_access().ok_or(ActionError::Unavailable)?;
                (s.set_activity_sharing)(share).map_err(|_| ActionError::Failed)
            }
            _ => Err(ActionError::Unavailable),
        }
    }

    fn surfaces(&self) -> Vec<String> {
        self.shared.surfaces.lock().unwrap().available.clone()
    }

    fn style_platform(&self) -> Option<Platform> {
        self.shared.surfaces.lock().unwrap().platform
    }

    fn client_mode(&self) -> Option<rekindle_plugin_host::model::style::Mode> {
        rekindle_ui_hook::detected_theme()
            .map(|t| rekindle_plugin_host::model::style::Mode::of_theme(&t))
    }

    fn elements(&self) -> Vec<String> {
        self.shared.elements.lock().unwrap().available.clone()
    }

    fn element_update(
        &mut self,
        plugin: &str,
        op: rekindle_plugin_host::model::ElementOp,
    ) -> Result<(), UiError> {
        self.shared.elements.lock().unwrap().apply(plugin, op)
    }

    fn element_selector(&self, name: &str) -> Option<String> {
        self.shared
            .elements
            .lock()
            .unwrap()
            .selectors
            .get(name)
            .cloned()
    }

    fn set_raw_work(
        &mut self,
        plugin: &str,
        work: Option<rekindle_plugin_host::model::RawWork>,
    ) -> Result<(), UiError> {
        self.shared.elements.lock().unwrap().set_raw(plugin, work)
    }

    fn ui_update(&mut self, plugin: &str, op: UiOp) -> Result<(), UiError> {
        match op {
            UiOp::RegisterSlashCommand { command } => {
                let mut slash = self.shared.slash.lock().unwrap();
                let list = slash.as_mut().ok_or(UiError::Unavailable)?;
                list.retain(|(p, c)| !(p == plugin && c.name == command.name));
                list.push((plugin.to_string(), command));
                Ok(())
            }
            UiOp::UnregisterSlashCommand { name } => {
                if let Some(list) = self.shared.slash.lock().unwrap().as_mut() {
                    list.retain(|(p, c)| !(p == plugin && c.name == name));
                }
                Ok(())
            }
            UiOp::SetDecoration {
                kind,
                key,
                decoration,
            } => {
                decoration_kind(&kind)?;
                let item = decoration.map(|d| decoration_item(plugin, &kind, key, d));
                rekindle_ui_hook::decor::put_decoration(plugin, &kind, key, item);
                Ok(())
            }
            UiOp::SetDecorations { kind, items } => {
                decoration_kind(&kind)?;
                rekindle_ui_hook::decor::clear_decorations(plugin, &kind);
                for (key, d) in items {
                    let item = decoration_item(plugin, &kind, key, d);
                    rekindle_ui_hook::decor::put_decoration(plugin, &kind, key, Some(item));
                }
                Ok(())
            }
            UiOp::ClearDecorations { kind } => {
                decoration_kind(&kind)?;
                rekindle_ui_hook::decor::clear_decorations(plugin, &kind);
                Ok(())
            }
            UiOp::RegisterImage { id, png, .. } if crate::trees::drawing().is_some() => {
                crate::trees::register_image(plugin, &id, &png);
                Ok(())
            }
            UiOp::SetMessageAccessory { message, elements } => {
                if !rekindle_ui_hook::decor::accessories_drawn() {
                    return Err(UiError::Unavailable);
                }
                let item = elements.map(|e| rekindle_ui_hook::decor::AccessoryItem {
                    plugin: plugin.to_string(),
                    message: message.id,
                    channel: message.channel,
                    lines: lines_of(&e),
                });
                rekindle_ui_hook::decor::put_accessory(plugin, message.id, item);
                Ok(())
            }
            UiOp::SetGhostMessage { ghost } if rekindle_ui_hook::decor::ghosts_drawn() => {
                let item = rekindle_ui_hook::decor::GhostItem {
                    plugin: plugin.to_string(),
                    channel: ghost.channel,
                    id: ghost.id,
                    author: ghost.author.name,
                    text: ghost.content.iter().map(|s| s.text.as_str()).collect(),
                    style: ghost.style,
                };
                rekindle_ui_hook::decor::put_ghost(plugin, item.channel, item.id, Some(item));
                Ok(())
            }
            UiOp::RemoveGhostMessage { channel, id } if rekindle_ui_hook::decor::ghosts_drawn() => {
                rekindle_ui_hook::decor::put_ghost(plugin, channel, id, None);
                Ok(())
            }
            UiOp::RegisterKeybind { id, label, default } => {
                if crate::keybinds::register(plugin, &id, &label, default.as_deref()) {
                    Ok(())
                } else {
                    Err(UiError::Unavailable)
                }
            }
            UiOp::UnregisterKeybind { id } => {
                crate::keybinds::unregister(plugin, &id);
                Ok(())
            }
            UiOp::SetActive { slot, id, active } => {
                let key = key(plugin, &id);
                let mut buttons = self.shared.buttons.lock().unwrap();
                let b = buttons
                    .iter_mut()
                    .find(|(_, b)| b.key == key && b.slot == slot)
                    .ok_or(UiError::NotFound)?;
                b.1.active = active;
                Ok(())
            }
            op => self.shared.surfaces.lock().unwrap().update(plugin, op),
        }
    }

    /// A root of a kind the platform draws (`trees::draw`) is kept for the
    /// platform; the others are drawn as panel elements.
    fn show_tree(&mut self, plugin: &str, root: &TreeRoot) -> Result<(), UiError> {
        if crate::trees::draws(root) {
            crate::trees::show(plugin, root);
            return Ok(());
        }
        lowered::show(self, plugin, root)
    }

    fn close_tree(&mut self, plugin: &str, root: &TreeRoot) {
        if crate::trees::draws(root) {
            crate::trees::close(plugin, root);
            return;
        }
        lowered::close(self, plugin, root);
    }

    fn tree_components(&self) -> Vec<(String, Vec<String>)> {
        crate::trees::drawing().map_or_else(rekindle_plugin_host::model::lowered_components, |d| {
            d.components
        })
    }

    fn plugin_unloaded(&mut self, plugin: &str) {
        crate::trees::unloaded(plugin);
        crate::keybinds::plugin_unloaded(plugin);
        rekindle_ui_hook::decor::plugin_unloaded(plugin);
        self.shared.surfaces.lock().unwrap().plugin_unloaded(plugin);
        self.shared.elements.lock().unwrap().plugin_unloaded(plugin);
        if let Some(list) = self.shared.slash.lock().unwrap().as_mut() {
            list.retain(|(p, _)| p != plugin);
        }
        self.shared.overlay.lock().unwrap().plugin_unloaded(plugin);
        self.shared.theme.lock().unwrap().plugin_unloaded(plugin);
        self.shared
            .commands
            .lock()
            .unwrap()
            .retain(|c| c.plugin != plugin);
        self.shared
            .buttons
            .lock()
            .unwrap()
            .retain(|(p, _)| p != plugin);
        if let Some(tabs) = self.shared.picker_tabs.lock().unwrap().as_mut() {
            tabs.retain(|t| t.plugin != plugin);
        }
        self.profile_titles.retain(|(p, _), _| p != plugin);
        self.profiles.retain(|i| i.plugin != plugin);
        rekindle_ui_hook::set_profiles(self.profiles.clone());
        self.panels.retain(|p| p.plugin != plugin);
        rekindle_ui_hook::set_panels(self.panels.clone());
        if let Some(menus) = &mut self.menus {
            menus.retain(|(p, _)| p != plugin);
            self.publish_menus();
        }
    }

    fn available_decorations(&self) -> Vec<String> {
        rekindle_ui_hook::decor::decoration_kinds()
    }

    /// `presence.set-activity-sharing`, when the platform can change the
    /// user's "Share my activity" in the client.
    fn extra_features(&self) -> Vec<String> {
        settings_access()
            .map(|_| SET_ACTIVITY_SHARING.to_string())
            .into_iter()
            .collect()
    }

    fn tweaks(&self) -> Vec<Tweak> {
        crate::tweaks::all()
    }

    fn set_tweak(&mut self, plugin: &str, id: &str, value: &str) -> Result<(), TweakError> {
        crate::tweaks::set(plugin, id, value)
    }

    fn reset_tweak(&mut self, plugin: &str, id: &str) {
        crate::tweaks::reset(plugin, id);
    }
}

use rekindle_ui_hook::client;

/// Fail unless the host draws decorations of `kind`.
fn decoration_kind(kind: &str) -> Result<(), UiError> {
    if rekindle_ui_hook::decor::decoration_kinds()
        .iter()
        .any(|k| k == kind)
    {
        Ok(())
    } else {
        Err(UiError::Unavailable)
    }
}

/// A plugin's decoration as the host draws it: its text, or its tooltip
/// when it has none, in its colour.
fn decoration_item(
    plugin: &str,
    kind: &str,
    key: u64,
    d: rekindle_plugin_host::model::Decoration,
) -> rekindle_ui_hook::decor::DecorationItem {
    let tooltip = d.tooltip.unwrap_or_default();
    let text = match (d.text, d.icon) {
        (Some(t), _) => t,
        (None, Some(_)) => String::new(),
        (None, None) => tooltip.clone(),
    };
    rekindle_ui_hook::decor::DecorationItem {
        plugin: plugin.to_string(),
        kind: kind.to_string(),
        key,
        text,
        tooltip,
        icon: d.icon.map(|i| crate::convert::icon_name(i).to_string()),
        glyph: d
            .icon
            .map(crate::convert::glyph)
            .unwrap_or_default()
            .to_string(),
        color: d
            .color
            .map_or(0, |c| u32::from_be_bytes([c.r, c.g, c.b, c.a])),
    }
}

/// Discord's Administrator bit.
const ADMINISTRATOR: u64 = 1 << 3;
/// Every permission bit.
const ALL_PERMISSIONS: u64 = (1 << 50) - 1;

/// `user`'s permissions in a server, as Discord works them out: the owner
/// and administrators have every bit, everyone else `@everyone`'s and
/// their roles'. Channel overwrites aren't kept by this client.
fn permissions(c: &client::Client, guild: u64, user: u64) -> Option<u64> {
    let g = c.guild(guild)?;
    if g.owner == user {
        return Some(ALL_PERMISSIONS);
    }
    let roles = c.roles(guild);
    let everyone = roles
        .iter()
        .find(|r| r.id == guild)
        .map_or(0, |r| r.permissions);
    let mine = c.member(guild, user)?.roles;
    let bits = roles
        .iter()
        .filter(|r| mine.contains(&r.id))
        .fold(everyone, |a, r| a | r.permissions);
    Some(if bits & ADMINISTRATOR != 0 {
        ALL_PERMISSIONS
    } else {
        bits
    })
}

fn user_record(u: &client::UserRead) -> rekindle_plugin_host::api::User {
    rekindle_plugin_host::api::User {
        id: u.id,
        username: u.username.clone(),
        global_name: (u.display != u.username).then(|| u.display.clone()),
        bot: u.bot,
        system: false,
        public_flags: 0,
        accent: None,
        has_decoration: false,
        ..Default::default()
    }
}

fn role_record(guild: u64, r: client::RoleRead) -> rekindle_plugin_host::api::Role {
    let [_, red, green, blue] = r.color.to_be_bytes();
    rekindle_plugin_host::api::Role {
        id: r.id,
        guild,
        name: r.name,
        color: (r.color != 0).then_some(rekindle_plugin_host::api::WitColor {
            r: red,
            g: green,
            b: blue,
            a: 255,
        }),
        colors_extra: vec![],
        position: r.position,
        permissions: r.permissions,
        hoist: r.hoist,
        mentionable: false,
        managed: false,
        unicode_emoji: None,
        ..Default::default()
    }
}

fn member_record(guild: u64, m: client::MemberRead) -> rekindle_plugin_host::api::Member {
    rekindle_plugin_host::api::Member {
        guild,
        user: m.user,
        nick: m.nick,
        roles: m.roles,
        joined_ms: None,
        boosting_since_ms: None,
        timed_out_until_ms: None,
        pending: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_a_guild() -> LiveSelection {
        LiveSelection {
            guild: Some(7),
            channel: Some(9),
            channel_name: Some("general".into()),
            guild_name: Some("test".into()),
        }
    }

    fn backend() -> DetourBackend {
        let shared = Shared {
            theme: Arc::new(Mutex::new(ThemeState::new(crate::theme::ThemeProfile {
                addr: None,
                return_size: 0,
                offsets: BTreeMap::new(),
            }))),
            commands: Arc::default(),
            buttons: Arc::default(),
            picker_tabs: Arc::default(),
            overlay: Arc::default(),
            surfaces: Arc::default(),
            slash: Arc::default(),
            elements: Arc::default(),
        };
        DetourBackend::new(shared, Surfaces::default(), true)
    }

    /// An item a plugin adds to several menus is a row in each, and taking
    /// it out of one leaves the others.
    #[test]
    fn an_item_in_two_menus_is_a_row_in_each() {
        let mut b = backend();
        let item = || SlotItem::MenuItem {
            id: "view-raw".into(),
            label: "View raw".into(),
            icon: None,
            danger: false,
            group: None,
            checked: None,
            when: Vec::new(),
        };
        for slot in [SLOT_MESSAGE_MENU, SLOT_USER_MENU] {
            b.add_slot_item("p", slot, item()).unwrap();
        }
        let kinds = |b: &DetourBackend| -> Vec<MenuKind> {
            b.menus
                .as_ref()
                .unwrap()
                .iter()
                .map(|(_, r)| r.kind)
                .collect()
        };
        assert_eq!(kinds(&b), [MenuKind::Message, MenuKind::User]);
        b.remove_slot_item("p", SLOT_USER_MENU, "view-raw");
        assert_eq!(kinds(&b), [MenuKind::Message]);
    }

    /// A row carries its item's icon by the contract's name for it.
    #[test]
    fn a_row_names_its_icon() {
        let mut b = backend();
        let item = SlotItem::MenuItem {
            id: "hide".into(),
            label: "Hide".into(),
            icon: Some(Icon::EyeOff),
            danger: true,
            group: None,
            checked: None,
            when: Vec::new(),
        };
        b.add_slot_item("p", SLOT_MESSAGE_MENU, item).unwrap();
        let rows = b.menus.as_ref().unwrap();
        assert_eq!(rows[0].1.icon.as_deref(), Some("eye-off"));
        assert!(rows[0].1.danger);
    }

    /// A user-area button is offered only where the platform draws it, and
    /// `set-active` lights it without adding it again.
    #[test]
    fn user_area_buttons_follow_the_platform_and_light_up() {
        let mut b = backend();
        let button = || SlotItem::IconButton {
            id: "toggle".into(),
            icon: Icon::Controller,
            image: None,
            tooltip: "Game activity".into(),
            active: false,
        };
        draw_user_area(false);
        assert!(
            !b.available_slots()
                .iter()
                .any(|s| s == SLOT_USER_AREA_BUTTON)
        );
        assert_eq!(
            b.add_slot_item("p", SLOT_USER_AREA_BUTTON, button()),
            Err(SlotError::Unavailable)
        );
        draw_user_area(true);
        assert!(
            b.available_slots()
                .iter()
                .any(|s| s == SLOT_USER_AREA_BUTTON)
        );
        b.add_slot_item("p", SLOT_USER_AREA_BUTTON, button())
            .unwrap();
        let shown = |b: &DetourBackend| {
            let all = b.shared.buttons.lock().unwrap();
            all.iter()
                .map(|(_, x)| (x.slot.clone(), x.icon.clone(), x.active))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&b),
            [(
                "user-area.button".to_string(),
                "controller".to_string(),
                false
            )]
        );
        b.ui_update(
            "p",
            UiOp::SetActive {
                slot: SLOT_USER_AREA_BUTTON.into(),
                id: "toggle".into(),
                active: true,
            },
        )
        .unwrap();
        assert!(shown(&b)[0].2);
        draw_user_area(false);
    }

    /// A channel header button is offered only where the platform draws it
    /// and keeps the plugin's tooltip. Taking it away leaves the plugin's
    /// chat-bar button with the same id.
    #[test]
    fn channel_toolbar_buttons_follow_the_platform() {
        let mut b = backend();
        let button = || SlotItem::IconButton {
            id: "hide".into(),
            icon: Icon::EyeOff,
            image: None,
            tooltip: "Hide the channel".into(),
            active: false,
        };
        draw_channel_toolbar(false);
        assert_eq!(
            b.add_slot_item("p", SLOT_CHANNEL_TOOLBAR, button()),
            Err(SlotError::Unavailable)
        );
        draw_channel_toolbar(true);
        assert!(
            b.available_slots()
                .iter()
                .any(|s| s == SLOT_CHANNEL_TOOLBAR)
        );
        b.add_slot_item("p", SLOT_CHANNEL_TOOLBAR, button())
            .unwrap();
        b.add_slot_item("p", SLOT_CHAT_BAR_BUTTON, button())
            .unwrap();
        let shown = |b: &DetourBackend| {
            let all = b.shared.buttons.lock().unwrap();
            all.iter()
                .map(|(_, x)| (x.slot.clone(), x.tooltip.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&b),
            [
                (
                    "channel.toolbar".to_string(),
                    "Hide the channel".to_string()
                ),
                (
                    "chat-bar.button".to_string(),
                    "Hide the channel · p".to_string()
                ),
            ]
        );
        b.remove_slot_item("p", SLOT_CHANNEL_TOOLBAR, "hide");
        assert_eq!(
            shown(&b),
            [(
                "chat-bar.button".to_string(),
                "Hide the channel · p".to_string()
            )]
        );
        draw_channel_toolbar(false);
    }

    /// An icon decoration carries the icon's name, and its tooltip isn't
    /// drawn as its text.
    #[test]
    fn an_icon_decoration_names_its_icon() {
        let d = decoration_item(
            "p",
            "member-list.trailing",
            1,
            rekindle_plugin_host::model::Decoration {
                icon: Some(Icon::Mobile),
                image: None,
                text: None,
                tooltip: Some("Mobile: Online".into()),
                color: None,
                clickable: false,
            },
        );
        assert_eq!(d.icon.as_deref(), Some("mobile"));
        assert_eq!(d.text, "");
        assert_eq!(d.glyph, "📱");
    }

    #[test]
    fn the_selection_reader_names_the_selected_channel_and_guild() {
        read_selection(in_a_guild);
        let c = live_channel(9).unwrap();
        assert_eq!((c.guild, c.name.as_str(), c.kind), (Some(7), "general", 0));
        assert!(live_channel(8).is_none());
        assert_eq!(live_guild(7).unwrap().name, "test");
        assert!(live_guild(9).is_none());
    }
}
