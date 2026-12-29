//! An in-process Discord: the REST API under `/api/v10` and a gateway at
//! `/gateway`, sharing one world of guild, channels, roles and messages.
//!
//! The bot reaches it through `DISCORD_API_URL`, which serenity uses as an HTTP
//! proxy base; `GET /gateway/bot` then points the shard here. Every request is
//! checked by [`validate::check`] against Discord's OpenAPI spec and the
//! documented rendering rules, and every gateway payload the mock sends is
//! parsed with serenity's own models first, so the mock cannot drift into
//! shapes real Discord never sends.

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
pub const GUILD_ID: &str = "1100000000000000100";
/// The server owner, who runs the slash commands in tests.
pub const OWNER_ID: &str = "1100000000000000200";
/// Where the 1.7 bot posts paces (its `PACEMANBOT_CHANNEL`).
pub const PACE_CHANNEL: &str = "other-versions";
/// The channel that makes a guild private for the 1.7 bot.
pub const RUNNER_NAMES_CHANNEL: &str = "pacemanbot-runner-names-17";

const ATTACH_FILES: u64 = 1 << 15;
/// VIEW_CHANNEL, SEND_MESSAGES, EMBED_LINKS, ATTACH_FILES, READ_MESSAGE_HISTORY,
/// MENTION_EVERYONE, USE_EXTERNAL_EMOJIS and MANAGE_ROLES: what the bot's
/// invite link asks for.
const BOT_PERMISSIONS: u64 = (1 << 10)
    | (1 << 11)
    | (1 << 14)
    | ATTACH_FILES
    | (1 << 16)
    | (1 << 17)
    | (1 << 18)
    | (1 << 28);
const EVERYONE_PERMISSIONS: u64 = (1 << 10) | (1 << 11) | (1 << 16);
const ADMINISTRATOR: u64 = 1 << 3;

/// Intents a gateway event needs, per Discord's gateway docs.
fn intent_for(event: &str) -> Option<u64> {
    match event {
        "GUILD_CREATE" | "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_DELETE"
        | "CHANNEL_CREATE" | "CHANNEL_DELETE" => Some(1 << 0),
        "GUILD_MEMBER_UPDATE" => Some(1 << 1),
        "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE" => Some(1 << 9),
        _ => None,
    }
}

/// The guild a test starts with.
pub struct GuildSpec {
    roles: Vec<String>,
    attach_files: bool,
    runner_names: Option<String>,
}

impl GuildSpec {
    /// A public guild: only #other-versions, where the bot may upload files.
    pub fn public() -> Self {
        Self {
            roles: vec![],
            attach_files: true,
            runner_names: None,
        }
    }

    pub fn roles(mut self, names: &[&str]) -> Self {
        self.roles.extend(names.iter().map(|n| n.to_string()));
        self
    }

    /// Denies ATTACH_FILES to the bot in #other-versions.
    pub fn without_attach_files(mut self) -> Self {
        self.attach_files = false;
        self
    }

    /// A private guild: #pacemanbot-runner-names-17 holds a config message with
    /// this content, posted by the bot.
    pub fn runner_names(mut self, content: &str) -> Self {
        self.runner_names = Some(content.into());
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

pub(crate) struct Interaction {
    pub(crate) callbacks: Vec<Value>,
    pub(crate) original: Option<Value>,
}

pub(crate) struct World {
    pub(crate) addr: SocketAddr,
    next_id: u64,
    pub(crate) roles: Vec<Value>,
    pub(crate) channels: Vec<Value>,
    pub(crate) members: Vec<Value>,
    pub(crate) messages: HashMap<String, Vec<Value>>,
    pub(crate) uploads: HashMap<String, Vec<validate::Upload>>,
    pub(crate) commands: Vec<Value>,
    pub(crate) interactions: HashMap<String, Interaction>,
    pub(crate) requests: Vec<Request>,
    pub(crate) violations: Vec<String>,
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

    pub(crate) fn channel_id(&self, name: &str) -> Option<String> {
        self.channels
            .iter()
            .find(|c| c["name"] == name)
            .map(|c| c["id"].as_str().unwrap().to_owned())
    }

    pub(crate) fn role_ids(&self) -> Vec<String> {
        self.roles
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect()
    }

    pub(crate) fn member(&self, user_id: &str) -> Option<&Value> {
        self.members.iter().find(|m| m["user"]["id"] == user_id)
    }

    pub(crate) fn member_mut(&mut self, user_id: &str) -> Option<&mut Value> {
        self.members.iter_mut().find(|m| m["user"]["id"] == user_id)
    }

    pub(crate) fn new_role(&mut self, name: &str, permissions: u64) -> Value {
        let id = self.snowflake();
        role(&id, name, self.roles.len(), permissions)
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

    pub(crate) fn guild(&self) -> Value {
        json!({
            "id": GUILD_ID,
            "name": "PaceMan E2E",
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

pub(crate) fn user(id: &str, name: &str, bot: bool) -> Value {
    json!({
        "id": id, "username": name, "global_name": null, "discriminator": "0",
        "avatar": null, "bot": bot, "public_flags": 0
    })
}

/// The bot as READY and `GET /users/@me` describe it.
pub(crate) fn current_user() -> Value {
    let mut u = user(BOT_ID, "PaceManBot", true);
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

pub(crate) fn member(user: Value, roles: &[&str]) -> Value {
    json!({
        "user": user, "nick": null, "avatar": null, "banner": null, "roles": roles,
        "joined_at": "2024-01-01T00:00:00.000000+00:00", "premium_since": null,
        "deaf": false, "mute": false, "flags": 0, "pending": false,
        "communication_disabled_until": null
    })
}

fn text_channel(id: &str, name: &str, position: usize, overwrites: Value) -> Value {
    json!({
        "id": id, "type": 0, "guild_id": GUILD_ID, "name": name, "position": position,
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

pub struct MockDiscord {
    world: Shared,
}

impl MockDiscord {
    pub async fn start(spec: GuildSpec) -> Self {
        let world = Arc::new(Mutex::new(World {
            addr: "127.0.0.1:0".parse().unwrap(),
            next_id: 1000,
            roles: vec![],
            channels: vec![],
            members: vec![],
            messages: HashMap::new(),
            uploads: HashMap::new(),
            commands: vec![],
            interactions: HashMap::new(),
            requests: vec![],
            violations: vec![],
            sessions: vec![],
            intents: 0,
            presences: vec![],
            gateway_log: vec![],
        }));
        {
            let mut w = world.lock().unwrap();
            w.roles
                .push(role(GUILD_ID, "@everyone", 0, EVERYONE_PERMISSIONS));
            let bot_role = w.new_role("PaceManBot", BOT_PERMISSIONS);
            let bot_role_id = bot_role["id"].as_str().unwrap().to_owned();
            w.roles.push(bot_role);
            let admin_role = w.new_role("Admin", ADMINISTRATOR);
            let admin_role_id = admin_role["id"].as_str().unwrap().to_owned();
            w.roles.push(admin_role);
            for name in &spec.roles {
                let r = w.new_role(name, 0);
                w.roles.push(r);
            }
            w.members
                .push(member(user(BOT_ID, "PaceManBot", true), &[&bot_role_id]));
            w.members
                .push(member(user(OWNER_ID, "owner", false), &[&admin_role_id]));

            let overwrites = if spec.attach_files {
                json!([])
            } else {
                json!([{"id": BOT_ID, "type": 1, "allow": "0", "deny": ATTACH_FILES.to_string()}])
            };
            let id = w.snowflake();
            w.channels
                .push(text_channel(&id, PACE_CHANNEL, 0, overwrites));
            if let Some(content) = &spec.runner_names {
                let id = w.snowflake();
                w.channels
                    .push(text_channel(&id, RUNNER_NAMES_CHANNEL, 2, json!([])));
                let message = rest::message(&mut w, &id, BOT_ID, &json!({"content": content}), &[]);
                w.messages.insert(id, vec![message]);
            }
            check_gateway_event("GUILD_CREATE", &w.guild());
        }
        let addr = rest::serve(world.clone()).await;
        world.lock().unwrap().addr = addr;
        Self { world }
    }

    /// The base URL for `DISCORD_API_URL`.
    pub fn url(&self) -> String {
        format!("http://{}", self.world.lock().unwrap().addr)
    }

    pub fn port(&self) -> u16 {
        self.world.lock().unwrap().addr.port()
    }

    pub fn role_id(&self, name: &str) -> Option<String> {
        let w = self.world.lock().unwrap();
        w.roles
            .iter()
            .find(|r| r["name"] == name)
            .map(|r| r["id"].as_str().unwrap().to_owned())
    }

    pub fn role_names(&self) -> Vec<String> {
        let w = self.world.lock().unwrap();
        w.roles
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Messages in a channel, oldest first, as Discord stores them.
    pub fn messages(&self, channel: &str) -> Vec<Value> {
        let w = self.world.lock().unwrap();
        let id = w
            .channel_id(channel)
            .unwrap_or_else(|| panic!("no #{channel}"));
        w.messages.get(&id).cloned().unwrap_or_default()
    }

    /// The files uploaded with a message.
    pub fn uploads(&self, message_id: &str) -> Vec<validate::Upload> {
        let w = self.world.lock().unwrap();
        w.uploads.get(message_id).cloned().unwrap_or_default()
    }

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

    pub fn commands(&self) -> Vec<Value> {
        self.world.lock().unwrap().commands.clone()
    }

    pub async fn wait_for_commands(&self, bot_log: &dyn Fn() -> String) {
        let world = self.world.clone();
        super::eventually(
            "the bot to register its slash commands",
            Duration::from_secs(30),
            bot_log,
            || {
                let done = !world.lock().unwrap().commands.is_empty();
                async move { done.then_some(()) }
            },
        )
        .await
    }

    /// The owner runs a slash command; returns the interaction token.
    pub fn run_command(&self, name: &str, options: Value) -> String {
        self.interact(
            OWNER_ID,
            json!({"type": 2, "data": {"name": name, "type": 1, "options": options}}),
            PACE_CHANNEL,
        )
    }

    fn interact(&self, user_id: &str, mut interaction: Value, channel: &str) -> String {
        let mut w = self.world.lock().unwrap();
        let id = w.snowflake();
        let token = format!("interaction-token-{id}");
        if interaction["type"] == 2 {
            let name = interaction["data"]["name"].clone();
            let command = w
                .commands
                .iter()
                .find(|c| c["name"] == name)
                .unwrap_or_else(|| panic!("the bot did not register /{name}"));
            interaction["data"]["id"] = command["id"].clone();
            interaction["data"]["guild_id"] = json!(GUILD_ID);
        }
        let channel_id = w.channel_id(channel).unwrap();
        let channel_value = w.channels.iter().find(|c| c["id"] == channel_id).cloned();
        let mut member = w.member(user_id).cloned().expect("member");
        let permissions = if user_id == OWNER_ID {
            ADMINISTRATOR
        } else {
            EVERYONE_PERMISSIONS
        };
        member["permissions"] = json!(permissions.to_string());
        let extra = json!({
            "id": id, "application_id": APP_ID, "token": token, "version": 1,
            "guild_id": GUILD_ID, "channel_id": channel_id, "channel": channel_value,
            "member": member, "app_permissions": BOT_PERMISSIONS.to_string(),
            "locale": "en-US", "guild_locale": "en-US", "entitlements": [],
            "authorizing_integration_owners": {"0": GUILD_ID}, "context": 0
        });
        for (k, v) in extra.as_object().unwrap() {
            interaction[k] = v.clone();
        }
        w.interactions.insert(
            token.clone(),
            Interaction {
                callbacks: vec![],
                original: None,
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

    pub fn interaction_callbacks(&self, token: &str) -> Vec<Value> {
        let w = self.world.lock().unwrap();
        w.interactions
            .get(token)
            .map(|i| i.callbacks.clone())
            .unwrap_or_default()
    }

    /// Drops the gateway session, so the bot resumes or identifies again.
    pub fn drop_gateway(&self) {
        self.world.lock().unwrap().sessions.clear();
    }
}
