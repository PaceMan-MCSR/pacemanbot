//! Slash commands, from INTERACTION_CREATE to the reply the user sees.

use std::time::Duration;

use serde_json::json;

use crate::harness::{discord::GuildSpec, eventually, fixture, live, World, CONFIG_LOADED};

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
            "lb_channel",
            "migrate",
            "pace_channel",
            "remove_pb_roles",
            "remove_roles",
            "send_message",
            "setup_default_roles",
            "setup_pb_roles",
            "setup_pings",
            "setup_roles",
            "validate_config",
            "whitelist",
            "whitelist_uuid",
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
    // Start-up warms player heads from the live runs and UserService.
    eventually("a head download", Duration::from_secs(10), &log, || {
        let fetched = world.paceman.head_requests() > 0;
        async move { fetched.then_some(()) }
    })
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_default_roles_creates_roles_the_next_pace_pings() {
    let world = World::start(GuildSpec::public()).await;
    let loads = world.log_count(CONFIG_LOADED);

    let token = world.discord.run_command("setup_default_roles", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(reply["content"], "Default pace-roles have been setup!");
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(callback["type"], DEFERRED_CHANNEL_MESSAGE);
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap() & EPHEMERAL,
        EPHEMERAL
    );

    let pace_roles: Vec<String> = world
        .discord
        .role_names()
        .into_iter()
        .filter(|n| n.starts_with('*'))
        .collect();
    assert_eq!(pace_roles.len(), 21, "{pace_roles:?}");
    assert!(pace_roles.contains(&"*FS2:0".to_owned()));

    // Each GUILD_ROLE_CREATE reloads the config; the last one sees every role.
    world.wait_for_log("with 21 pace roles", 1).await;
    assert!(world.log_count(CONFIG_LOADED) > loads);
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    let ping = world.wait_for_message("pacemanbot", 1).await;
    let pinged: Vec<&str> = ping["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    // A 0:20 second structure beats every default SS role.
    let mut expected: Vec<String> = ["*SS6:0", "*SS5:3", "*SS5:0", "*SS4:3"]
        .iter()
        .map(|n| world.discord.role_id(n).unwrap())
        .collect();
    expected.sort();
    let mut pinged: Vec<String> = pinged.into_iter().map(str::to_owned).collect();
    pinged.sort();
    assert_eq!(pinged, expected);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn validate_config_answers_privately() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    let token = world.discord.run_command("validate_config", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        format!(
            "Config validation successful! Bot will send paces in <#{}>.",
            world.discord.channel_id("pacemanbot").unwrap()
        )
    );
    assert_eq!(reply["flags"].as_u64().unwrap() & EPHEMERAL, EPHEMERAL);
    world.assert_discord_contract();
}
