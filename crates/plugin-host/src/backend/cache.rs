//! Client state read from a client's cache store, at query time.
//!
//! A client that keeps its state in a key-value store answers
//! `client-state` queries from that store, row by row, when a plugin asks.
//! rekindle keeps no copy. [`CacheStore`] knows the store's tables and
//! reads them through a [`StoreReader`], which the host implements over
//! whatever reaches the client's store.
//!
//! The tables are the ones Phoenix's guest writes, as recorded from build
//! 356207 (`cache_version` 34). A value is the JSON of Discord's API object,
//! and a key is a snowflake padded to 20 digits. A row in a guild's table
//! is keyed by the guild and the id (`<guild>:<id>`), with guild 0 for a
//! DM.
//!
//! | Table | Key | Value |
//! |---|---|---|
//! | `meta` | `me`, `selected`, `guild_order` | the user, `{guild_id, channel_id}`, guild ids in the user's order |
//! | `users` | user | a user |
//! | `guilds` | guild | `{properties, roles, emojis, stickers, member_count, joined_at_ms}` |
//! | `channels` | guild:channel | a channel, without its overwrites or topic |
//! | `channel_overwrites` | guild:channel | the channel's overwrites |
//! | `channel_topics` | guild:channel | the topic, a JSON string |
//! | `members` | guild:user | a member, `user` null and `user_id` set |
//! | `relationships` | user | `{id, type, user_id, since}` |
//! | `messages` | channel:message | a message, with its author |
//! | `user_guild_settings` | guild | the guild's notification settings, with `muted` |
//! | `read_states` | channel | `{ack_message_id, last_message_id, mention_count, flags}` |
//! | `user_settings_proto` | `settings.v2` | `{guild_folders, guild_positions}` |
//!
//! The store holds what the client keeps between launches: every guild, its
//! channels and roles, the members and users the client has seen, and the
//! newest messages of the channels the user opened. A query for anything
//! else answers nothing.

use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet};

use crate::api;
use crate::backend::gateway::convert;
use crate::backend::gateway::wire;

/// Reads a client's key-value store.
pub trait StoreReader: Send + Sync {
    /// The value under `key`.
    fn get(&self, table: &str, key: &str) -> Option<Vec<u8>>;
    /// The rows under `keys` that exist, as (key, value).
    fn get_many(&self, table: &str, keys: &[String]) -> Vec<(String, Vec<u8>)>;
    /// Every row whose key starts with `prefix`, in key order.
    fn scan(&self, table: &str, prefix: &str) -> Vec<(String, Vec<u8>)>;
    /// The keys that start with `prefix`, in order.
    fn keys(&self, table: &str, prefix: &str) -> Vec<String> {
        self.scan(table, prefix)
            .into_iter()
            .map(|(k, _)| k)
            .collect()
    }
}

/// Every permission bit Discord defines (through bit 53).
const ALL_PERMISSIONS: u64 = (1 << 54) - 1;
const ADMINISTRATOR: u64 = 1 << 3;
const VIEW_CHANNEL: u64 = 1 << 10;
/// A DM channel's type.
const DM: u16 = 1;

/// Announcement, public and private threads (channel types 10 to 12).
fn is_thread(kind: u16) -> bool {
    (10..=12).contains(&kind)
}

/// A snowflake as the store keys it.
fn key(id: u64) -> String {
    format!("{id:020}")
}

/// The key of a row in a guild's table. Guild 0 holds the DMs.
fn pair(guild: u64, id: u64) -> String {
    format!("{guild:020}:{id:020}")
}

/// The id after the `:` in a pair key.
fn second(k: &str) -> Option<u64> {
    k.split_once(':')?.1.parse().ok()
}

fn parse<T: DeserializeOwned>(v: &[u8]) -> Option<T> {
    serde_json::from_slice(v).ok()
}

/// The client's state, read from its store.
pub struct CacheStore {
    reader: Box<dyn StoreReader>,
}

impl CacheStore {
    pub fn new(reader: Box<dyn StoreReader>) -> Self {
        Self { reader }
    }

    fn row<T: DeserializeOwned>(&self, table: &str, k: &str) -> Option<T> {
        parse(&self.reader.get(table, k)?)
    }

    /// The user, from `meta`'s `me`.
    pub fn me(&self) -> Option<api::User> {
        self.user_row("meta", "me").map(|u| user(&u))
    }

    fn me_id(&self) -> Option<u64> {
        self.user_row("meta", "me").map(|u| u.id)
    }

    /// A user's row. The guest keeps the user's own `store_country` as an
    /// object, where the gateway sends a string.
    fn user_row(&self, table: &str, k: &str) -> Option<wire::User> {
        let mut v: serde_json::Value = self.row(table, k)?;
        if let Some(o) = v.as_object_mut()
            && o.get("store_country").is_some_and(|c| !c.is_string())
        {
            o.remove("store_country");
        }
        serde_json::from_value(v).ok()
    }

    /// The guild and channel the user has open.
    pub fn selection(&self) -> Option<(Option<u64>, Option<u64>)> {
        #[derive(serde::Deserialize)]
        struct Selected {
            #[serde(default, deserialize_with = "wire::opt_snowflake")]
            guild_id: Option<u64>,
            #[serde(default, deserialize_with = "wire::opt_snowflake")]
            channel_id: Option<u64>,
        }
        let s: Selected = self.row("meta", "selected")?;
        Some((s.guild_id, s.channel_id))
    }

    pub fn user(&self, id: u64) -> Option<api::User> {
        match self.user_row("users", &key(id)) {
            Some(u) => Some(user(&u)),
            None => self.me().filter(|me| me.id == id),
        }
    }

    /// The user's guilds, in the order of their list.
    pub fn guild_ids(&self) -> Vec<u64> {
        let ordered: Option<Vec<String>> = self.row("meta", "guild_order");
        match ordered {
            Some(ids) => ids.iter().filter_map(|s| s.parse().ok()).collect(),
            None => self
                .reader
                .keys("guilds", "")
                .iter()
                .filter_map(|k| k.parse().ok())
                .collect(),
        }
    }

    fn guild_record(&self, id: u64) -> Option<StoredGuild> {
        self.row("guilds", &key(id))
    }

    pub fn guild(&self, id: u64) -> Option<api::Guild> {
        let g = self.guild_record(id)?;
        let props = g.props();
        let muted = self
            .row::<serde_json::Value>("user_guild_settings", &key(id))
            .and_then(|s| s.get("muted")?.as_bool())
            .unwrap_or(false);
        Some(api::Guild {
            id,
            name: props.name,
            owner: props.owner_id.unwrap_or(0),
            description: props.description,
            features: props.features,
            premium_tier: props.premium_tier,
            premium_subscribers: g.boosts(),
            verification_level: props.verification_level,
            nsfw_level: props.nsfw_level,
            preferred_locale: props.preferred_locale.unwrap_or_else(|| "en-US".into()),
            member_count: g.member_count,
            joined_ms: g.joined_at_ms,
            muted,
            icon: props.icon,
            banner: props.banner,
            splash: props.splash,
            discovery_splash: props.discovery_splash,
            vanity_url_code: props.vanity_url_code,
            afk_channel: props.afk_channel_id,
            afk_timeout_secs: props.afk_timeout,
            system_channel: props.system_channel_id,
            rules_channel: props.rules_channel_id,
            public_updates_channel: props.public_updates_channel_id,
            safety_alerts_channel: props.safety_alerts_channel_id,
            system_channel_flags: props.system_channel_flags,
            mfa_level: props.mfa_level,
            explicit_content_filter: props.explicit_content_filter,
            default_message_notifications: props.default_message_notifications,
            premium_progress_bar: props.premium_progress_bar_enabled,
            max_members: props.max_members,
            max_video_channel_users: props.max_video_channel_users,
            application: props.application_id,
            large: false,
            unavailable: false,
        })
    }

    pub fn roles(&self, guild: u64) -> Vec<api::Role> {
        self.guild_record(guild)
            .map(|g| {
                g.roles
                    .into_iter()
                    .map(|r| convert::role(r, guild))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn role(&self, guild: u64, id: u64) -> Option<api::Role> {
        self.roles(guild).into_iter().find(|r| r.id == id)
    }

    /// The guild a channel is in, or 0 for a DM, with the channel's row:
    /// one read for the DMs and every guild at once.
    fn locate(&self, id: u64) -> Option<(u64, wire::Channel)> {
        let guilds: Vec<u64> = std::iter::once(0).chain(self.guild_ids()).collect();
        let keys: Vec<String> = guilds.iter().map(|g| pair(*g, id)).collect();
        let (k, v) = self.reader.get_many("channels", &keys).into_iter().next()?;
        let guild = k.split_once(':')?.0.parse().ok()?;
        Some((guild, parse(&v)?))
    }

    pub fn channel(&self, id: u64) -> Option<api::Channel> {
        let (guild, c) = self.locate(id)?;
        Some(self.channel_record(guild, &c, None))
    }

    /// `c` as plugins see it. `perms`, when known, is the user's
    /// permissions there, for `visible`.
    fn channel_record(&self, guild: u64, c: &wire::Channel, perms: Option<u64>) -> api::Channel {
        let guild = (guild != 0).then_some(guild).or(c.guild_id);
        let recipients: Vec<api::UserRef> = c
            .recipient_ids
            .iter()
            .chain(c.recipients.iter().map(|u| &u.id))
            .map(|id| api::UserRef {
                id: *id,
                name: self.display_name(guild, *id),
            })
            .collect();
        let name = c.name.clone().unwrap_or_else(|| {
            recipients
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        });
        let topic = c
            .topic
            .clone()
            .or_else(|| guild.and_then(|g| self.row::<String>("channel_topics", &pair(g, c.id))));
        let visible = match (guild, perms) {
            (None, _) => true,
            (Some(_), Some(p)) => p & VIEW_CHANNEL != 0,
            (Some(g), None) => self
                .my_id_permissions(g, c)
                .is_none_or(|p| p & VIEW_CHANNEL != 0),
        };
        api::Channel {
            id: c.id,
            kind: c.kind,
            guild,
            parent: c.parent_id,
            name,
            topic,
            position: c.position,
            nsfw: c.nsfw,
            slowmode: c.rate_limit_per_user,
            last_message: c.last_message_id,
            recipients,
            thread: c.thread_metadata.as_ref().map(|t| api::ThreadMeta {
                owner: c.owner_id.unwrap_or(0),
                archived: t.archived,
                locked: t.locked,
                message_count: c.message_count,
                member_count: c.member_count,
                applied_tags: c.applied_tags.clone(),
                joined: c.member.is_some(),
            }),
            forum_tags: c
                .available_tags
                .iter()
                .map(|t| api::ForumTag {
                    id: t.id,
                    name: t.name.clone(),
                    emoji: t.emoji_name.clone().or(t.emoji_id.map(|i| i.to_string())),
                    moderated: t.moderated,
                })
                .collect(),
            muted: false,
            visible,
            owner: c.owner_id,
            icon: c.icon.clone(),
            bitrate: c.bitrate,
            user_limit: c.user_limit,
            rtc_region: c.rtc_region.clone(),
            video_quality: c.video_quality_mode,
            flag_bits: c.flags,
            default_auto_archive_mins: c.default_auto_archive_duration,
            default_thread_slowmode: c.default_thread_rate_limit_per_user,
            default_reaction: c
                .default_reaction_emoji
                .as_ref()
                .and_then(|r| r.emoji_name.clone().or(r.emoji_id.map(|i| i.to_string()))),
            default_sort: c.default_sort_order,
            default_layout: c.default_forum_layout,
            last_pin_ms: c.last_pin_timestamp.as_deref().and_then(convert::iso_ms),
            message_request: c.is_message_request,
            spam: c.is_spam,
        }
    }

    /// A guild's channels. Without `include_hidden`, only those the user
    /// can view.
    pub fn channels(&self, guild: u64, include_hidden: bool) -> Vec<api::Channel> {
        let prefix = format!("{guild:020}:");
        let rows: Vec<wire::Channel> = self
            .reader
            .scan("channels", &prefix)
            .iter()
            .filter_map(|(_, v)| parse(v))
            .collect();
        let me = self.me_id();
        let context = me.and_then(|me| self.permission_context(guild, me));
        let overwrites = self.overwrites_in(guild);
        rows.iter()
            .map(|c| {
                let perms = context.as_ref().map(|(base, roles, me)| {
                    let id = channel_for_overwrites(c);
                    let o = overwrites
                        .iter()
                        .find(|(i, _)| *i == id)
                        .map_or(&[][..], |(_, o)| o);
                    apply_overwrites(guild, *base, *me, roles, o)
                });
                self.channel_record(guild, c, perms)
            })
            .filter(|c| include_hidden || c.visible)
            .collect()
    }

    pub fn threads(&self, parent: u64) -> Vec<api::Channel> {
        let Some((guild, _)) = self.locate(parent) else {
            return Vec::new();
        };
        self.channels(guild, true)
            .into_iter()
            .filter(|c| c.parent == Some(parent) && is_thread(c.kind))
            .collect()
    }

    pub fn private_channels(&self) -> Vec<api::Channel> {
        self.reader
            .scan("channels", &format!("{:020}:", 0))
            .iter()
            .filter_map(|(_, v)| parse::<wire::Channel>(v))
            .map(|c| self.channel_record(0, &c, None))
            .collect()
    }

    pub fn dm_channel(&self, user: u64) -> Option<u64> {
        self.private_channels()
            .into_iter()
            .find(|c| c.kind == DM && c.recipients.iter().any(|r| r.id == user))
            .map(|c| c.id)
    }

    pub fn member(&self, guild: u64, user: u64) -> Option<api::Member> {
        let m: wire::Member = match self.row("members", &pair(guild, user)) {
            Some(m) => m,
            // The user's own memberships are kept apart, by guild.
            None if self.me_id() == Some(user) => {
                let mut mine: BTreeMap<String, serde_json::Value> =
                    self.row("meta", "my_members")?;
                let mut m = mine.remove(&guild.to_string())?;
                if m.get("user").is_none_or(serde_json::Value::is_null) {
                    m["user"] = serde_json::json!({"id": user.to_string(), "username": ""});
                }
                serde_json::from_value(m).ok()?
            }
            None => return None,
        };
        convert::member(guild, &m)
    }

    /// The members the client holds, up to `limit`, and how many it holds.
    pub fn loaded_members(&self, guild: u64, limit: u32) -> (Vec<api::Member>, u32) {
        let rows = self.reader.scan("members", &format!("{guild:020}:"));
        let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
        let members = rows
            .iter()
            .filter_map(|(_, v)| parse::<wire::Member>(v))
            .filter_map(|m| convert::member(guild, &m))
            .take(limit as usize)
            .collect();
        (members, total)
    }

    /// The user's relationship with `user`: one row, by its key.
    pub fn relationship(&self, user: u64) -> Option<api::RelationshipKind> {
        let r: wire::Relationship = self.row("relationships", &key(user))?;
        convert::relationship(&r).map(|r| r.kind)
    }

    /// The sidebar as folders, top to bottom. A guild outside any folder is
    /// a folder of its own with no id. The client lists those above the
    /// folders, the newest guild first.
    pub fn guild_folders(&self) -> Vec<api::GuildFolder> {
        let ids = self.guild_ids();
        let stored: StoredSettings = self
            .row("user_settings_proto", "settings.v2")
            .unwrap_or_default();
        let folders: Vec<api::GuildFolder> = stored
            .guild_folders
            .into_iter()
            .map(|f| api::GuildFolder {
                id: f.id,
                name: f.name.filter(|n| !n.is_empty()),
                color: f.color.map(convert::rgb),
                guilds: f
                    .guild_ids
                    .into_iter()
                    .filter(|g| ids.contains(g))
                    .collect(),
            })
            .filter(|f| !f.guilds.is_empty())
            .collect();
        let placed: BTreeSet<u64> = folders.iter().flat_map(|f| f.guilds.clone()).collect();
        let mut loose: Vec<u64> = ids.into_iter().filter(|g| !placed.contains(g)).collect();
        loose.sort_unstable_by(|a, b| b.cmp(a));
        loose
            .into_iter()
            .map(|g| api::GuildFolder {
                id: None,
                name: None,
                color: None,
                guilds: vec![g],
            })
            .chain(folders)
            .collect()
    }

    /// A channel's read state. A channel without a row of its own was read
    /// up to when the user joined its guild.
    pub fn read_state(&self, channel: u64) -> Option<api::ReadState> {
        let (guild, c) = self.locate(channel)?;
        let stored: Option<StoredReadState> = self.row("read_states", &key(channel));
        let joined = self.guild_record(guild).and_then(|g| g.joined_at_ms);
        Some(api::ReadState {
            channel,
            unread: unread(c.last_message_id, stored.as_ref(), joined),
            mentions: stored.as_ref().map_or(0, |s| s.mention_count),
            last_read: stored.as_ref().and_then(|s| s.ack_message_id),
            manual: false,
        })
    }

    /// A guild's read state over the channels the user can view. It is
    /// unread when a text or announcement channel that isn't muted has a
    /// message after the user's last read one, and never in a muted guild.
    /// The mentions count every channel, muted or not.
    pub fn guild_read_state(&self, guild: u64) -> api::GuildReadState {
        let channels = self.channels(guild, false);
        let keys: Vec<String> = channels.iter().map(|c| key(c.id)).collect();
        let states: BTreeMap<u64, StoredReadState> = self
            .reader
            .get_many("read_states", &keys)
            .into_iter()
            .filter_map(|(k, v)| Some((k.parse().ok()?, parse(&v)?)))
            .collect();
        let settings: StoredGuildSettings = self
            .row("user_guild_settings", &key(guild))
            .unwrap_or_default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let muted: BTreeSet<u64> = settings
            .channel_overrides
            .iter()
            .filter(|o| o.muted && !expired(o.mute_config.as_ref(), now))
            .map(|o| o.channel_id)
            .collect();
        let guild_muted = settings.muted && !expired(settings.mute_config.as_ref(), now);
        let joined = self.guild_record(guild).and_then(|g| g.joined_at_ms);
        let mut out = api::GuildReadState {
            guild,
            unread: false,
            mentions: 0,
        };
        for c in &channels {
            let s = states.get(&c.id);
            out.mentions += s.map_or(0, |s| s.mention_count);
            let quiet = guild_muted
                || muted.contains(&c.id)
                || c.parent.is_some_and(|p| muted.contains(&p));
            if !quiet && UNREAD_KINDS.contains(&c.kind) && unread(c.last_message, s, joined) {
                out.unread = true;
            }
        }
        out
    }

    pub fn relationships(&self) -> Vec<api::Relationship> {
        self.reader
            .scan("relationships", "")
            .iter()
            .filter_map(|(_, v)| parse::<wire::Relationship>(v))
            .filter_map(|r| convert::relationship(&r))
            .collect()
    }

    /// Nickname in `guild`, else global name, else username.
    pub fn display_name(&self, guild: Option<u64>, user: u64) -> String {
        let nick = guild
            .and_then(|g| self.member(g, user))
            .and_then(|m| m.nick);
        let u = self.user(user);
        nick.or(u.as_ref().and_then(|u| u.global_name.clone()))
            .or(u.map(|u| u.username))
            .unwrap_or_default()
    }

    fn message_record(&self, guild: Option<u64>, m: &wire::Message) -> api::Message {
        let names = |g: Option<u64>, u: u64| self.display_name(g, u);
        let author_of = |channel: u64, id: u64| {
            self.row::<wire::Message>("messages", &pair(channel, id))
                .and_then(|m| m.author.map(|a| a.id))
        };
        convert::message(m, guild, None, &names, &author_of)
    }

    pub fn message(&self, channel: u64, id: u64) -> Option<api::Message> {
        let m: wire::Message = self.row("messages", &pair(channel, id))?;
        let guild = self.locate(channel).map(|(g, _)| g).filter(|g| *g != 0);
        Some(self.message_record(guild, &m))
    }

    /// The author of message `id` in the channel the user has open, for a
    /// target that names only the message.
    pub fn message_in_selected(&self, id: u64) -> Option<api::Message> {
        let (_, channel) = self.selection()?;
        self.message(channel?, id)
    }

    /// Newest first, older than `before` if given, at most `limit`.
    pub fn loaded_messages(
        &self,
        channel: u64,
        before: Option<u64>,
        limit: u32,
    ) -> Vec<api::Message> {
        let guild = self.locate(channel).map(|(g, _)| g).filter(|g| *g != 0);
        self.reader
            .scan("messages", &format!("{channel:020}:"))
            .iter()
            .rev()
            .filter(|(k, _)| before.is_none_or(|b| second(k).is_some_and(|id| id < b)))
            .filter_map(|(_, v)| parse::<wire::Message>(v))
            .take(limit as usize)
            .map(|m| self.message_record(guild, &m))
            .collect()
    }

    pub fn permission_overwrites(&self, channel: u64) -> Vec<api::Overwrite> {
        let Some((guild, _)) = self.locate(channel).filter(|(g, _)| *g != 0) else {
            return Vec::new();
        };
        self.overwrites(guild, channel)
    }

    fn overwrites(&self, guild: u64, channel: u64) -> Vec<api::Overwrite> {
        self.row::<Vec<wire::Overwrite>>("channel_overwrites", &pair(guild, channel))
            .unwrap_or_default()
            .iter()
            .map(overwrite)
            .collect()
    }

    /// Every channel's overwrites in `guild`, by channel.
    fn overwrites_in(&self, guild: u64) -> Vec<(u64, Vec<api::Overwrite>)> {
        self.reader
            .scan("channel_overwrites", &format!("{guild:020}:"))
            .iter()
            .filter_map(|(k, v)| {
                let o: Vec<wire::Overwrite> = parse(v)?;
                Some((second(k)?, o.iter().map(overwrite).collect()))
            })
            .collect()
    }

    /// A member's guild-wide permissions and roles, and the user.
    fn permission_context(&self, guild: u64, user: u64) -> Option<(u64, Vec<u64>, u64)> {
        let g = self.guild_record(guild)?;
        let owner = g.props().owner_id;
        // A client may keep no member row for the user's own membership, so
        // the user is a member with only @everyone's role until it has one.
        let roles = match self.member(guild, user) {
            Some(m) => m.roles,
            None if owner == Some(user) || self.me_id() == Some(user) => Vec::new(),
            None => return None,
        };
        if owner == Some(user) {
            return Some((ALL_PERMISSIONS, roles, user));
        }
        let role_bits = |id: u64| {
            g.roles
                .iter()
                .find(|r| r.id == id)
                .map_or(0, |r| r.permissions)
        };
        let bits = roles
            .iter()
            .fold(role_bits(guild), |b, r| b | role_bits(*r));
        let base = if bits & ADMINISTRATOR == 0 {
            bits
        } else {
            ALL_PERMISSIONS
        };
        Some((base, roles, user))
    }

    fn my_id_permissions(&self, guild: u64, c: &wire::Channel) -> Option<u64> {
        let (base, roles, me) = self.permission_context(guild, self.me_id()?)?;
        let o = self.overwrites(guild, channel_for_overwrites(c));
        Some(apply_overwrites(guild, base, me, &roles, &o))
    }

    /// `user`'s permissions in a channel or guild.
    pub fn member_permissions(&self, user: u64, channel_or_guild: u64) -> Option<u64> {
        if let Some((base, _, _)) = self.permission_context(channel_or_guild, user) {
            return Some(base);
        }
        let (guild, c) = self.locate(channel_or_guild).filter(|(g, _)| *g != 0)?;
        let (base, roles, user) = self.permission_context(guild, user)?;
        let o = self.overwrites(guild, channel_for_overwrites(&c));
        Some(apply_overwrites(guild, base, user, &roles, &o))
    }

    pub fn my_permissions(&self, channel_or_guild: u64) -> u64 {
        self.me_id()
            .and_then(|me| self.member_permissions(me, channel_or_guild))
            .unwrap_or(0)
    }

    /// One of the user's own settings by its `my-setting` key, from the
    /// settings the client keeps as protobuf. `status.show-current-game`
    /// ("Share my activity") is read; others are `None`.
    pub fn my_setting(&self, key: &str) -> Option<String> {
        // PreloadedUserSettings.status (11), StatusSettings.show_current_game
        // (3), a BoolValue whose value is field 1. Unset is on.
        const PATHS: &[(&str, &[u64])] = &[("status.show-current-game", &[11, 3])];
        let (_, path) = PATHS.iter().find(|(k, _)| *k == key)?;
        let proto = self
            .reader
            .get("user_settings_proto", "settings.preloaded")?;
        let mut msg: &[u8] = &proto;
        for field in *path {
            match proto_field(msg, *field) {
                Some(inner) => msg = inner,
                None => return Some("true".into()),
            }
        }
        Some((proto_varint_field(msg, 1).unwrap_or(0) != 0).to_string())
    }

    /// The row the client keeps for `target`, as its JSON.
    pub fn raw_json(&self, target: &api::Target) -> Option<String> {
        let raw = match target {
            api::Target::Message(m) => self.reader.get("messages", &pair(m.channel, m.id))?,
            api::Target::User((u, _)) => self.reader.get("users", &key(u.id))?,
            api::Target::Channel(c) => {
                let (guild, _) = self.locate(c.id)?;
                self.reader.get("channels", &pair(guild, c.id))?
            }
            api::Target::Guild(g) => self.reader.get("guilds", &key(g.id))?,
            _ => return None,
        };
        String::from_utf8(raw).ok()
    }

    /// The colour of a member's highest coloured role.
    pub fn member_color(&self, guild: u64, user: u64) -> Option<u32> {
        let mine = self.member(guild, user)?.roles;
        let g = self.guild_record(guild)?;
        let mut roles: Vec<&wire::Role> = g
            .roles
            .iter()
            .filter(|r| r.color != 0 && mine.contains(&r.id))
            .collect();
        roles.sort_by_key(|r| std::cmp::Reverse(r.position));
        roles.first().map(|r| r.color)
    }
}

/// The channel kinds whose new messages mark a guild unread: text and
/// announcement channels.
const UNREAD_KINDS: [u16; 2] = [0, 5];
/// Discord's epoch, in Unix milliseconds.
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// A `read_states` row.
#[derive(serde::Deserialize)]
struct StoredReadState {
    #[serde(default, deserialize_with = "wire::opt_snowflake")]
    ack_message_id: Option<u64>,
    /// The channel's newest message, as the client last saw it.
    #[serde(default, deserialize_with = "wire::opt_snowflake")]
    last_message_id: Option<u64>,
    #[serde(default, deserialize_with = "wire::nullable")]
    mention_count: u32,
}

/// Whether a channel whose newest message is `last` has one after the
/// user's last read one. Without a row, that is the guild's join time.
fn unread(last: Option<u64>, s: Option<&StoredReadState>, joined_ms: Option<u64>) -> bool {
    let last = last.max(s.and_then(|s| s.last_message_id)).unwrap_or(0);
    let ack = match s.and_then(|s| s.ack_message_id) {
        Some(ack) => ack,
        None => joined_ms.map_or(u64::MAX, |ms| ms.saturating_sub(DISCORD_EPOCH) << 22),
    };
    last > ack
}

/// A `user_guild_settings` row, as much as the read state needs.
#[derive(serde::Deserialize, Default)]
struct StoredGuildSettings {
    #[serde(default, deserialize_with = "wire::nullable")]
    muted: bool,
    mute_config: Option<MuteConfig>,
    #[serde(default, deserialize_with = "wire::nullable")]
    channel_overrides: Vec<StoredOverride>,
}

#[derive(serde::Deserialize)]
struct StoredOverride {
    #[serde(deserialize_with = "wire::snowflake")]
    channel_id: u64,
    #[serde(default, deserialize_with = "wire::nullable")]
    muted: bool,
    mute_config: Option<MuteConfig>,
}

#[derive(serde::Deserialize)]
struct MuteConfig {
    end_time: Option<String>,
}

/// Whether a mute with `config` ended before `now`. A mute without an end
/// lasts until the user turns it off.
fn expired(config: Option<&MuteConfig>, now: u64) -> bool {
    config
        .and_then(|c| c.end_time.as_deref())
        .and_then(convert::iso_ms)
        .is_some_and(|end| end <= now)
}

/// `user_settings_proto`'s `settings.v2`: the sidebar's folders.
#[derive(serde::Deserialize, Default)]
struct StoredSettings {
    #[serde(default, deserialize_with = "wire::nullable")]
    guild_folders: Vec<StoredFolder>,
}

#[derive(serde::Deserialize)]
struct StoredFolder {
    id: Option<u64>,
    name: Option<String>,
    color: Option<u32>,
    #[serde(default, deserialize_with = "wire::snowflakes")]
    guild_ids: Vec<u64>,
}

/// A guild's row: the gateway's `properties`, its roles and counts.
#[derive(serde::Deserialize)]
struct StoredGuild {
    #[serde(default)]
    properties: serde_json::Value,
    #[serde(default)]
    roles: Vec<wire::Role>,
    member_count: Option<u32>,
    joined_at_ms: Option<u64>,
}

impl StoredGuild {
    fn props(&self) -> wire::GuildProperties {
        serde_json::from_value(self.properties.clone()).unwrap_or_default()
    }

    /// The boosts, which the guest keeps with the properties.
    fn boosts(&self) -> u32 {
        self.properties
            .get("premium_subscription_count")
            .and_then(serde_json::Value::as_u64)
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    }
}

/// A thread takes its parent's overwrites.
fn channel_for_overwrites(c: &wire::Channel) -> u64 {
    match c.parent_id {
        Some(parent) if is_thread(c.kind) => parent,
        _ => c.id,
    }
}

/// `base` with a channel's overwrites applied, in Discord's order: the
/// `@everyone` overwrite, then the member's roles' together, then the
/// member's own.
fn apply_overwrites(guild: u64, base: u64, user: u64, roles: &[u64], o: &[api::Overwrite]) -> u64 {
    if base & ADMINISTRATOR != 0 {
        return ALL_PERMISSIONS;
    }
    let apply = |bits: u64, allow: u64, deny: u64| (bits & !deny) | allow;
    let mut bits = base;
    if let Some(e) = o.iter().find(|o| !o.member && o.id == guild) {
        bits = apply(bits, e.allow, e.deny);
    }
    let (allow, deny) = o
        .iter()
        .filter(|o| !o.member && roles.contains(&o.id))
        .fold((0, 0), |(a, d), o| (a | o.allow, d | o.deny));
    bits = apply(bits, allow, deny);
    if let Some(m) = o.iter().find(|o| o.member && o.id == user) {
        bits = apply(bits, m.allow, m.deny);
    }
    bits
}

fn overwrite(o: &wire::Overwrite) -> api::Overwrite {
    api::Overwrite {
        id: o.id,
        member: o.kind == 1,
        allow: o.allow,
        deny: o.deny,
    }
}

fn user(u: &wire::User) -> api::User {
    let mut out = api::User {
        id: u.id,
        username: u.username.clone().unwrap_or_default(),
        global_name: u.global_name.clone(),
        bot: u.bot,
        system: u.system,
        public_flags: u.public_flags,
        accent: u.accent_color.map(convert::rgb),
        ..Default::default()
    };
    convert::user_fields(u, &mut out);
    out
}

#[cfg(test)]
mod tests;

/// A protobuf varint at `b[*i..]`, moving `i` past it.
fn proto_varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let x = *b.get(*i)?;
        *i += 1;
        v |= u64::from(x & 0x7f) << shift;
        if x < 0x80 {
            return Some(v);
        }
    }
    None
}

/// The bytes of length-delimited field `want` in message `b`, the last one
/// as protobuf merges them.
fn proto_field(b: &[u8], want: u64) -> Option<&[u8]> {
    let mut i = 0;
    let mut found = None;
    while i < b.len() {
        let key = proto_varint(b, &mut i)?;
        match key & 7 {
            0 => {
                proto_varint(b, &mut i)?;
            }
            1 => i += 8,
            2 => {
                let len = usize::try_from(proto_varint(b, &mut i)?).ok()?;
                let body = b.get(i..i.checked_add(len)?)?;
                if key >> 3 == want {
                    found = Some(body);
                }
                i += len;
            }
            5 => i += 4,
            _ => return None,
        }
    }
    found
}

/// Varint field `want` of message `b`.
fn proto_varint_field(b: &[u8], want: u64) -> Option<u64> {
    let mut i = 0;
    let mut found = None;
    while i < b.len() {
        let key = proto_varint(b, &mut i)?;
        match key & 7 {
            0 => {
                let v = proto_varint(b, &mut i)?;
                if key >> 3 == want {
                    found = Some(v);
                }
            }
            1 => i += 8,
            2 => {
                let len = usize::try_from(proto_varint(b, &mut i)?).ok()?;
                i = i.checked_add(len)?;
            }
            5 => i += 4,
            _ => return None,
        }
    }
    found
}
