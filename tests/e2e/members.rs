//! /setup_pings as seen in members' roles: who holds which runner role.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, OWNER_ID, PACE_CHANNEL},
    World,
};

fn setup_pings(action: &str, split: &str, time: Option<u64>) -> Value {
    let mut options = vec![
        json!({"name": "action", "type": 3, "value": action}),
        json!({"name": "ign", "type": 3, "value": "e2e_runner"}),
        json!({"name": "split", "type": 3, "value": split}),
    ];
    if let Some(time) = time {
        options.push(json!({"name": "time", "type": 4, "value": time}));
    }
    Value::Array(options)
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_pings_update_replaces_the_callers_role_for_that_runner() {
    // G02: the owner follows e2e_runner's fortress under 5:00 and
    // changes it to 4:00.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F5:0+e2e_runner"])
            .owner_roles(&["*115F5:0+e2e_runner"]),
    )
    .await;
    let token = world.discord.run_command(
        "setup_pings_115",
        setup_pings("add_or_update", "F", Some(4)),
    );
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        "Added/Updated pings for runner with ign: 'e2e_runner' for split: 'Enter Fortress' with time: '4m'"
    );
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*115F4:0+e2e_runner", "Admin"]
    );
    // Other members may still follow the old role, so it stays.
    assert!(world
        .discord
        .role_names()
        .contains(&"*115F5:0+e2e_runner".to_owned()));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_pings_remove_deletes_the_role_for_every_follower() {
    // G09, confirmed as intended: removing a runner ping deletes the shared
    // role, so every member who followed it stops following.
    let role = "*115F5:0+e2e_runner";
    let world = World::start(
        GuildSpec::public()
            .roles(&[role])
            .owner_roles(&[role])
            .member("fan", &[role]),
    )
    .await;
    let fan = world.discord.user_id("fan");
    assert_eq!(world.discord.member_roles(&fan), [role]);

    let token = world.discord.run_command_as(
        &fan,
        PACE_CHANNEL,
        "setup_pings_115",
        setup_pings("remove", "F", None),
    );
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        "Removed pings for runner with ign: 'e2e_runner' for split: 'Enter Fortress'"
    );
    assert!(world.discord.member_roles(&fan).is_empty());
    assert_eq!(world.discord.member_roles(OWNER_ID), ["Admin"]);
    assert!(world.discord.role_id(role).is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_the_bot_never_registered_is_refused() {
    // C03: a stale client sends a command name the bot does not know.
    let world = World::start(
        GuildSpec::public()
            .channel("general")
            .member("runner_fan", &[]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let token = world.discord.raw_interaction(
        &fan,
        "general",
        json!({"type": 2, "data": {"id": "1100000000000000999", "name": "setup_everything", "type": 1}}),
    );
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Failed to handle application command interaction: failed to handle command: setup_everything"
    );
    world.assert_discord_contract();
}
