//! Changes admins and users make in Discord, and the gateway events that
//! reload (or should reload) the bot's guild config.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, BOT_ID, OWNER_ID, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    fixture, live, Ready, World, CONFIG_LOADED,
};

const PACE_CHANNEL_CREATED: &str = "because #pacemanbot was created";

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
#[ignore = "BUG EV-05: GUILD_ROLE_UPDATE does not reload the changed threshold"]
async fn ev05_renaming_a_pace_role_updates_its_threshold() {
    let world = World::start(GuildSpec::public().roles(&["*SS3:0", "*SS4:0"])).await;
    world.discord.rename_role("*SS3:0", "*SS2:0");
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    let mut pace = live_bastion();
    pace["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["igt"] = json!(150000);
    world.paceman.send(&pace);
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS4:0"]));
    world.assert_discord_contract();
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
async fn ev06_unrelated_role_creates_are_skipped_without_reloading() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    for (index, role) in ["Mods", "*115SS5:0", "*17SS5:0", "*aaSS5:0"]
        .iter()
        .enumerate()
    {
        world.discord.create_role(role);
        world
            .wait_for_log("Skipping role create event", index + 1)
            .await;
        assert_eq!(world.log_count(CONFIG_LOADED), 1, "creating {role}");
    }
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ev10_creating_runner_names_changes_nothing() {
    // EV-10, changed: channel creates do nothing, and so do the messages an
    // admin posts in the old channel. The guild stays public.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    world
        .discord
        .post_message(BOT_ID, RUNNER_NAMES_CHANNEL, "e2e_runner:10/10/10/10/10");
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    let mut unlisted = live_bastion();
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ev15_editing_the_runner_names_message_changes_nothing() {
    // EV-15, changed: the whitelist is in the database, so an edit of the old
    // config message neither fails a reload nor changes the whitelist.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("e2e_runner:10/10/10/10/10"),
    )
    .await;
    let config = world.discord.messages(RUNNER_NAMES_CHANNEL);
    let id = config.last().unwrap()["id"].as_str().unwrap();
    world
        .discord
        .edit_message(RUNNER_NAMES_CHANNEL, id, "invalid line");
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    assert_eq!(world.log_count(CONFIG_FAILED), 0);
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    let mut unlisted = live_bastion();
    unlisted["nickname"] = json!("unlisted_runner");
    world.paceman.send(&unlisted);
    world.wait_for_log("is not in the runners channel", 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG EV-12: deleting the pace channel leaves its stale cache entry active"]
async fn ev12_deleted_pace_channel_receives_no_further_posts() {
    let world = World::build(GuildSpec::public().roles(&["*SS2:0"]))
        .guild(GuildSpec::public().roles(&["*SS2:0"]))
        .start()
        .await;
    let deleted_id = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.delete_channel(PACE_CHANNEL);
    world.wait_for_log(CONFIG_FAILED, 1).await;
    // A second pace reaching the surviving guild proves the first was fully
    // dispatched to every guild, independently of guild iteration order.
    world.paceman.send(&live_bastion());
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    world.paceman.send(&live_bastion());
    world.wait_for_log("in guild name: PaceMan E2E 2.", 2).await;
    let path = format!("/api/v10/channels/{deleted_id}/messages");
    assert!(!world
        .discord
        .requests()
        .iter()
        .any(|r| r.method == "POST" && r.path == path));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ev14_other_channel_message_events_do_not_reload() {
    // EV-14: the bot ignores message events in every channel.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"]).channel("general")).await;
    let id = world.discord.post_message(OWNER_ID, "general", "hello");
    world.discord.edit_message("general", &id, "edited");
    world.discord.delete_message("general", &id);
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    assert_eq!(world.log_count(CONFIG_LOADED), 1);
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_later_sets_it() {
    // EV-09: a guild without a pace channel uses #pacemanbot as soon as an
    // admin creates it, and keeps it after a restart.
    let mut world = World::build(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_pace_channel(),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.discord.create_channel(PACE_CHANNEL);
    world.wait_for_log(PACE_CHANNEL_CREATED, 1).await;
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));

    world.stop_and_save().await;
    world.start_bot().await;
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 2).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_next_to_an_old_runner_list_starts_private() {
    // An admin who follows the old setup gets no paces of unlisted runners.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_pace_channel(),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    world.discord.create_channel(PACE_CHANNEL);
    world.wait_for_log(PACE_CHANNEL_CREATED, 1).await;
    world.paceman.send(&live_bastion());
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn creating_the_pace_channel_keeps_the_one_already_set() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.discord.rename_channel(PACE_CHANNEL, "paces");
    world.discord.create_channel(PACE_CHANNEL);
    world.discord.create_role("Mods");
    world.wait_for_log("Skipping role create event", 1).await;
    world.paceman.send(&live_bastion());
    world.wait_for_message("paces", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert_eq!(world.log_count(PACE_CHANNEL_CREATED), 0);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn unreadable_pace_roles_do_not_stop_the_others() {
    // The readable role pings, at startup and after a role event; the others
    // are logged together.
    let world = World::build(GuildSpec::public().roles(&["*SS2:0", "*Mods", "*X5:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    world.wait_for_log("with 1 pace roles", 1).await;
    assert_eq!(
        world.log_count("Failed to parse config for guild: failed to make role data for role: "),
        1
    );
    let log = world.bot.log();
    assert!(log.contains("for role: *Mods "), "{log}");
    assert!(log.contains("for role: *X5:0 "), "{log}");
    assert!(!log.contains("panicked"), "{log}");
    world.paceman.send(&live_bastion());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_channel_to_the_pace_channel_changes_nothing() {
    // EV-16, changed: a rename is not an event the bot acts on, so renaming a
    // channel to #pacemanbot does not set the pace channel.
    let world = World::build(
        GuildSpec::public()
            .without_pace_channel()
            .channel("general"),
    )
    .guild(GuildSpec::public().roles(&["*SS2:0"]))
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.discord.rename_channel("general", PACE_CHANNEL);
    // A pace role reloads the config of both guilds' roles; the rename changed nothing.
    world.discord.create_role("*SS3:0");
    world.wait_for_log(CONFIG_LOADED, 3).await;
    let token = world
        .discord
        .run_command_as(OWNER_ID, PACE_CHANNEL, "validate_config", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Error: no pace channel is set. Run /pace_channel set in the channel that should get paces."
    );
    world.paceman.send(&live_bastion());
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
            .roles(&["*SS2:0"])
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.discord.delete_channel(RUNNER_NAMES_CHANNEL);
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
    let mut unlisted = live_bastion();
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
            .roles(&["*SS2:0"])
            .channel("general")
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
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
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*SS2:0"]));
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
