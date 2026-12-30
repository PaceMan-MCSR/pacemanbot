//! Slash commands, from INTERACTION_CREATE to the reply the user sees.

use std::time::Duration;

use serde_json::json;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, live, World, CONFIG_LOADED,
};

const EPHEMERAL: u64 = 1 << 6;
const DEFERRED_CHANNEL_MESSAGE: u64 = 5;

#[tokio::test(flavor = "multi_thread")]
async fn registers_every_slash_command_in_the_guild() {
    let world = World::start(GuildSpec::public()).await;
    let mut names: Vec<String> = world
        .discord
        .commands()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "lb_channel_17",
            "migrate_17",
            "pace_channel_17",
            "remove_pb_roles_17",
            "remove_roles_17",
            "send_message_17",
            "setup_pb_roles_17",
            "setup_pings_17",
            "setup_roles_17",
            "validate_config_17",
            "whitelist_17",
            "whitelist_uuid_17",
        ]
    );
    // The bot shows what it watches.
    let log = || world.report();
    let presence = eventually("a presence update", Duration::from_secs(10), &log, || {
        let p = world.discord.presences().pop();
        async move { p }
    })
    .await;
    assert_eq!(presence["status"], "online");
    // Serenity 0.11 still sends the pre-v10 `game` field, not `activities`.
    assert_eq!(presence["game"]["name"], "paceman.gg");
    assert_eq!(presence["game"]["type"], 3, "watching");
    assert_eq!(world.paceman.client_count(), 1, "one feed connection");
    // Start-up warms player heads from the live runs and UserService.
    eventually("a head download", Duration::from_secs(10), &log, || {
        let fetched = world.paceman.head_requests() > 0;
        async move { fetched.then_some(()) }
    })
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_roles_creates_roles_the_next_pace_pings() {
    let world = World::start(GuildSpec::public()).await;
    let loads = world.log_count(CONFIG_LOADED);

    let token = world.discord.run_command(
        "setup_roles_17",
        json!([
            {"name": "split_name", "type": 3, "value": "tower_start"},
            {"name": "split_start", "type": 4, "value": 0},
            {"name": "split_end", "type": 4, "value": 1},
        ]),
    );
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        "Pace-roles for split name: tower_start with lower bound: 0 minutes and upper bound: 1 minutes have been setup!"
    );
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(callback["type"], DEFERRED_CHANNEL_MESSAGE);
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap() & EPHEMERAL,
        EPHEMERAL
    );

    let mut pace_roles: Vec<String> = world
        .discord
        .role_names()
        .into_iter()
        .filter(|n| n.starts_with("*17"))
        .collect();
    pace_roles.sort();
    // A role every 30 seconds from split_start to split_end.
    assert_eq!(pace_roles, ["*17T0:0", "*17T0:3", "*17T1:0"]);

    // Each GUILD_ROLE_CREATE reloads the config; the last one sees every role.
    world.wait_for_log("with 3 pace roles", 1).await;
    assert!(world.log_count(CONFIG_LOADED) > loads);
    // A 0:10 tower start beats 0:30 and 1:00, not 0:00.
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    let mut pinged: Vec<String> = ping["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    pinged.sort();
    let mut expected: Vec<String> = ["*17T0:3", "*17T1:0"]
        .iter()
        .map(|n| world.discord.role_id(n).unwrap())
        .collect();
    expected.sort();
    assert_eq!(pinged, expected);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn validate_config_answers_privately() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    let token = world.discord.run_command("validate_config_17", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        format!(
            "Config validation successful! Bot will send paces in <#{}>.",
            world.discord.channel_id("other-versions").unwrap()
        )
    );
    assert_eq!(reply["flags"].as_u64().unwrap() & EPHEMERAL, EPHEMERAL);
    world.assert_discord_contract();
}
