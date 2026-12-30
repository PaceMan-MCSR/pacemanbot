//! Changes admins and users make in Discord, and the gateway events that
//! reload (or should reload) the bot's guild config.

use serde_json::{json, Value};

use crate::common::{flush_feed, ids, pinged};
use crate::harness::{
    discord::{GuildSpec, LEADERBOARD_CHANNEL, OWNER_ID, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    fixture, live, Ready, World, CONFIG_LOADED,
};

const PACE_CHANNEL_CREATED: &str = "because #other-versions was created";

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
async fn c8_deleting_the_only_config_message_keeps_the_whitelist() {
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
    // Deleting the message changes nothing: the whitelist is in the database.
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c11_unrelated_channel_create_and_delete_do_not_reload() {
    // Channel events of other channels change nothing: nothing is logged and nothing reloads.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.create_channel("general");
    world.discord.delete_channel("general");
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c12_deleted_pace_channel_leaves_no_destination() {
    // The deleted channel is forgotten: no paces are posted to it.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    let channel_id = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.delete_channel(PACE_CHANNEL);
    world
        .wait_for_log("Cleared the pace channel in guild id", 1)
        .await;
    world.paceman.send(&live_tower());
    flush_feed(&world).await;
    let path = format!("/api/v10/channels/{channel_id}/messages");
    assert!(!world
        .discord
        .requests()
        .iter()
        .any(|r| r.method == "POST" && r.path == path));
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn c13_creating_the_runner_names_channel_changes_nothing() {
    // A channel created later is not read: the guild stays public, so every live runner pings.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    let mut unlisted = live_tower();
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_later_sets_it() {
    // EV-09: a guild without a pace channel uses #other-versions as soon as an
    // admin creates it, and keeps it after a restart.
    let mut world = World::build(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .without_pace_channel(),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.discord.create_channel(PACE_CHANNEL);
    world.wait_for_log(PACE_CHANNEL_CREATED, 1).await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));

    world.stop_and_save().await;
    world.start_bot().await;
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_next_to_an_old_runner_list_starts_private() {
    // An admin who follows the old setup gets no paces of unlisted runners.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .without_pace_channel(),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    world.discord.create_channel(PACE_CHANNEL);
    world.wait_for_log(PACE_CHANNEL_CREATED, 1).await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_keeps_the_one_already_set() {
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.rename_channel(PACE_CHANNEL, "paces");
    world.discord.create_channel(PACE_CHANNEL);
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message("paces", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert_eq!(world.log_count(PACE_CHANNEL_CREATED), 0);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn unreadable_pace_roles_do_not_stop_the_others() {
    // The readable role pings, at startup and after a role event; the others
    // are logged together.
    let world = World::build(GuildSpec::public().roles(&["*17T2:0", "*17Mods", "*17X5:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    world.wait_for_log("with 1 pace roles", 1).await;
    assert_eq!(
        world.log_count("Failed to parse config for guild: failed to make role data for role: "),
        1
    );
    let log = world.bot.log();
    assert!(log.contains("for role: *17Mods "), "{log}");
    assert!(log.contains("for role: *17X5:0 "), "{log}");
    assert!(!log.contains("panicked"), "{log}");
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leaderboard_channel_created_later_changes_nothing() {
    // C10, changed: channel creates do nothing. /lb_channel_17 set chooses the board.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.create_channel(LEADERBOARD_CHANNEL);
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_channel_to_the_pace_channel_changes_nothing() {
    // EV-16, changed: a rename is not an event the bot acts on, so renaming a
    // channel to #other-versions does not set the pace channel.
    let world = World::build(
        GuildSpec::public()
            .without_pace_channel()
            .channel("general"),
    )
    .guild(GuildSpec::public().roles(&["*17T2:0"]))
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.discord.rename_channel("general", PACE_CHANNEL);
    // A pace role reloads the config of both guilds' roles; the rename changed nothing.
    world.discord.create_role("*17T3:0");
    world.wait_for_log(CONFIG_LOADED, 3).await;
    let token =
        world
            .discord
            .run_command_as(OWNER_ID, PACE_CHANNEL, "validate_config_17", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Error: no pace channel is set. Run /pace_channel_17 set in the channel that should get paces."
    );
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_runner_names_channel_changes_nothing() {
    // EV-11, changed: after the import the old channel is never read, so
    // deleting it keeps the whitelist, and the listed runner still pings.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    world.discord.delete_channel(RUNNER_NAMES_CHANNEL);
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    let mut unlisted = live(fixture("1.7.10/01-tower_start.json"), "e2e_runner");
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    world.wait_for_log("is not in the runners channel", 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn user_messages_in_the_runner_names_channel_change_nothing() {
    // EV-13, changed: messages in the old channel never reload the config.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .channel("general")
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    let id = world
        .discord
        .post_message(OWNER_ID, RUNNER_NAMES_CHANNEL, "note");
    world
        .discord
        .edit_message(RUNNER_NAMES_CHANNEL, &id, "note, edited");
    world.discord.delete_message(RUNNER_NAMES_CHANNEL, &id);
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_message_to_the_bot_is_reported() {
    // C9: the bot ignores message events, so a message with no guild is not an error.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world.discord.post_direct_message(OWNER_ID, "hello");
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    assert!(!world.bot.log().contains("Failed to get guild id"));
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
        .wait_for_log("Failed to remove guild from cache:", 1)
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
