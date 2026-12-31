//! An in-process Discord: the REST API under `/api/v10` and a gateway at
//! `/gateway`, sharing one world of guilds, channels, roles and messages.
//!
//! The bot reaches it through `DISCORD_API_URL`, which serenity uses as an HTTP
//! proxy base; `GET /gateway/bot` then points the shard here. Every request is
//! checked by [`validate::check`] against Discord's OpenAPI spec and the
//! documented rendering rules, and every gateway payload the mock sends is
//! parsed with serenity's own models first, so the mock cannot drift into
//! shapes real Discord never sends.
//!
//! Tests act as Discord users through [`MockDiscord`]: run commands, click
//! components, post messages and change roles and channels. Each such action
//! changes the mock's state first and then dispatches the gateway event, as
//! Discord does. Methods that name a channel, role or member act on one guild:
//! the first, or the one chosen with [`MockDiscord::guild`].

mod gateway;
mod rest;
pub mod validate;

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

pub const BOT_TOKEN: &str = "MTEwMDAwMDAwMDAwMDAwMDAwMQ.e2e.mock-token";
pub const APP_ID: &str = "1100000000000000001";
pub const BOT_ID: &str = "1100000000000000001";
/// The first guild; the nth guild of a world has this id plus n.
pub const GUILD_ID: &str = "1100000000000000100";
/// The server owner, who runs the slash commands in tests.
pub const OWNER_ID: &str = "1100000000000000200";
/// Usernames, for [`GuildSpec::message`] authors and [`MockDiscord::user_id`].
pub const BOT_NAME: &str = "PaceManBot";
pub const OWNER_NAME: &str = "owner";

/// The channels this bot version reads. Ports to other versions change these.
pub const PACE_CHANNEL: &str = "other-versions";
pub const RUNNER_NAMES_CHANNEL: &str = "pacemanbot-runner-names-17";
pub const LEADERBOARD_CHANNEL: &str = "pacemanbot-runner-leaderboard-17";

pub const VIEW_CHANNEL: u64 = 1 << 10;
pub const SEND_MESSAGES: u64 = 1 << 11;
pub const ATTACH_FILES: u64 = 1 << 15;
/// VIEW_CHANNEL, SEND_MESSAGES, EMBED_LINKS, ATTACH_FILES, READ_MESSAGE_HISTORY,
/// MENTION_EVERYONE, USE_EXTERNAL_EMOJIS and MANAGE_ROLES: what the bot's
/// invite link asks for.
const BOT_PERMISSIONS: u64 = VIEW_CHANNEL
    | SEND_MESSAGES
    | (1 << 14)
    | ATTACH_FILES
    | (1 << 16)
    | (1 << 17)
    | (1 << 18)
    | (1 << 28);
const EVERYONE_PERMISSIONS: u64 = VIEW_CHANNEL | SEND_MESSAGES | (1 << 16);
const ADMINISTRATOR: u64 = 1 << 3;
/// The first id given to a [`GuildSpec::member`].
const FIRST_MEMBER_ID: u64 = 1_100_000_000_000_000_300;

/// Intents a gateway event needs, per Discord's gateway docs.
fn intent_for(event: &str) -> Option<u64> {
    match event {
        "GUILD_CREATE" | "GUILD_DELETE" | "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE"
        | "GUILD_ROLE_DELETE" | "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "CHANNEL_DELETE" => {
            Some(1 << 0)
        }
        "GUILD_MEMBER_UPDATE" => Some(1 << 1),
        "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE" => Some(1 << 9),
        _ => None,
    }
}

/// The guild a test starts with. Roles, channels and members are named here;
/// their ids exist once the mock starts.
pub struct GuildSpec {
    roles: Vec<String>,
    roles_above_bot: Vec<String>,
    attach_files: bool,
    pace_channel: bool,
    channels: Vec<String>,
    messages: Vec<(String, String, String)>,
    overwrites: Vec<(String, String, u64, u64)>,
    owner_roles: Vec<String>,
    members: Vec<(String, Vec<String>)>,
}

impl GuildSpec {
    /// A public guild: only #other-versions, where the bot may upload files.
    pub fn public() -> Self {
        Self {
            roles: vec![],
            roles_above_bot: vec![],
            attach_files: true,
            pace_channel: true,
            channels: vec![],
            messages: vec![],
            overwrites: vec![],
            owner_roles: vec![],
            members: vec![],
        }
    }

    /// Roles below the bot's own role, which the bot may assign and delete.
    pub fn roles(mut self, names: &[&str]) -> Self {
        self.roles.extend(names.iter().map(|n| n.to_string()));
        self
    }

    /// Roles placed above the bot's role: Discord refuses to let the bot
    /// assign, edit or delete them.
    pub fn roles_above_bot(mut self, names: &[&str]) -> Self {
        self.roles_above_bot
            .extend(names.iter().map(|n| n.to_string()));
        self
    }

    /// Denies ATTACH_FILES to the bot in #other-versions.
    pub fn without_attach_files(mut self) -> Self {
        self.attach_files = false;
        self
    }

    /// No #other-versions, so the guild's config fails to load. Start such a
    /// world with [`crate::harness::Ready::Connected`].
    pub fn without_pace_channel(mut self) -> Self {
        self.pace_channel = false;
        self
    }

    /// An empty text channel, such as [`LEADERBOARD_CHANNEL`] or an empty
    /// [`RUNNER_NAMES_CHANNEL`].
    pub fn channel(mut self, name: &str) -> Self {
        if !self.channels.iter().any(|c| c == name) {
            self.channels.push(name.into());
        }
        self
    }

    /// A message already in `channel` (created if needed), written by the
    /// user named `author` ([`BOT_NAME`], [`OWNER_NAME`] or a
    /// [`GuildSpec::member`]). Messages keep the order they are added in.
    pub fn message(mut self, channel: &str, author: &str, content: &str) -> Self {
        self = self.channel(channel);
        self.messages
            .push((channel.into(), author.into(), content.into()));
        self
    }

    /// A private guild: #pacemanbot-runner-names-17 holds a config message with
    /// this content, posted by the bot.
    pub fn runner_names(self, content: &str) -> Self {
        self.message(RUNNER_NAMES_CHANNEL, BOT_NAME, content)
    }

    /// A permission overwrite on `channel` for `target`: "@everyone", a role
    /// name or a username.
    pub fn overwrite(mut self, channel: &str, target: &str, allow: u64, deny: u64) -> Self {
        if channel != PACE_CHANNEL {
            self = self.channel(channel);
        }
        self.overwrites
            .push((channel.into(), target.into(), allow, deny));
        self
    }

    /// Roles the owner holds besides Admin.
    pub fn owner_roles(mut self, names: &[&str]) -> Self {
        self.owner_roles.extend(names.iter().map(|n| n.to_string()));
        self
    }

    /// Another member, without admin rights, holding these roles. Look up the
    /// id with [`MockDiscord::user_id`].
    pub fn member(mut self, name: &str, roles: &[&str]) -> Self {
        self.members
            .push((name.into(), roles.iter().map(|r| r.to_string()).collect()));
        self
    }
}

/// One REST request the bot made.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub status: u16,
}

/// A Discord error the mock returns instead of handling a request. The route
/// is the path after `/api/v10`, where `*` matches one segment, e.g.
/// `/channels/*/messages`.
#[derive(Clone, Debug)]
pub struct Fault {
    method: String,
    route: String,
    status: u16,
    code: u64,
    nth: Option<usize>,
    seen: usize,
}

impl Fault {
    /// Fails every matching request with `status` and Discord JSON error `code`
    /// (0 for a plain 5xx). The message is Discord's text for that code.
    pub fn new(method: &str, route: &str, status: u16, code: u64) -> Self {
        Self {
            method: method.into(),
            route: route.into(),
            status,
            code,
            nth: None,
            seen: 0,
        }
    }

    /// Fails only the nth matching request (1-based).
    pub fn nth(mut self, n: usize) -> Self {
        self.nth = Some(n);
        self
    }

    fn fires(&mut self, method: &str, path: &str) -> bool {
        let route: Vec<&str> = self.route.trim_matches('/').split('/').collect();
        let path: Vec<&str> = path.trim_matches('/').split('/').collect();
        let matches = self.method == method
            && route.len() == path.len()
            && route.iter().zip(&path).all(|(r, p)| *r == "*" || r == p);
        if !matches {
            return false;
        }
        self.seen += 1;
        self.nth.is_none_or(|n| n == self.seen)
    }
}

/// Discord's message for a JSON error code (Opcodes and Status Codes,
/// "JSON Error Codes").
pub(crate) fn error_message(status: u16, code: u64) -> String {
    match code {
        10003 => "Unknown Channel",
        10004 => "Unknown Guild",
        10007 => "Unknown Member",
        10008 => "Unknown Message",
        10011 => "Unknown Role",
        10015 => "Unknown Webhook",
        10062 => "Unknown interaction",
        30005 => "Maximum number of guild roles reached (250)",
        40060 => "Interaction has already been acknowledged.",
        50001 => "Missing Access",
        50005 => "Cannot edit a message authored by another user",
        50013 => "Missing Permissions",
        50035 => "Invalid Form Body",
        _ => {
            return match status {
                500 => "500: Internal Server Error".into(),
                502 => "502: Bad Gateway".into(),
                503 => "503: Service Unavailable".into(),
                _ => format!("{status}: error"),
            };
        }
    }
    .into()
}

pub(crate) struct Interaction {
    pub(crate) channel_id: String,
    pub(crate) user_id: String,
    pub(crate) kind: u64,
    pub(crate) callbacks: Vec<Value>,
    pub(crate) original: Option<Value>,
    pub(crate) followups: Vec<Value>,
}

pub(crate) struct Guild {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) roles: Vec<Value>,
    pub(crate) channels: Vec<Value>,
    pub(crate) members: Vec<Value>,
    pub(crate) commands: Vec<Value>,
    /// False after the bot was removed: REST answers 403 Missing Access.
    pub(crate) joined: bool,
}

impl Guild {
    pub(crate) fn channel_id(&self, name: &str) -> Option<String> {
        self.channels
            .iter()
            .find(|c| c["name"] == name)
            .map(|c| c["id"].as_str().unwrap().to_owned())
    }

    pub(crate) fn role(&self, id: &str) -> Option<&Value> {
        self.roles.iter().find(|r| r["id"] == id)
    }

    pub(crate) fn role_id(&self, name: &str) -> Option<String> {
        self.roles
            .iter()
            .find(|r| r["name"] == name)
            .map(|r| r["id"].as_str().unwrap().to_owned())
    }

    pub(crate) fn member(&self, user_id: &str) -> Option<&Value> {
        self.members.iter().find(|m| m["user"]["id"] == user_id)
    }

    pub(crate) fn member_mut(&mut self, user_id: &str) -> Option<&mut Value> {
        self.members.iter_mut().find(|m| m["user"]["id"] == user_id)
    }

    /// The position of the bot's highest role (Permissions, "Permission
    /// Hierarchy": the bot may only assign, edit or delete roles below it).
    pub(crate) fn bot_top_position(&self) -> u64 {
        let ids = self.member(BOT_ID).map(|m| m["roles"].clone());
        ids.iter()
            .flat_map(|ids| ids.as_array().cloned().unwrap_or_default())
            .filter_map(|id| self.role(id.as_str()?))
            .filter_map(|r| r["position"].as_u64())
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn below_bot(&self, role_id: &str) -> bool {
        self.role(role_id)
            .and_then(|r| r["position"].as_u64())
            .is_some_and(|p| p < self.bot_top_position())
    }

    /// Adds a role as Create Guild Role does. That endpoint takes no position:
    /// a new role starts at the bottom (position 1, above @everyone) and every
    /// other role moves up one.
    pub(crate) fn add_role(&mut self, role: Value) {
        for r in &mut self.roles {
            let p = r["position"].as_u64().unwrap();
            if p >= 1 {
                r["position"] = json!(p + 1);
            }
        }
        self.roles.push(role);
    }

    fn permissions(&self, user_id: &str) -> u64 {
        if user_id == OWNER_ID {
            return ADMINISTRATOR;
        }
        let mut permissions = EVERYONE_PERMISSIONS;
        for id in self.member(user_id).map(|m| m["roles"].clone()).iter() {
            for id in id.as_array().into_iter().flatten() {
                let role = id.as_str().and_then(|id| self.role(id));
                if let Some(p) = role.and_then(|r| r["permissions"].as_str()) {
                    permissions |= p.parse::<u64>().unwrap();
                }
            }
        }
        permissions
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "icon": null, "icon_hash": null, "splash": null, "discovery_splash": null,
            "owner_id": OWNER_ID,
            "afk_channel_id": null, "afk_timeout": 300,
            "widget_enabled": false, "widget_channel_id": null,
            "verification_level": 0, "default_message_notifications": 1,
            "explicit_content_filter": 0, "mfa_level": 0, "nsfw_level": 0,
            "features": [], "application_id": null,
            "system_channel_id": null, "system_channel_flags": 0,
            "rules_channel_id": null, "public_updates_channel_id": null,
            "safety_alerts_channel_id": null,
            "max_presences": null, "max_members": 500000, "max_video_channel_users": 25,
            "vanity_url_code": null, "description": null, "banner": null,
            "premium_tier": 0, "premium_subscription_count": 0,
            "premium_progress_bar_enabled": false,
            "preferred_locale": "en-US",
            "emojis": [], "stickers": [],
            "roles": self.roles,
            "joined_at": "2024-01-01T00:00:00.000000+00:00",
            "large": false, "unavailable": false,
            "member_count": self.members.len(),
            "voice_states": [], "members": self.members, "channels": self.channels,
            "threads": [], "presences": [], "stage_instances": [],
            "guild_scheduled_events": [], "soundboard_sounds": [],
            "lazy": true
        })
    }
}

pub(crate) struct World {
    pub(crate) addr: SocketAddr,
    next_id: u64,
    pub(crate) guilds: Vec<Guild>,
    pub(crate) messages: HashMap<String, Vec<Value>>,
    pub(crate) uploads: HashMap<String, Vec<validate::Upload>>,
    pub(crate) interactions: HashMap<String, Interaction>,
    pub(crate) requests: Vec<Request>,
    pub(crate) violations: Vec<String>,
    pub(crate) faults: Vec<Fault>,
    /// Answer requests that break Discord's contract with 400 50035.
    pub(crate) strict: bool,
    pub(crate) sessions: Vec<UnboundedSender<(String, Value)>>,
    pub(crate) intents: u64,
    pub(crate) presences: Vec<Value>,
    /// One line per gateway frame, for failure reports.
    pub(crate) gateway_log: Vec<String>,
}

pub(crate) type Shared = Arc<Mutex<World>>;

impl World {
    pub(crate) fn snowflake(&mut self) -> String {
        self.next_id += 1;
        // Real snowflakes encode a timestamp; serenity only needs a u64.
        (1_200_000_000_000_000_000u64 + self.next_id).to_string()
    }

    pub(crate) fn guild(&self, id: &str) -> Option<&Guild> {
        self.guilds.iter().find(|g| g.id == id)
    }

    pub(crate) fn guild_mut(&mut self, id: &str) -> Option<&mut Guild> {
        self.guilds.iter_mut().find(|g| g.id == id)
    }

    /// The guild holding a channel.
    pub(crate) fn channel_guild(&self, channel_id: &str) -> Option<&Guild> {
        self.guilds
            .iter()
            .find(|g| g.channels.iter().any(|c| c["id"] == channel_id))
    }

    pub(crate) fn role_ids(&self) -> Vec<String> {
        self.guilds
            .iter()
            .flat_map(|g| &g.roles)
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect()
    }

    /// A user as messages show them; any member of any guild.
    pub(crate) fn user(&self, id: &str) -> Value {
        self.guilds
            .iter()
            .find_map(|g| g.member(id))
            .map(|m| m["user"].clone())
            .unwrap_or_else(|| user(id, "user", false))
    }

    pub(crate) fn find_message(&self, id: &str) -> Option<&Value> {
        self.messages.values().flatten().find(|m| m["id"] == id)
    }

    pub(crate) fn new_role(&mut self, name: &str, permissions: u64) -> Value {
        let id = self.snowflake();
        role(&id, name, 1, permissions)
    }

    /// Sends an event the mock built to every session that asked for its intent.
    pub(crate) fn dispatch(&mut self, event: &str, data: Value) {
        check_gateway_event(event, &data);
        self.relay(event, data);
    }

    /// Echoes the bot's own REST writes without the serenity parse check:
    /// Discord sends Components V2 messages that serenity 0.11 cannot read,
    /// and serenity logs and skips them.
    pub(crate) fn relay(&mut self, event: &str, data: Value) {
        if let Some(intent) = intent_for(event) {
            if self.intents & intent == 0 {
                return;
            }
        }
        self.sessions
            .retain(|s| s.send((event.to_owned(), data.clone())).is_ok());
    }
}

/// A message as the bot may read it. The mock app is not configured for the
/// MESSAGE_CONTENT privileged intent (the bot never asks for it), so Discord
/// empties `content`, `embeds`, `attachments` and `components` on REST and
/// gateway alike, except in the app's own messages and messages that mention
/// it (Gateway, "Message Content Intent"; Message Resource, message object
/// note [2]).
pub(crate) fn as_seen_by_bot(m: &Value) -> Value {
    let content = m["content"].as_str().unwrap_or_default();
    let mentioned = [format!("<@{BOT_ID}>"), format!("<@!{BOT_ID}>")]
        .iter()
        .any(|tag| content.contains(tag.as_str()));
    if m["author"]["id"] == BOT_ID || mentioned {
        return m.clone();
    }
    let mut m = m.clone();
    m["content"] = json!("");
    for key in ["embeds", "attachments", "components"] {
        m[key] = json!([]);
    }
    m
}

pub(crate) fn user(id: &str, name: &str, bot: bool) -> Value {
    json!({
        "id": id, "username": name, "global_name": null, "discriminator": "0",
        "avatar": null, "bot": bot, "public_flags": 0
    })
}

/// The bot as READY and `GET /users/@me` describe it.
pub(crate) fn current_user() -> Value {
    let mut u = user(BOT_ID, BOT_NAME, true);
    for (k, v) in [
        ("verified", json!(true)),
        ("mfa_enabled", json!(false)),
        ("email", Value::Null),
        ("flags", json!(0)),
        ("banner", Value::Null),
        ("accent_color", Value::Null),
        ("locale", json!("en-US")),
    ] {
        u[k] = v;
    }
    u
}

pub(crate) fn role(id: &str, name: &str, position: usize, permissions: u64) -> Value {
    json!({
        "id": id, "name": name, "color": 0, "colors": {"primary_color": 0, "secondary_color": null, "tertiary_color": null},
        "hoist": false, "icon": null, "unicode_emoji": null, "position": position,
        "permissions": permissions.to_string(), "managed": false, "mentionable": false, "flags": 0
    })
}

pub(crate) fn member(user: Value, roles: &[String]) -> Value {
    json!({
        "user": user, "nick": null, "avatar": null, "banner": null, "roles": roles,
        "joined_at": "2024-01-01T00:00:00.000000+00:00", "premium_since": null,
        "deaf": false, "mute": false, "flags": 0, "pending": false,
        "communication_disabled_until": null
    })
}

pub(crate) fn text_channel(
    guild_id: &str,
    id: &str,
    name: &str,
    position: usize,
    overwrites: Value,
) -> Value {
    json!({
        "id": id, "type": 0, "guild_id": guild_id, "name": name, "position": position,
        "permission_overwrites": overwrites, "topic": null, "nsfw": false,
        "last_message_id": null, "rate_limit_per_user": 0, "parent_id": null, "flags": 0
    })
}

/// Whether serenity can read a gateway payload the mock is about to send.
fn gateway_event_error(event: &str, data: &Value) -> Option<String> {
    use serenity::model::event::{Event, GatewayEvent};
    let frame = json!({"op": 0, "s": 1, "t": event, "d": data});
    match serde_json::from_value::<GatewayEvent>(frame) {
        Ok(GatewayEvent::Dispatch(_, Event::Unknown(_))) => Some(format!(
            "mock sent a gateway event serenity does not know: {event}"
        )),
        Ok(_) => None,
        Err(err) => Some(format!(
            "mock built an invalid {event} payload: {err}\n{data:#}"
        )),
    }
}

/// Panics if serenity cannot read a gateway payload the mock is about to send.
fn check_gateway_event(event: &str, data: &Value) {
    if let Some(err) = gateway_event_error(event, data) {
        panic!("{err}");
    }
}

/// Builds one guild from its spec. `users` maps member names to ids, shared
/// by every guild of the world.
fn add_guild(w: &mut World, n: usize, spec: &GuildSpec, users: &mut Vec<String>) {
    let id = (GUILD_ID.parse::<u64>().unwrap() + n as u64).to_string();
    let name = match n {
        0 => "PaceMan E2E".to_owned(),
        _ => format!("PaceMan E2E {}", n + 1),
    };
    let mut roles = vec![role(&id, "@everyone", 0, EVERYONE_PERMISSIONS)];
    let mut push_role = |w: &mut World, name: &str, permissions: u64| {
        let role_id = w.snowflake();
        roles.push(role(&role_id, name, roles.len(), permissions));
        role_id
    };
    for name in &spec.roles {
        push_role(w, name, 0);
    }
    let admin_role = push_role(w, "Admin", ADMINISTRATOR);
    let bot_role = push_role(w, BOT_NAME, BOT_PERMISSIONS);
    for name in &spec.roles_above_bot {
        push_role(w, name, 0);
    }
    let role_ids = |names: &[String]| -> Vec<String> {
        names
            .iter()
            .map(|n| {
                let r = roles.iter().find(|r| r["name"] == n.as_str());
                let r = r.unwrap_or_else(|| panic!("no role {n:?} in the GuildSpec"));
                r["id"].as_str().unwrap().to_owned()
            })
            .collect()
    };
    let mut owner_roles = vec![admin_role];
    owner_roles.extend(role_ids(&spec.owner_roles));
    let mut members = vec![
        member(user(BOT_ID, BOT_NAME, true), &[bot_role]),
        member(user(OWNER_ID, OWNER_NAME, false), &owner_roles),
    ];
    for (name, member_roles) in &spec.members {
        let k = users.iter().position(|u| u == name).unwrap_or_else(|| {
            users.push(name.clone());
            users.len() - 1
        });
        let user_id = (FIRST_MEMBER_ID + k as u64).to_string();
        members.push(member(user(&user_id, name, false), &role_ids(member_roles)));
    }

    let mut names: Vec<&str> = vec![];
    if spec.pace_channel {
        names.push(PACE_CHANNEL);
    }
    names.extend(spec.channels.iter().map(String::as_str));
    let mut channels = vec![];
    for (position, channel) in names.iter().enumerate() {
        let mut overwrites = vec![];
        if *channel == PACE_CHANNEL && !spec.attach_files {
            overwrites.push(
                json!({"id": BOT_ID, "type": 1, "allow": "0", "deny": ATTACH_FILES.to_string()}),
            );
        }
        for (c, target, allow, deny) in &spec.overwrites {
            if c != channel {
                continue;
            }
            let (target_id, kind) = match roles.iter().find(|r| r["name"] == target.as_str()) {
                Some(r) => (r["id"].clone(), 0),
                None => {
                    let m = members
                        .iter()
                        .find(|m| m["user"]["username"] == target.as_str());
                    let m = m.unwrap_or_else(|| panic!("no role or member {target:?}"));
                    (m["user"]["id"].clone(), 1)
                }
            };
            overwrites.push(json!({
                "id": target_id, "type": kind,
                "allow": allow.to_string(), "deny": deny.to_string()
            }));
        }
        let channel_id = w.snowflake();
        channels.push(text_channel(
            &id,
            &channel_id,
            channel,
            position,
            Value::Array(overwrites),
        ));
    }
    let guild = Guild {
        id,
        name,
        roles,
        channels,
        members,
        commands: vec![],
        joined: true,
    };
    check_gateway_event("GUILD_CREATE", &guild.to_json());
    let seeds: Vec<(String, String, String)> = spec
        .messages
        .iter()
        .map(|(channel, author, content)| {
            let author = guild
                .members
                .iter()
                .find(|m| m["user"]["username"] == author.as_str())
                .unwrap_or_else(|| panic!("no member named {author:?}"));
            (
                guild.channel_id(channel).unwrap(),
                author["user"]["id"].as_str().unwrap().to_owned(),
                content.clone(),
            )
        })
        .collect();
    w.guilds.push(guild);
    for (channel_id, author, content) in seeds {
        let message = rest::message(w, &channel_id, &author, &json!({"content": content}), &[]);
        w.messages.entry(channel_id).or_default().push(message);
    }
}

/// The mock Discord, seen from one of its guilds.
#[derive(Clone)]
pub struct MockDiscord {
    world: Shared,
    guild: String,
}

impl MockDiscord {
    /// Starts the mock with one guild per spec, the first with [`GUILD_ID`].
    pub async fn start(specs: Vec<GuildSpec>) -> Self {
        assert!(!specs.is_empty(), "a world needs at least one guild");
        let world = Arc::new(Mutex::new(World {
            addr: "127.0.0.1:0".parse().unwrap(),
            next_id: 1000,
            guilds: vec![],
            messages: HashMap::new(),
            uploads: HashMap::new(),
            interactions: HashMap::new(),
            requests: vec![],
            violations: vec![],
            faults: vec![],
            strict: false,
            sessions: vec![],
            intents: 0,
            presences: vec![],
            gateway_log: vec![],
        }));
        {
            let mut w = world.lock().unwrap();
            let mut users = vec![];
            for (n, spec) in specs.iter().enumerate() {
                add_guild(&mut w, n, spec, &mut users);
            }
        }
        let addr = rest::serve(world.clone()).await;
        world.lock().unwrap().addr = addr;
        Self {
            world,
            guild: GUILD_ID.into(),
        }
    }

    /// The same mock, seen from its nth guild (0-based).
    pub fn guild(&self, n: usize) -> MockDiscord {
        let id = self.world.lock().unwrap().guilds[n].id.clone();
        Self {
            world: self.world.clone(),
            guild: id,
        }
    }

    pub fn guild_id(&self) -> &str {
        &self.guild
    }

    fn with_guild<T>(&self, f: impl FnOnce(&Guild) -> T) -> T {
        let w = self.world.lock().unwrap();
        f(w.guild(&self.guild).unwrap())
    }

    /// The base URL for `DISCORD_API_URL`.
    pub fn url(&self) -> String {
        format!("http://{}", self.world.lock().unwrap().addr)
    }

    pub fn port(&self) -> u16 {
        self.world.lock().unwrap().addr.port()
    }

    pub fn role_id(&self, name: &str) -> Option<String> {
        self.with_guild(|g| g.role_id(name))
    }

    pub fn role_names(&self) -> Vec<String> {
        self.with_guild(|g| {
            g.roles
                .iter()
                .map(|r| r["name"].as_str().unwrap().to_owned())
                .collect()
        })
    }

    pub fn channel_id(&self, name: &str) -> Option<String> {
        self.with_guild(|g| g.channel_id(name))
    }

    /// The id of the member with this username.
    pub fn user_id(&self, name: &str) -> String {
        self.with_guild(|g| {
            let m = g.members.iter().find(|m| m["user"]["username"] == name);
            let m = m.unwrap_or_else(|| panic!("no member named {name:?}"));
            m["user"]["id"].as_str().unwrap().to_owned()
        })
    }

    /// The names of the roles a member holds now, sorted.
    pub fn member_roles(&self, user_id: &str) -> Vec<String> {
        self.with_guild(|g| {
            let m = g
                .member(user_id)
                .unwrap_or_else(|| panic!("no member {user_id}"));
            let mut names: Vec<String> = m["roles"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|id| g.role(id.as_str()?))
                .map(|r| r["name"].as_str().unwrap().to_owned())
                .collect();
            names.sort();
            names
        })
    }

    /// Messages in a channel, oldest first, as Discord stores them.
    pub fn messages(&self, channel: &str) -> Vec<Value> {
        let id = self
            .channel_id(channel)
            .unwrap_or_else(|| panic!("no #{channel}"));
        let w = self.world.lock().unwrap();
        w.messages.get(&id).cloned().unwrap_or_default()
    }

    /// The files uploaded with a message.
    pub fn uploads(&self, message_id: &str) -> Vec<validate::Upload> {
        let w = self.world.lock().unwrap();
        w.uploads.get(message_id).cloned().unwrap_or_default()
    }

    /// Every REST request the bot made, in every guild.
    pub fn requests(&self) -> Vec<Request> {
        self.world.lock().unwrap().requests.clone()
    }

    pub fn violations(&self) -> Vec<String> {
        self.world.lock().unwrap().violations.clone()
    }

    pub fn gateway_log(&self) -> Vec<String> {
        self.world.lock().unwrap().gateway_log.clone()
    }

    pub fn presences(&self) -> Vec<Value> {
        self.world.lock().unwrap().presences.clone()
    }

    /// The slash commands the bot registered in this guild.
    pub fn commands(&self) -> Vec<Value> {
        self.with_guild(|g| g.commands.clone())
    }

    /// Returns Discord errors for matching requests from now on. The request
    /// is still validated and recorded, but changes nothing.
    pub fn fail(&self, fault: Fault) {
        self.world.lock().unwrap().faults.push(fault);
    }

    /// From now on, a request that breaks Discord's contract (any entry in
    /// [`MockDiscord::violations`]) gets 400 `50035 Invalid Form Body` and
    /// changes nothing, as Discord would answer.
    pub fn strict(&self) {
        self.world.lock().unwrap().strict = true;
    }

    /// Waits until the bot has registered its commands in every guild it is in.
    pub async fn wait_for_commands(&self, bot_log: &dyn Fn() -> String) {
        let world = self.world.clone();
        super::eventually(
            "the bot to register its slash commands",
            Duration::from_secs(30),
            bot_log,
            || {
                let w = world.lock().unwrap();
                let done = w
                    .guilds
                    .iter()
                    .filter(|g| g.joined)
                    .all(|g| !g.commands.is_empty());
                async move { done.then_some(()) }
            },
        )
        .await
    }

    /// How many guilds the bot is in.
    pub fn joined_guilds(&self) -> usize {
        let w = self.world.lock().unwrap();
        w.guilds.iter().filter(|g| g.joined).count()
    }

    /// Forgets registered commands, so a restarted bot can be awaited again.
    pub(crate) fn forget_commands(&self) {
        for g in &mut self.world.lock().unwrap().guilds {
            g.commands.clear();
        }
    }

    /// The owner runs a slash command in #other-versions; returns the interaction token.
    pub fn run_command(&self, name: &str, options: Value) -> String {
        self.run_command_as(OWNER_ID, PACE_CHANNEL, name, options)
    }

    /// A member runs a registered slash command in a channel.
    pub fn run_command_as(
        &self,
        user_id: &str,
        channel: &str,
        name: &str,
        options: Value,
    ) -> String {
        let command_id = self.with_guild(|g| {
            let command = g.commands.iter().find(|c| c["name"] == name);
            command.unwrap_or_else(|| panic!("the bot did not register /{name}"))["id"].clone()
        });
        let interaction = json!({"type": 2, "data": {
            "id": command_id, "name": name, "type": 1, "options": options, "guild_id": self.guild
        }});
        self.raw_interaction(user_id, channel, interaction)
    }

    /// Sends any INTERACTION_CREATE from a member in a channel: `interaction`
    /// gives `type` and `data`; the mock adds ids, token, member and channel.
    /// Serenity must still be able to read it.
    pub fn raw_interaction(&self, user_id: &str, channel: &str, interaction: Value) -> String {
        let channel_id = self
            .channel_id(channel)
            .unwrap_or_else(|| panic!("no #{channel}"));
        self.interact(user_id, &channel_id, interaction)
    }

    /// A member clicks a button on a message: panics unless the message has an
    /// enabled button with this custom id, as Discord's client offers no other.
    pub fn click(&self, user_id: &str, message_id: &str, custom_id: &str) -> String {
        let (message, component) = self.component(message_id, custom_id);
        assert_eq!(component["type"], 2, "{custom_id} is not a button");
        let interaction = json!({"type": 3, "message": message, "data": {
            "custom_id": custom_id, "component_type": 2
        }});
        self.interact(
            user_id,
            message["channel_id"].as_str().unwrap(),
            interaction,
        )
    }

    /// A member picks options in a string select menu on a message: panics
    /// unless the menu is enabled, every value is one of its options and the
    /// count is within `min_values..=max_values`.
    pub fn select(
        &self,
        user_id: &str,
        message_id: &str,
        custom_id: &str,
        values: &[&str],
    ) -> String {
        let (message, menu) = self.component(message_id, custom_id);
        assert_eq!(menu["type"], 3, "{custom_id} is not a string select menu");
        let offered: Vec<&Value> = menu["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| &o["value"])
            .collect();
        for v in values {
            assert!(
                offered.iter().any(|o| *o == v),
                "{custom_id} offers no option {v:?}; it offers {offered:?}"
            );
        }
        let min = menu["min_values"].as_u64().unwrap_or(1) as usize;
        let max = menu["max_values"].as_u64().unwrap_or(1) as usize;
        assert!(
            (min..=max).contains(&values.len()),
            "{custom_id} takes {min}..={max} values, not {}",
            values.len()
        );
        let interaction = json!({"type": 3, "message": message, "data": {
            "custom_id": custom_id, "component_type": 3, "values": values
        }});
        self.interact(
            user_id,
            message["channel_id"].as_str().unwrap(),
            interaction,
        )
    }

    /// A stored message and its enabled component with `custom_id`.
    fn component(&self, message_id: &str, custom_id: &str) -> (Value, Value) {
        fn find(components: &Value, custom_id: &str) -> Option<Value> {
            components.as_array()?.iter().find_map(|c| {
                if c["custom_id"] == custom_id {
                    return Some(c.clone());
                }
                find(&c["components"], custom_id)
                    .or_else(|| find(&json!([c.get("accessory")?]), custom_id))
            })
        }
        let w = self.world.lock().unwrap();
        let message = w
            .find_message(message_id)
            .unwrap_or_else(|| panic!("no message {message_id}"))
            .clone();
        let component = find(&message["components"], custom_id)
            .unwrap_or_else(|| panic!("message {message_id} has no component {custom_id:?}"));
        assert!(
            component["disabled"] != true,
            "{custom_id} is disabled: Discord does not let users use it"
        );
        (message, component)
    }

    fn interact(&self, user_id: &str, channel_id: &str, mut interaction: Value) -> String {
        let mut w = self.world.lock().unwrap();
        let id = w.snowflake();
        let token = format!("interaction-token-{id}");
        let guild = w.channel_guild(channel_id).expect("channel in a guild");
        let guild_id = guild.id.clone();
        let channel = guild
            .channels
            .iter()
            .find(|c| c["id"] == channel_id)
            .cloned();
        // A member who left may still have an interaction in flight.
        let mut member = guild
            .member(user_id)
            .cloned()
            .unwrap_or_else(|| member(user(user_id, "former member", false), &[]));
        member["permissions"] = json!(guild.permissions(user_id).to_string());
        let extra = json!({
            "id": id, "application_id": APP_ID, "token": token, "version": 1,
            "guild_id": guild_id, "channel_id": channel_id, "channel": channel,
            "member": member, "app_permissions": BOT_PERMISSIONS.to_string(),
            "locale": "en-US", "guild_locale": "en-US", "entitlements": [],
            "authorizing_integration_owners": {"0": guild_id}, "context": 0
        });
        for (k, v) in extra.as_object().unwrap() {
            interaction[k] = v.clone();
        }
        w.interactions.insert(
            token.clone(),
            Interaction {
                channel_id: channel_id.into(),
                user_id: user_id.into(),
                kind: interaction["type"].as_u64().unwrap_or(2),
                callbacks: vec![],
                original: None,
                followups: vec![],
            },
        );
        w.dispatch("INTERACTION_CREATE", interaction);
        token
    }

    /// The bot's final visible reply to an interaction.
    pub async fn reply(&self, token: &str, bot_log: &dyn Fn() -> String) -> Value {
        let world = self.world.clone();
        super::eventually(
            "the bot to answer the interaction",
            Duration::from_secs(20),
            bot_log,
            || {
                let reply = world
                    .lock()
                    .unwrap()
                    .interactions
                    .get(token)
                    .and_then(|i| i.original.clone());
                async move { reply }
            },
        )
        .await
    }

    /// The follow-up messages the bot posted for an interaction, in order.
    pub fn followups(&self, token: &str) -> Vec<Value> {
        let w = self.world.lock().unwrap();
        w.interactions
            .get(token)
            .map(|i| i.followups.clone())
            .unwrap_or_default()
    }

    pub fn interaction_callbacks(&self, token: &str) -> Vec<Value> {
        let w = self.world.lock().unwrap();
        w.interactions
            .get(token)
            .map(|i| i.callbacks.clone())
            .unwrap_or_default()
    }

    /// Changes this guild and sends the gateway event Discord would.
    fn change(&self, f: impl FnOnce(&mut World, &str)) {
        let mut w = self.world.lock().unwrap();
        f(&mut w, &self.guild);
    }

    /// An admin creates a role (no permissions) in Discord; returns its id.
    pub fn create_role(&self, name: &str) -> String {
        let mut id = String::new();
        self.change(|w, g| {
            let role = w.new_role(name, 0);
            id = role["id"].as_str().unwrap().to_owned();
            w.guild_mut(g).unwrap().add_role(role.clone());
            w.dispatch("GUILD_ROLE_CREATE", json!({"guild_id": g, "role": role}));
        });
        id
    }

    /// An admin renames a role (GUILD_ROLE_UPDATE).
    pub fn rename_role(&self, name: &str, new_name: &str) {
        self.change(|w, g| {
            let guild = w.guild_mut(g).unwrap();
            let role = guild.roles.iter_mut().find(|r| r["name"] == name);
            let role = role.unwrap_or_else(|| panic!("no role {name:?}"));
            role["name"] = json!(new_name);
            let role = role.clone();
            w.dispatch("GUILD_ROLE_UPDATE", json!({"guild_id": g, "role": role}));
        });
    }

    /// An admin deletes a role; members lose it (GUILD_ROLE_DELETE).
    pub fn delete_role(&self, name: &str) {
        self.change(|w, g| {
            let guild = w.guild_mut(g).unwrap();
            let id = guild
                .role_id(name)
                .unwrap_or_else(|| panic!("no role {name:?}"));
            rest::remove_role(guild, &id);
            w.dispatch("GUILD_ROLE_DELETE", json!({"guild_id": g, "role_id": id}));
        });
    }

    /// An admin creates a text channel (CHANNEL_CREATE); returns its id.
    pub fn create_channel(&self, name: &str) -> String {
        let mut id = String::new();
        self.change(|w, g| {
            id = w.snowflake();
            let guild = w.guild_mut(g).unwrap();
            let channel = text_channel(g, &id, name, guild.channels.len(), json!([]));
            guild.channels.push(channel.clone());
            w.dispatch("CHANNEL_CREATE", channel);
        });
        id
    }

    /// An admin creates a public thread under the text channel `parent`; the
    /// bot only sees it through the interactions run in it. Returns its id.
    pub fn create_thread(&self, parent: &str, name: &str) -> String {
        let parent_id = self
            .channel_id(parent)
            .unwrap_or_else(|| panic!("no #{parent}"));
        let mut id = String::new();
        self.change(|w, g| {
            id = w.snowflake();
            let guild = w.guild_mut(g).unwrap();
            let mut thread = text_channel(g, &id, name, guild.channels.len(), json!([]));
            thread["type"] = json!(11);
            thread["parent_id"] = json!(parent_id);
            guild.channels.push(thread);
        });
        id
    }

    /// An admin renames a channel (CHANNEL_UPDATE).
    pub fn rename_channel(&self, name: &str, new_name: &str) {
        self.change(|w, g| {
            let guild = w.guild_mut(g).unwrap();
            let channel = guild.channels.iter_mut().find(|c| c["name"] == name);
            let channel = channel.unwrap_or_else(|| panic!("no #{name}"));
            channel["name"] = json!(new_name);
            let channel = channel.clone();
            w.dispatch("CHANNEL_UPDATE", channel);
        });
    }

    /// An admin deletes a channel and its messages (CHANNEL_DELETE).
    pub fn delete_channel(&self, name: &str) {
        self.change(|w, g| {
            let guild = w.guild_mut(g).unwrap();
            let index = guild.channels.iter().position(|c| c["name"] == name);
            let channel = guild
                .channels
                .remove(index.unwrap_or_else(|| panic!("no #{name}")));
            w.messages.remove(channel["id"].as_str().unwrap());
            w.dispatch("CHANNEL_DELETE", channel);
        });
    }

    /// A member posts a message (MESSAGE_CREATE); returns its id.
    pub fn post_message(&self, user_id: &str, channel: &str, content: &str) -> String {
        let channel_id = self
            .channel_id(channel)
            .unwrap_or_else(|| panic!("no #{channel}"));
        let mut w = self.world.lock().unwrap();
        let m = rest::message(
            &mut w,
            &channel_id,
            user_id,
            &json!({"content": content}),
            &[],
        );
        w.messages.entry(channel_id).or_default().push(m.clone());
        w.dispatch("MESSAGE_CREATE", as_seen_by_bot(&m));
        m["id"].as_str().unwrap().to_owned()
    }

    /// The author edits a message's content (MESSAGE_UPDATE).
    pub fn edit_message(&self, channel: &str, message_id: &str, content: &str) {
        let channel_id = self
            .channel_id(channel)
            .unwrap_or_else(|| panic!("no #{channel}"));
        let mut w = self.world.lock().unwrap();
        let old = w
            .messages
            .get(&channel_id)
            .and_then(|l| l.iter().find(|m| m["id"] == message_id));
        let old = old
            .unwrap_or_else(|| panic!("no message {message_id} in #{channel}"))
            .clone();
        let m = rest::edit(&mut w, old, &json!({"content": content}), &[]);
        let list = w.messages.get_mut(&channel_id).unwrap();
        *list.iter_mut().find(|x| x["id"] == message_id).unwrap() = m.clone();
        w.dispatch("MESSAGE_UPDATE", as_seen_by_bot(&m));
    }

    /// A moderator deletes any message (MESSAGE_DELETE).
    pub fn delete_message(&self, channel: &str, message_id: &str) {
        let channel_id = self
            .channel_id(channel)
            .unwrap_or_else(|| panic!("no #{channel}"));
        let mut w = self.world.lock().unwrap();
        let list = w.messages.entry(channel_id.clone()).or_default();
        let before = list.len();
        list.retain(|m| m["id"] != message_id);
        assert!(list.len() < before, "no message {message_id} in #{channel}");
        let event = json!({"id": message_id, "channel_id": channel_id, "guild_id": self.guild});
        w.dispatch("MESSAGE_DELETE", event);
    }

    /// GUILD_DELETE for this guild. `unavailable`: an outage, REST still
    /// works. Otherwise the bot was removed and REST answers 403 Missing
    /// Access (Gateway Events, "Guild Delete": `unavailable` is unset when
    /// the user was removed).
    pub fn remove_guild(&self, unavailable: bool) {
        self.change(|w, g| {
            let event = if unavailable {
                json!({"id": g, "unavailable": true})
            } else {
                w.guild_mut(g).unwrap().joined = false;
                json!({"id": g})
            };
            w.dispatch("GUILD_DELETE", event);
        });
    }

    /// The guild is back (the outage ended or the bot was invited again):
    /// GUILD_CREATE with its current state.
    pub fn restore_guild(&self) {
        self.change(|w, g| {
            let guild = w.guild_mut(g).unwrap();
            guild.joined = true;
            let event = guild.to_json();
            w.dispatch("GUILD_CREATE", event);
        });
    }

    /// A member leaves the guild (GUILD_MEMBER_REMOVE).
    pub fn remove_member(&self, name: &str) {
        self.change(|w, g| {
            let guild = w.guild_mut(g).unwrap();
            let index = guild
                .members
                .iter()
                .position(|m| m["user"]["username"] == name);
            let left = guild
                .members
                .remove(index.unwrap_or_else(|| panic!("no member named {name:?}")));
            let event = json!({"guild_id": g, "user": left["user"]});
            w.dispatch("GUILD_MEMBER_REMOVE", event);
        });
    }

    /// GUILD_DELETE for a guild the bot never cached.
    pub fn remove_unknown_guild(&self) {
        let mut w = self.world.lock().unwrap();
        w.dispatch("GUILD_DELETE", json!({"id": "1100000000000000999"}));
    }

    /// A member sends the bot a direct message: MESSAGE_CREATE without a guild.
    pub fn post_direct_message(&self, user_id: &str, content: &str) {
        let mut w = self.world.lock().unwrap();
        let channel = w.snowflake();
        let m = rest::message(&mut w, &channel, user_id, &json!({"content": content}), &[]);
        w.dispatch("MESSAGE_CREATE", as_seen_by_bot(&m));
    }

    /// Drops the gateway session, so the bot resumes or identifies again.
    pub fn drop_gateway(&self) {
        self.world.lock().unwrap().sessions.clear();
    }
}
