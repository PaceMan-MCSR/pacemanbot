//! Guild shapes: missing or empty bot channels, a leaderboard, messages by
//! users, permission overwrites and several guilds.

use serde_json::{json, Value};

use crate::harness::{
    discord::{
        GuildSpec, ATTACH_FILES, BOT_NAME, LEADERBOARD_CHANNEL, OWNER_ID, OWNER_NAME, PACE_CHANNEL,
        RUNNER_NAMES_CHANNEL,
    },
    fixture, live, split_options, string_option, subcommand, Ready, World, CONFIG_LOADED,
};

/// `/whitelist add_or_update ign:e2e_runner` with every split.
fn add() -> Value {
    let mut options = vec![string_option("ign", "e2e_runner")];
    options.extend(split_options(&[
        ("first_structure", 1),
        ("second_structure", 2),
        ("blind", 3),
        ("eye_spy", 4),
        ("end_enter", 9),
    ]));
    subcommand("add_or_update", options)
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
    world.wait_for_log(CONFIG_LOADED, 1).await;
    let token = world
        .discord
        .run_command_as(OWNER_ID, "general", "validate_config", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Error: no pace channel is set. Run /pace_channel set in the channel that should get paces."
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_runner_names_channel_is_private_until_the_first_add() {
    // VC-04 then WL-06, changed: the empty channel imports as a private
    // whitelist with no runners. The first add is stored in the database and
    // turns the whitelist on; the channel gets no message.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .channel(RUNNER_NAMES_CHANNEL),
    )
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    let token = world.discord.run_command("whitelist", add());
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Updated config!"
    );
    assert!(world.discord.messages(RUNNER_NAMES_CHANNEL).is_empty());

    // The guild is private with the listed runner: its offline pace is posted.
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_names_message_written_by_a_user_is_unreadable() {
    // WL-09. The bot lacks the MESSAGE_CONTENT intent, so Discord hides the
    // content of a message an admin wrote. The guild starts private and empty,
    // and /whitelist works from there.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"]).message(
        RUNNER_NAMES_CHANNEL,
        OWNER_NAME,
        "e2e_runner:1/1/1/1/1",
    ))
    .await;
    let pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
    world.paceman.send(&pace);
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());

    let token = world.discord.run_command("whitelist", add());
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Updated config!"
    );
    world.paceman.send(&pace);
    world.wait_for_message(PACE_CHANNEL, 1).await;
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
