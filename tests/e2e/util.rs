//! Helpers shared by the scenario files: pace builders, readers for what the
//! mock Discord stored, and slash commands that wait for their reply.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{BOT_TOKEN, GUILD_ID, OWNER_ID, PACE_CHANNEL},
    eventually, fixture, from_tracker, live, World,
};

pub const V2: u64 = 1 << 15;
/// The runner in every fixture; the bot shows `_` as `ˍ`.
pub const SHOWN_NAME: &str = "e2eˍrunner";
/// The fixture runner's uuid, as the feed sends it.
pub const UUID: &str = "e2e00000000000000000000000000001";
/// The texture in every 1.15.2 fixture.
pub const FIXTURE_TEXTURE: &str =
    "7cf305244e5b3eaba970958b813c64464076b576edc3eb8287cb91a79c25d110";
/// What the bot logs when no role qualifies for a split.
pub const NO_ROLES: &str = "because there are no roles to ping in guild name: PaceMan E2E.";

/// A 1.15.2 fixture as the tracker sends it, with the runner offline.
pub fn pace(file: &str) -> Value {
    from_tracker(fixture(&format!("1.15.2/{file}")))
}

/// The same pace while e2e_runner streams as `e2e_runner`.
pub fn streamed(pace: Value) -> Value {
    live(pace, "e2e_runner")
}

/// Moves the last event of a pace to `igt` milliseconds.
pub fn at(mut pace: Value, igt: u64) -> Value {
    let last = pace["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    last["igt"] = igt.into();
    last["rta"] = igt.into();
    pace
}

/// The same pace sent under another nickname.
pub fn by(mut pace: Value, nickname: &str) -> Value {
    pace["nickname"] = nickname.into();
    pace
}

pub fn strings(value: &Value) -> Vec<String> {
    let mut out: Vec<String> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

/// The ids of these roles, sorted.
pub fn role_ids(world: &World, names: &[&str]) -> Vec<String> {
    let mut ids: Vec<String> = names
        .iter()
        .map(|n| {
            world
                .discord
                .role_id(n)
                .unwrap_or_else(|| panic!("no role {n}"))
        })
        .collect();
    ids.sort();
    ids
}

/// The roles a message pinged, sorted.
pub fn pinged(message: &Value) -> Vec<String> {
    strings(&message["mention_roles"])
}

/// Every component in a component tree, depth first.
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

/// Waits for the `n`th message in #other-versions and checks that it is the
/// newest, so that nothing the feed sent before it was posted.
pub async fn next_pace(world: &World, n: usize, case: &str) -> Value {
    let message = world.wait_for_message(PACE_CHANNEL, n).await;
    let all = world.discord.messages(PACE_CHANNEL);
    assert_eq!(
        all.len(),
        n,
        "{case}: expected {n} messages in #{PACE_CHANNEL}, got {:#?}",
        all.iter().map(|m| &m["content"]).collect::<Vec<_>>()
    );
    message
}

/// Waits until the `n`th message in a channel has been edited.
pub async fn edited(world: &World, channel: &str, n: usize) -> Value {
    let log = || world.report();
    eventually(
        &format!("an edit of message #{n} in #{channel}"),
        Duration::from_secs(15),
        &log,
        || {
            let m = world.discord.messages(channel).get(n - 1).cloned();
            async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
        },
    )
    .await
}

/// The card once the bot's cleanup edit has turned it into Components V2.
pub async fn final_card(world: &World, n: usize) -> Value {
    let log = || world.report();
    eventually(
        "the bot to edit the pace message into its final card",
        Duration::from_secs(15),
        &log,
        || {
            let m = world.discord.messages(PACE_CHANNEL).get(n - 1).cloned();
            async move { m.filter(|m| m["flags"].as_u64().unwrap() & V2 != 0) }
        },
    )
    .await
}

/// The owner runs a slash command; returns the content of the final reply.
pub async fn command(world: &World, name: &str, options: Value) -> String {
    let token = world.discord.run_command(name, options);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    reply["content"].as_str().unwrap().to_owned()
}

/// The text the bot replies with when a command fails with `err`.
pub fn command_error(err: &str) -> String {
    format!("Failed to handle application command interaction: failed to execute command: {err}")
}

/// Options as Discord sends them: strings are type 3, integers type 4.
pub fn options(pairs: &[(&str, Value)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(name, value)| {
                let kind = if value.is_string() { 3 } else { 4 };
                json!({"name": name, "type": kind, "value": value})
            })
            .collect(),
    )
}

/// How many requests the bot made with this method to this path.
pub fn request_count(world: &World, method: &str, path: &str) -> usize {
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == method && r.path == path)
        .count()
}

/// Reads the mock Discord's state the way the bot would, through REST.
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

/// Every role in the guild, as Discord returns them.
pub async fn guild_roles(world: &World) -> Vec<Value> {
    rest_get(world, &format!("/guilds/{GUILD_ID}/roles"))
        .await
        .as_array()
        .unwrap()
        .clone()
}

/// Names of the `*115` roles the server owner holds, sorted.
pub async fn owner_pace_roles(world: &World) -> Vec<String> {
    let member = rest_get(world, &format!("/guilds/{GUILD_ID}/members/{OWNER_ID}")).await;
    let roles = guild_roles(world).await;
    let mut names: Vec<String> = strings(&member["roles"])
        .iter()
        .filter_map(|id| roles.iter().find(|r| r["id"] == id.as_str()))
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .filter(|n| n.starts_with("*115"))
        .collect();
    names.sort();
    names
}

/// Names of the guild's `*115` roles, sorted.
pub fn pace_roles(world: &World) -> Vec<String> {
    let mut names: Vec<String> = world
        .discord
        .role_names()
        .into_iter()
        .filter(|n| n.starts_with("*115"))
        .collect();
    names.sort();
    names
}
