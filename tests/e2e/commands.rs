//! Slash commands, from INTERACTION_CREATE to the reply the user sees.

use std::time::Duration;

use serde_json::json;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, from_tracker, live, World, CONFIG_LOADED,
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
            "lb_channel_115",
            "migrate_115",
            "pace_channel_115",
            "remove_pb_roles_115",
            "remove_roles_115",
            "send_message_115",
            "setup_pb_roles_115",
            "setup_pings_115",
            "setup_roles_115",
            "validate_config_115",
            "whitelist_115",
            "whitelist_uuid_115",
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
    // Start-up warms player heads from the 1.15.2 live runs and UserService.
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
        "setup_roles_115",
        json!([
            {"name": "split_name", "type": 3, "value": "enter_fortress"},
            {"name": "split_start", "type": 4, "value": 0},
            {"name": "split_end", "type": 4, "value": 2},
        ]),
    );
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        "Pace-roles for split name: enter_fortress with lower bound: 0 minutes and upper bound: 2 minutes have been setup!"
    );
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(callback["type"], DEFERRED_CHANNEL_MESSAGE);
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap() & EPHEMERAL,
        EPHEMERAL
    );

    // Every 30 seconds from 0:00 up to 2:00.
    let mut pace_roles: Vec<String> = world
        .discord
        .role_names()
        .into_iter()
        .filter(|n| n.starts_with("*115"))
        .collect();
    pace_roles.sort();
    assert_eq!(
        pace_roles,
        ["*115F0:0", "*115F0:3", "*115F1:0", "*115F1:3", "*115F2:0"]
    );

    // Each GUILD_ROLE_CREATE reloads the config; the last one sees every role.
    world.wait_for_log("with 5 pace roles", 1).await;
    assert!(world.log_count(CONFIG_LOADED) > loads);
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "e2e_runner",
    ));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    let mut pinged: Vec<String> = ping["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    pinged.sort();
    // Enter Fortress at 0:20 beats every role but *115F0:0.
    let mut expected: Vec<String> = ["*115F0:3", "*115F1:0", "*115F1:3", "*115F2:0"]
        .iter()
        .map(|n| world.discord.role_id(n).unwrap())
        .collect();
    expected.sort();
    assert_eq!(pinged, expected);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn validate_config_answers_privately() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    let token = world.discord.run_command("validate_config_115", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        format!(
            "Config validation successful! Bot will send paces in <#{}>.",
            world.discord.channel_id(PACE_CHANNEL).unwrap()
        )
    );
    assert_eq!(reply["flags"].as_u64().unwrap() & EPHEMERAL, EPHEMERAL);
    world.assert_discord_contract();
}
