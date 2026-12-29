//! Changes admins and users make in Discord, and the gateway events that
//! reload (or should reload) the bot's guild config.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, OWNER_ID, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    eventually, fixture, live, Ready, World, CONFIG_LOADED,
};

const CONFIG_FAILED: &str = "Failed to parse config for guild";

fn live_bastion() -> Value {
    // A second structure at 0:20.
    live(fixture("1.16.1/02-bastion.json"), "e2e_runner")
}

fn pinged(message: &Value) -> Vec<String> {
    let mut ids: Vec<String> = message["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn ids(world: &World, names: &[&str]) -> Vec<String> {
    let mut ids: Vec<String> = names
        .iter()
        .map(|n| world.discord.role_id(n).unwrap())
        .collect();
    ids.sort();
    ids
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pace_role_an_admin_creates_pings_on_the_next_pace() {
    // EV-03.
    let world = World::start(GuildSpec::public()).await;
    world.discord.create_role("*SS3:0");
    world.wait_for_log("with 1 pace roles", 1).await;
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS3:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG EV-04: there is no GUILD_ROLE_UPDATE handler, so a role renamed to *SS3:0 is not loaded"]
async fn a_role_renamed_into_a_pace_role_pings() {
    // Discord's UI creates "new role" first, then the admin renames it.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.discord.create_role("new role");
    world.wait_for_log("Skipping role create event", 1).await;
    world.discord.rename_role("new role", "*SS3:0");
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0", "*SS3:0"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pace_role_an_admin_deletes_no_longer_pings() {
    // EV-07.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0", "*SS3:0"])).await;
    world.discord.delete_role("*SS3:0");
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_later_starts_paces() {
    // EV-09.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_pace_channel(),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;
    world.discord.create_channel(PACE_CHANNEL);
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_channel_to_the_pace_channel_waits_for_another_reload() {
    // EV-16: no CHANNEL_UPDATE handler, so the rename alone loads nothing;
    // the next reload (a role created) finds the channel.
    let world = World::build(
        GuildSpec::public()
            .without_pace_channel()
            .channel("general"),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;
    world.discord.rename_channel("general", PACE_CHANNEL);
    // Serenity handles each event in its own task, so wait until its cache
    // has the rename: /validate_config reads the cache, not the bot's config.
    let log = || world.report();
    eventually(
        "/validate_config to see the renamed channel",
        Duration::from_secs(10),
        &log,
        || async {
            let token = world.discord.run_command("validate_config", json!([]));
            let reply = world.discord.reply(&token, &log).await;
            reply["content"]
                .as_str()
                .unwrap()
                .starts_with("Config validation successful!")
                .then_some(())
        },
    )
    .await;
    assert_eq!(world.log_count(CONFIG_LOADED), 0, "the rename reloaded");
    world.discord.create_role("*SS2:0");
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_runner_names_channel_makes_the_guild_public() {
    // EV-11: listed offline runners stop; live runners post.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.discord.delete_channel(RUNNER_NAMES_CHANNEL);
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_log("is not live", 1).await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn user_messages_in_the_runner_names_channel_reload_the_config() {
    // EV-13: create, edit and delete each reload; a message elsewhere does not
    // (EV-14).
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .channel("general")
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.discord.post_message(OWNER_ID, "general", "hello");
    world.wait_for_log("Skipping message delete", 1).await;
    let id = world
        .discord
        .post_message(OWNER_ID, RUNNER_NAMES_CHANNEL, "note");
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world
        .discord
        .edit_message(RUNNER_NAMES_CHANNEL, &id, "note, edited");
    world.wait_for_log(CONFIG_LOADED, 3).await;
    world.discord.delete_message(RUNNER_NAMES_CHANNEL, &id);
    world.wait_for_log(CONFIG_LOADED, 4).await;
    // The bot's config message is the newest again.
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_pace_message_before_cleanup_logs_the_failed_edit() {
    // CLN-05: the cleanup edit 5 s later gets 404 Unknown Message.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    world
        .discord
        .delete_message(PACE_CHANNEL, ping["id"].as_str().unwrap());
    world
        .wait_for_log("failed to edit message due to: Unknown Message", 1)
        .await;
    // No assert_discord_contract: the mock checks the edit's attachment
    // references against the message, which is gone.
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guild_that_removed_the_bot_gets_no_paces() {
    // EV-17: the second guild shows the pace was handled.
    let world = World::build(GuildSpec::public().roles(&["*SS2:0"]))
        .guild(GuildSpec::public().roles(&["*SS2:0"]))
        .start()
        .await;
    let guild_id = world.discord.guild_id().to_owned();
    world.discord.remove_guild(false);
    world
        .wait_for_log(&format!("Removed guild from cache: {guild_id}"), 1)
        .await;
    world.paceman.send(&live_bastion());
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert_eq!(world.discord.guild(1).messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unavailable_guild_is_reloaded_when_it_returns() {
    // Serenity turns GUILD_DELETE with `unavailable` into guild_unavailable,
    // which the bot does not handle: the guild stays cached. Its GUILD_CREATE
    // after the outage registers the commands again and reloads the config.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    let registrations = |world: &World| {
        world
            .discord
            .requests()
            .iter()
            .filter(|r| r.method == "PUT" && r.path.ends_with("/commands"))
            .count()
    };
    world.discord.remove_guild(true);
    world.discord.restore_guild();
    world.wait_for_log(CONFIG_LOADED, 2).await;
    assert_eq!(registrations(&world), 2);
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.log_count("Removed guild from cache"), 0);
    let token = world.discord.run_command("validate_config", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    world.assert_discord_contract();
}
