//! Changes admins and users make in Discord, and the gateway events that
//! reload (or should reload) the bot's guild config.

use std::time::Duration;

use serde_json::{json, Value};

use crate::common::{ids, pinged};
use crate::harness::{
    discord::{GuildSpec, LEADERBOARD_CHANNEL, OWNER_ID, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    eventually, fixture, live, Ready, World, CONFIG_LOADED,
};

const CONFIG_FAILED: &str = "Failed to parse config for guild";

fn live_tower() -> Value {
    live(fixture("1.7.10/01-tower_start.json"), "e2e_runner")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pace_role_an_admin_creates_pings_on_the_next_pace() {
    // C1.
    let world = World::start(GuildSpec::public()).await;
    world.discord.create_role("*17T3:0");
    world.wait_for_log("with 1 pace roles", 1).await;
    world.paceman.send(&live_tower());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T3:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG C5: there is no GUILD_ROLE_UPDATE handler, so a role renamed to *17T3:0 is not loaded"]
async fn a_role_renamed_into_a_pace_role_pings() {
    // Discord's UI creates "new role" first, then the admin renames it.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.create_role("new role");
    world.wait_for_log("Skipping role create event", 1).await;
    world.discord.rename_role("new role", "*17T3:0");
    world.paceman.send(&live_tower());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0", "*17T3:0"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pace_role_an_admin_deletes_no_longer_pings() {
    // C3.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0", "*17T3:0"])).await;
    world.discord.delete_role("*17T3:0");
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&live_tower());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c2_c4_unrelated_role_create_and_delete_do_not_reload() {
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.discord.delete_role("Mods");
    world.wait_for_log("Skipping role create event", 2).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&live_tower());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c8_deleting_the_only_config_message_keeps_the_stale_whitelist() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("e2e_runner:10/10"),
    )
    .await;
    let config = world.discord.messages(RUNNER_NAMES_CHANNEL);
    world
        .discord
        .delete_message(RUNNER_NAMES_CHANNEL, config[0]["id"].as_str().unwrap());
    world.wait_for_log(CONFIG_FAILED, 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c11_unrelated_channel_create_and_delete_do_not_reload() {
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.create_channel("general");
    world.wait_for_log("Skipping channel event", 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.discord.delete_channel("general");
    world.wait_for_log("Skipping channel event", 2).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c12_deleted_pace_channel_leaves_a_stale_destination() {
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    let channel_id = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.delete_channel(PACE_CHANNEL);
    world
        .wait_for_log(
            "failed to find #other-versions in guild name: PaceMan E2E",
            1,
        )
        .await;
    world.paceman.send(&live_tower());
    world
        .wait_for_log(
            "[ERROR] Failed to send split: 'Tower Start' due to: Unknown Channel",
            1,
        )
        .await;
    let path = format!("/api/v10/channels/{channel_id}/messages");
    assert!(world
        .discord
        .requests()
        .iter()
        .any(|r| r.method == "POST" && r.path == path && r.status == 404));
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c13_empty_runner_channel_uses_the_stale_public_whitelist() {
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    world.wait_for_log(CONFIG_FAILED, 1).await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert!(ping["content"].as_str().unwrap().starts_with('⚪'));
    let mut unlisted = live_tower();
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    world.wait_for_log("is not in the runners channel", 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 2);
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_later_starts_paces() {
    // C10.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .without_pace_channel(),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;
    world.discord.create_channel(PACE_CHANNEL);
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leaderboard_channel_created_later_reloads_the_config() {
    // C10: the leaderboard channel is one of the channels the config reads.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.create_channel(LEADERBOARD_CHANNEL);
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_channel_to_the_pace_channel_waits_for_another_reload() {
    // Channel-update gap beyond C10: the rename alone loads nothing;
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
            let token = world.discord.run_command("validate_config_17", json!([]));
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
    world.discord.create_role("*17T2:0");
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_runner_names_channel_makes_the_guild_public() {
    // Channel-deletion routing: listed offline runners stop; live runners post.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    world.discord.delete_channel(RUNNER_NAMES_CHANNEL);
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    world.wait_for_log("is not live", 1).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn user_messages_in_the_runner_names_channel_reload_the_config() {
    // C6, C7, C8: create, edit and delete each reload; a message elsewhere does not.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .channel("general")
            .runner_names("```\ne2e_runner:10/10\n```"),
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
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_message_to_the_bot_is_reported() {
    // C9: a message with no guild cannot be matched to a guild's config.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.post_direct_message(OWNER_ID, "hello");
    world
        .wait_for_log("[ERROR] Failed to get guild id for message event.", 1)
        .await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG D7: the newest message in the runner-names channel is read as the config"]
async fn a_newer_member_message_does_not_replace_the_config() {
    // D7: the bot's config message is the config, whatever was posted after it.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    world
        .discord
        .post_message(OWNER_ID, RUNNER_NAMES_CHANNEL, "thanks");
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_pace_message_before_cleanup_logs_the_failed_edit() {
    // S6: the cleanup edit 5 s later gets 404 Unknown Message.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.paceman.send(&live_tower());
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
    // B3: the second guild shows the pace was handled.
    let world = World::build(GuildSpec::public().roles(&["*17T2:0"]))
        .guild(GuildSpec::public().roles(&["*17T2:0"]))
        .start()
        .await;
    let guild_id = world.discord.guild_id().to_owned();
    world.discord.remove_guild(false);
    world
        .wait_for_log(&format!("Removed guild from cache: {guild_id}"), 1)
        .await;
    world.paceman.send(&live_tower());
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert_eq!(world.discord.guild(1).messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guild_delete_for_an_uncached_guild_is_reported() {
    // B4: the bot never cached this guild, so there is nothing to remove.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.remove_unknown_guild();
    world
        .wait_for_log(
            "[ERROR] Failed to delete guild: get guild id for deleted guild.",
            1,
        )
        .await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unavailable_guild_is_reloaded_when_it_returns() {
    // Serenity turns GUILD_DELETE with `unavailable` into guild_unavailable,
    // which the bot does not handle: the guild stays cached. Its GUILD_CREATE
    // after the outage registers the commands again and reloads the config.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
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
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.log_count("Removed guild from cache"), 0);
    let token = world.discord.run_command("validate_config_17", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    world.assert_discord_contract();
}
