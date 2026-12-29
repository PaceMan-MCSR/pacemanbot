//! Guild shapes: missing or empty bot channels, a leaderboard, messages by
//! users, permission overwrites and several guilds.

use serde_json::{json, Value};

use crate::harness::{
    discord::{
        GuildSpec, ATTACH_FILES, BOT_NAME, LEADERBOARD_CHANNEL, OWNER_ID, OWNER_NAME, PACE_CHANNEL,
        RUNNER_NAMES_CHANNEL,
    },
    fixture, live, Ready, World, CONFIG_LOADED,
};

const CONFIG_FAILED: &str = "Failed to parse config for guild";

fn whitelist(action: &str) -> Value {
    let mut options = vec![
        json!({"name": "action", "type": 3, "value": action}),
        json!({"name": "ign", "type": 3, "value": "e2e_runner"}),
    ];
    for (name, value) in [
        ("first_structure", 1),
        ("second_structure", 2),
        ("blind", 3),
        ("eye_spy", 4),
        ("end_enter", 9),
    ] {
        options.push(json!({"name": name, "type": 4, "value": value}));
    }
    Value::Array(options)
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_pace_channel_validate_config_names_it() {
    // VC-03 and CFG-11: the config cannot load, and /validate_config says why.
    let world = World::build(
        GuildSpec::public()
            .without_pace_channel()
            .channel("general"),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;
    let token = world
        .discord
        .run_command_as(OWNER_ID, "general", "validate_config", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Error: failed to find #pacemanbot in guild name: PaceMan E2E"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn whitelist_in_an_empty_runner_names_channel_posts_the_config() {
    // VC-04 then WL-06: an empty runner-names channel fails the config until
    // /whitelist posts the first config message, whose MESSAGE_CREATE reloads it.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .channel(RUNNER_NAMES_CHANNEL),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_FAILED, 1).await;
    let token = world
        .discord
        .run_command("whitelist", whitelist("add_or_update"));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Updated config!"
    );
    let config = world.wait_for_message(RUNNER_NAMES_CHANNEL, 1).await;
    assert_eq!(config["author"]["id"], crate::harness::discord::BOT_ID);
    assert_eq!(config["content"], "```\n\ne2e_runner:1/2/3/4/9\n```");

    // The guild is private now: the listed runner's offline pace is posted.
    world.wait_for_log(CONFIG_LOADED, 1).await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_names_message_written_by_a_user_is_unreadable() {
    // The bot lacks the MESSAGE_CONTENT intent, so Discord hides the content
    // of a config message an admin wrote: the guild is private with no
    // runners. WL-09: /whitelist refuses to edit a message it did not write.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"]).message(
        RUNNER_NAMES_CHANNEL,
        OWNER_NAME,
        "e2e_runner:1/1/1/1/1",
    ))
    .await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());

    let token = world
        .discord
        .run_command("whitelist", whitelist("add_or_update"));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Failed to handle application command interaction: failed to execute command: \
         failed as the first message in #pacemanbot-runner-names is not from the bot."
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finish_is_ranked_into_the_seeded_leaderboard() {
    // LB-02: an 8:20 finish goes between bob's 7:00 and alice's 9:00.
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```")
            .message(
                LEADERBOARD_CHANNEL,
                BOT_NAME,
                "## Runner Leaderboard\n\n`9:00`\t\talice\n`7:00`\t\tbob",
            ),
    )
    .await;
    world.paceman.send(&fixture("1.16.1/07-completion.json"));
    world.wait_for_log("Updated leaderboard", 1).await;
    let board = &world.discord.messages(LEADERBOARD_CHANNEL)[0];
    assert_eq!(
        board["content"],
        "## Runner Leaderboard\n\n`7:00`\t\tbob\n`8:20`\t\te2eˍrunner\n`9:00`\t\talice"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_leaderboard_written_by_a_user_cannot_be_edited() {
    // LB-09: the board's oldest message is the owner's, so its content is
    // hidden from the bot and Discord refuses the bot's edit with 50005.
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```")
            .message(
                LEADERBOARD_CHANNEL,
                OWNER_NAME,
                "## Runner Leaderboard\n\n`9:00`\t\talice",
            ),
    )
    .await;
    world.paceman.send(&fixture("1.16.1/07-completion.json"));
    world
        .wait_for_log("Cannot edit a message authored by another user", 1)
        .await;
    // The finish itself was posted.
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"],
        "## Runner Leaderboard\n\n`9:00`\t\talice"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_files_denied_to_everyone_in_the_channel_gives_an_embed() {
    // Permissions, "Permission Overwrites": the @everyone overwrite applies to
    // the bot too, and no role or member overwrite allows ATTACH_FILES back.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"]).overwrite(
        PACE_CHANNEL,
        "@everyone",
        0,
        ATTACH_FILES,
    ))
    .await;
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(world
        .discord
        .uploads(message["id"].as_str().unwrap())
        .is_empty());
    assert_eq!(message["embeds"][0]["author"]["name"], "e2eˍrunner");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_pace_reaches_every_eligible_guild_with_one_card() {
    // DSP-14: both guilds have a role the pace beats; the card is rendered once.
    let world = World::build(GuildSpec::public().roles(&["*SS2:0"]))
        .guild(GuildSpec::public().roles(&["*SS1:0"]))
        .start()
        .await;
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    let first = world.wait_for_message(PACE_CHANNEL, 1).await;
    let second_guild = world.discord.guild(1);
    let log = || world.report();
    let second = crate::harness::eventually(
        "the pace in the second guild",
        std::time::Duration::from_secs(20),
        &log,
        || {
            let m = second_guild.messages(PACE_CHANNEL).first().cloned();
            async move { m }
        },
    )
    .await;
    assert_eq!(
        first["mention_roles"],
        json!([world.discord.role_id("*SS2:0").unwrap()])
    );
    assert_eq!(
        second["mention_roles"],
        json!([second_guild.role_id("*SS1:0").unwrap()])
    );
    let png = |m: &Value| {
        world.discord.uploads(m["id"].as_str().unwrap())[0]
            .bytes
            .clone()
    };
    assert_eq!(png(&first), png(&second));
    world.assert_discord_contract();
}

fn unlisted_finish() -> Value {
    let mut finish = live(fixture("1.16.1/07-completion.json"), "outside");
    finish["nickname"] = json!("outside");
    finish["user"]["uuid"] = json!("9a8e24df4c8549d696a6951da84fa5c4");
    finish["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["igt"] = json!(540_000);
    finish
}

#[tokio::test(flavor = "multi_thread")]
async fn previously_seen_runner_is_blocked_before_and_after_first_whitelist_entry() {
    let world = World::start(GuildSpec::public()).await;
    world.paceman.send(&unlisted_finish());
    world.wait_for_message(PACE_CHANNEL, 1).await;

    world.discord.create_channel(RUNNER_NAMES_CHANNEL);
    world.wait_for_log(CONFIG_FAILED, 1).await;
    world.paceman.send(&unlisted_finish());
    world
        .wait_for_log("outside is not in the runners channel", 1)
        .await;

    let token = world
        .discord
        .run_command("whitelist", whitelist("add_or_update"));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Updated config!"
    );
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&unlisted_finish());
    world
        .wait_for_log("outside is not in the runners channel", 2)
        .await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.paceman.send(&fixture("1.16.1/07-completion.json"));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_an_existing_list_replaces_public_state_before_validation() {
    let world =
        World::start(GuildSpec::public().message("old-list", BOT_NAME, "e2e_runner:1/2/3/4/5"))
            .await;
    world.paceman.send(&unlisted_finish());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world
        .discord
        .rename_channel("old-list", RUNNER_NAMES_CHANNEL);
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&unlisted_finish());
    world
        .wait_for_log("outside is not in the runners channel", 1)
        .await;
    world.paceman.send(&fixture("1.16.1/07-completion.json"));
    world.wait_for_message(PACE_CHANNEL, 2).await;

    let token = world.discord.run_command("validate_config", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert!(reply["content"]
        .as_str()
        .unwrap()
        .contains("Whitelist mode. Configured runners: 1."));
    world.wait_for_log(CONFIG_LOADED, 3).await;
    world.paceman.send(&unlisted_finish());
    world
        .wait_for_log("outside is not in the runners channel", 2)
        .await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 2);

    world
        .discord
        .rename_channel(RUNNER_NAMES_CHANNEL, "old-list");
    world.wait_for_log(CONFIG_LOADED, 4).await;
    world.paceman.send(&unlisted_finish());
    world.wait_for_message(PACE_CHANNEL, 3).await;
    world.assert_discord_contract();
}
