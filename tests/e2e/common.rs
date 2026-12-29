//! Helpers shared by the scenario files: worlds whose config may not load,
//! paces built from the 1.7.10 fixtures, slash commands with their replies,
//! and reads of the mock Discord's state over its REST API.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, BOT_TOKEN, GUILD_ID, OWNER_ID, PACE_CHANNEL},
    eventually, fixture, Bot, MockDiscord, MockPaceman, World, CONFIG_LOADED,
};

pub const V2: u64 = 1 << 15;
pub const EPHEMERAL: u64 = 1 << 6;
pub const DEFERRED_CHANNEL_MESSAGE: u64 = 5;
/// What the bot prints when a guild's config cannot be loaded.
pub const CONFIG_FAILED: &str = "Failed to parse config for guild:";
/// The prefix of every failed command's visible reply.
pub const COMMAND_FAILED: &str =
    "Failed to handle application command interaction: failed to execute command: ";
pub const GUILD_NAME: &str = "PaceMan E2E";
pub const TOWER: &str = "rsg.tower_start";
pub const END: &str = "rsg.enter_end";
pub const CREDITS: &str = "rsg.credits";

/// Milliseconds for `m:ss`.
pub fn ms(minutes: u64, seconds: u64) -> u64 {
    (minutes * 60 + seconds) * 1000
}

/// A 1.7.10 feed payload: one event at `igt` by `nickname`, streaming on
/// Twitch as `live` when given.
pub fn pace(event: &str, igt: u64, nickname: &str, live: Option<&str>) -> Value {
    let mut p = fixture("1.7.10/01-tower_start.json");
    p["eventList"] = json!([{"eventId": event, "igt": igt, "rta": igt}]);
    p["nickname"] = json!(nickname);
    p["user"]["liveAccount"] = json!(live);
    p
}

/// A live pace streamed under the runner's own name.
pub fn live_pace(event: &str, igt: u64, nickname: &str) -> Value {
    pace(event, igt, nickname, Some(nickname))
}

pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

pub fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

pub fn role_id(world: &World, name: &str) -> String {
    world
        .discord
        .role_id(name)
        .unwrap_or_else(|| panic!("no role {name:?}"))
}

/// Ids of the named roles, sorted.
pub fn ids(world: &World, names: &[&str]) -> Vec<String> {
    sorted(names.iter().map(|n| role_id(world, n)).collect())
}

pub fn mention(world: &World, name: &str) -> String {
    format!("<@&{}>", role_id(world, name))
}

/// Sorted ids of the roles a message pings.
pub fn pinged(message: &Value) -> Vec<String> {
    sorted(strings(&message["mention_roles"]))
}

/// Role names starting with `*17`, sorted.
pub fn pace_roles(world: &World) -> Vec<String> {
    sorted(
        world
            .discord
            .role_names()
            .into_iter()
            .filter(|n| n.starts_with("*17"))
            .collect(),
    )
}

/// Every component in a Components V2 tree, depth first.
pub fn components(value: &Value) -> Vec<Value> {
    let mut out = vec![];
    for c in value.as_array().into_iter().flatten() {
        out.push(c.clone());
        out.extend(components(&c["components"]));
        if c.get("accessory").is_some() {
            out.extend(components(&Value::Array(vec![c["accessory"].clone()])));
        }
    }
    out
}

/// Text displays (type 10) of a V2 message.
pub fn text_displays(message: &Value) -> Vec<String> {
    components(&message["components"])
        .iter()
        .filter(|c| c["type"] == 10)
        .map(|c| c["content"].as_str().unwrap().to_owned())
        .collect()
}

/// Starts a world without requiring the guild's config to load; returns once
/// the bot has tried to load it (or crashed trying).
pub async fn start_any(spec: GuildSpec) -> World {
    let discord = MockDiscord::start(spec).await;
    let paceman = MockPaceman::start().await;
    let bot = Bot::spawn(&discord, &paceman);
    let world = World {
        discord,
        paceman,
        bot,
    };
    let log = || world.report();
    world.discord.wait_for_commands(&log).await;
    world.paceman.wait_for_client(&log).await;
    wait_for_any_log(&world, &[CONFIG_LOADED, CONFIG_FAILED, "panicked at"]).await;
    world
}

/// Waits until the bot log contains one of `needles`; returns the first seen.
pub async fn wait_for_any_log(world: &World, needles: &[&str]) -> String {
    let log = || world.report();
    eventually(
        &format!("one of {needles:?} in the bot log"),
        Duration::from_secs(30),
        &log,
        || {
            let text = world.bot.log();
            let hit = needles
                .iter()
                .find(|n| text.contains(**n))
                .map(|n| n.to_string());
            async move { hit }
        },
    )
    .await
}

/// Waits for `count` more occurrences of `needle` than `before`.
pub async fn wait_for_more_logs(world: &World, needle: &str, before: usize) {
    world.wait_for_log(needle, before + 1).await;
}

/// Runs a slash command as the owner and waits for its reply to settle on
/// content for which `done` holds. Also checks that the bot acknowledged the
/// interaction with an ephemeral deferral before any other request it caused.
pub async fn command_until(
    world: &World,
    name: &str,
    options: Value,
    what: &str,
    done: impl Fn(&str) -> bool,
) -> String {
    let before = world.discord.requests().len();
    let token = world.discord.run_command(name, options);
    let log = || world.report();
    let content = eventually(
        &format!("the reply to /{name} to be {what}"),
        Duration::from_secs(20),
        &log,
        || {
            let reply = world.discord.reply(&token, &log);
            let done = &done;
            async move {
                let reply = reply.await;
                let content = reply["content"].as_str().unwrap_or_default().to_owned();
                done(&content).then_some(content)
            }
        },
    )
    .await;
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(
        callback["type"], DEFERRED_CHANNEL_MESSAGE,
        "/{name} defers first"
    );
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap_or(0) & EPHEMERAL,
        EPHEMERAL,
        "/{name} defers ephemerally"
    );
    // Config reloads read the runner-names channel and pace cleanups edit
    // #other-versions in the background; any other request after the
    // interaction must follow the deferral.
    let paces: Vec<String> = world
        .discord
        .messages(PACE_CHANNEL)
        .iter()
        .map(|m| format!("/messages/{}", m["id"].as_str().unwrap()))
        .collect();
    let first = world.discord.requests()[before..]
        .iter()
        .find(|r| {
            let reload = r.method == "GET" && r.path.ends_with("/messages");
            let cleanup = r.method == "PATCH" && paces.iter().any(|p| r.path.ends_with(p));
            !(reload || cleanup)
        })
        .cloned()
        .expect("a request");
    assert!(
        first.path.ends_with(&format!("/{token}/callback")),
        "/{name}: the first request was {} {}, not the deferral",
        first.method,
        first.path
    );
    content
}

/// Runs a slash command and waits until its reply is exactly `expected`.
pub async fn command_expect(world: &World, name: &str, options: Value, expected: &str) {
    command_until(world, name, options, &format!("{expected:?}"), |c| {
        c == expected
    })
    .await;
}

/// Runs a slash command and returns its first visible reply.
pub async fn command(world: &World, name: &str, options: Value) -> String {
    command_until(world, name, options, "visible", |c| !c.is_empty()).await
}

pub fn opt(name: &str, value: impl Into<Value>) -> Value {
    let value = value.into();
    let kind = if value.is_string() { 3 } else { 4 };
    json!({"name": name, "type": kind, "value": value})
}

/// GETs a mock Discord REST path (after `/api/v10`) as the bot would.
pub async fn rest_get(world: &World, path: &str) -> Value {
    reqwest::Client::new()
        .get(format!("{}/api/v10{path}", world.discord.url()))
        .header("Authorization", format!("Bot {BOT_TOKEN}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

/// The guild's roles as Discord stores them.
pub async fn guild_roles(world: &World) -> Vec<Value> {
    rest_get(world, &format!("/guilds/{GUILD_ID}/roles"))
        .await
        .as_array()
        .unwrap()
        .clone()
}

/// Names of the roles the server owner (who runs every command) has, sorted.
pub async fn owner_roles(world: &World) -> Vec<String> {
    let member = rest_get(world, &format!("/guilds/{GUILD_ID}/members/{OWNER_ID}")).await;
    let roles = guild_roles(world).await;
    sorted(
        strings(&member["roles"])
            .iter()
            .map(|id| {
                roles.iter().find(|r| r["id"] == id.as_str()).unwrap()["name"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect(),
    )
}

/// Requests with this method whose path contains `part`.
pub fn count_requests(world: &World, method: &str, part: &str) -> usize {
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == method && r.path.contains(part))
        .count()
}

/// Waits until message `n` in #other-versions has been edited.
pub async fn edited(world: &World, n: usize) -> Value {
    let log = || world.report();
    eventually(
        &format!("the cleanup edit of pace message #{n}"),
        Duration::from_secs(15),
        &log,
        || {
            let m = world.discord.messages(PACE_CHANNEL).get(n - 1).cloned();
            async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
        },
    )
    .await
}

/// Message `n` in #other-versions once the cleanup edit made it a V2 card.
pub async fn final_card(world: &World, n: usize) -> Value {
    let log = || world.report();
    eventually(
        &format!("pace message #{n} to become its final card"),
        Duration::from_secs(15),
        &log,
        || {
            let m = world.discord.messages(PACE_CHANNEL).get(n - 1).cloned();
            async move { m.filter(|m| m["flags"].as_u64().unwrap() & V2 != 0) }
        },
    )
    .await
}

/// Proves the feed listener has handled everything sent before: sends a
/// payload with no events, which the bot rejects with a log line.
pub async fn flush_feed(world: &World) {
    let needle = "failed to get last event from events list of size: 0";
    let before = world.log_count(needle);
    let mut p = pace(TOWER, 0, "flush", None);
    p["eventList"] = json!([]);
    world.paceman.send(&p);
    wait_for_more_logs(world, needle, before).await;
}

/// Asserts #other-versions holds exactly `n` messages.
pub fn assert_posts(world: &World, n: usize, why: &str) {
    let messages = world.discord.messages(PACE_CHANNEL);
    assert_eq!(
        messages.len(),
        n,
        "{why}: messages in #other-versions: {messages:#?}\n\n{}",
        world.report()
    );
}
