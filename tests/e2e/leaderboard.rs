//! Finish leaderboard creation, personal bests and failure handling.

use serde_json::Value;

use crate::harness::{
    discord::{Fault, GuildSpec, BOT_ID, BOT_NAME, LEADERBOARD_CHANNEL, OWNER_ID, PACE_CHANNEL},
    subcommand, World,
};
use crate::util::{at, pace, streamed};

const BOARD: &str = "## Runner Leaderboard\n\n";
const UPDATED: &str = "Updated leaderboard";
const NO_BOARD: &str = "Can't handle non pace event for guild name";

fn private() -> GuildSpec {
    GuildSpec::public().runner_names("```\ne2e_runner:10/10/10/10/10\n```")
}

fn finish(igt: u64) -> Value {
    at(pace("06-completion.json"), igt)
}

fn board_requests(world: &World) -> Vec<(String, u16)> {
    let channel = world.discord.channel_id(LEADERBOARD_CHANNEL).unwrap();
    let prefix = format!("/api/v10/channels/{channel}/messages");
    world
        .discord
        .requests()
        .into_iter()
        .filter(|r| r.path.starts_with(&prefix))
        .map(|r| (r.method, r.status))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn first_finish_creates_the_board() {
    // P07
    let world = World::start(private().channel(LEADERBOARD_CHANNEL)).await;
    world.paceman.send(&finish(500_000));
    world.wait_for_log(UPDATED, 1).await;
    let messages = world.discord.messages(LEADERBOARD_CHANNEL);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["author"]["id"], BOT_ID);
    assert_eq!(
        messages[0]["content"],
        format!("{BOARD}`8:20`\t\te2eˍrunner")
    );
    assert_eq!(
        board_requests(&world),
        [("GET".into(), 200), ("POST".into(), 200)]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn faster_finish_replaces_best_slower_finish_does_not() {
    // P08: sorting among different runners is covered in guilds.rs.
    let world = World::start(private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`9:00`\t\te2eˍrunner"),
    ))
    .await;
    let id = world.discord.messages(LEADERBOARD_CHANNEL)[0]["id"].clone();
    for (i, igt) in [500_000, 530_000].into_iter().enumerate() {
        world.paceman.send(&finish(igt));
        world.wait_for_log(UPDATED, i + 1).await;
        let messages = world.discord.messages(LEADERBOARD_CHANNEL);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["id"], id);
        assert_eq!(
            messages[0]["content"],
            format!("{BOARD}`8:20`\t\te2eˍrunner")
        );
    }
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 2);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn public_guild_does_not_update_a_board() {
    // A public guild never reads or writes the board.
    let world = World::start(GuildSpec::public().channel(LEADERBOARD_CHANNEL)).await;
    let before = board_requests(&world);
    world.paceman.send(&streamed(finish(500_000)));
    world.wait_for_log(NO_BOARD, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    assert!(world.discord.messages(LEADERBOARD_CHANNEL).is_empty());
    assert_eq!(board_requests(&world), before);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guild_without_a_board_still_posts_the_finish() {
    let world = World::start(private()).await;
    world.paceman.send(&finish(500_000));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.wait_for_log(NO_BOARD, 1).await;
    assert!(world.discord.channel_id(LEADERBOARD_CHANNEL).is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_board_does_not_lose_finishes() {
    // P11: a line without a tab pair is a recoverable parse error.
    let world = World::start(private().message(LEADERBOARD_CHANNEL, BOT_NAME, "hello")).await;
    for count in 1..=2 {
        world.paceman.send(&finish(500_000));
        world
            .wait_for_log("failed to parse leaderboard message.", count)
            .await;
        world.wait_for_message(PACE_CHANNEL, count).await;
    }
    assert_eq!(
        world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"],
        "hello"
    );
    assert_eq!(
        board_requests(&world),
        [("GET".into(), 200), ("GET".into(), 200)]
    );
    assert_eq!(world.paceman.client_count(), 1);
    world.assert_discord_contract();
}

async fn invalid_board_time_is_recoverable(time: &str) {
    let world = World::start(private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`{time}`\t\tx"),
    ))
    .await;
    world.paceman.send(&finish(500_000));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.wait_for_log("failed to update leaderboard", 1).await;
    world.paceman.send(&finish(500_000));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(world.paceman.client_count(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn non_numeric_board_time_does_not_kill_the_feed() {
    invalid_board_time_is_recoverable("ab:00").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_board_time_does_not_kill_the_feed() {
    invalid_board_time_is_recoverable("300:00").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG P13: only the newest 100 messages are searched, missing the real board"]
async fn board_before_latest_hundred_messages_is_updated() {
    let mut guild = private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`9:00`\t\talice"),
    );
    for _ in 0..100 {
        guild = guild.message(LEADERBOARD_CHANNEL, BOT_NAME, "unrelated later message");
    }
    let world = World::start(guild).await;
    world.paceman.send(&finish(500_000));
    world.wait_for_log(UPDATED, 1).await;
    let messages = world.discord.messages(LEADERBOARD_CHANNEL);
    assert_eq!(messages.len(), 101);
    assert_eq!(
        messages[0]["content"],
        format!("{BOARD}`8:20`\t\te2eˍrunner\n`9:00`\t\talice")
    );
    assert!(messages[1..]
        .iter()
        .all(|m| m["content"] == "unrelated later message"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_finish_send_does_not_update_board() {
    // A board update must follow a successful finish message.
    let world = World::start(private().channel(LEADERBOARD_CHANNEL)).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.fail(Fault::new(
        "POST",
        &format!("/channels/{channel}/messages"),
        403,
        50013,
    ));
    let before = board_requests(&world);
    world.paceman.send(&finish(500_000));
    world
        .wait_for_log(
            "Failed to send split: 'Finish' due to: Missing Permissions",
            1,
        )
        .await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert!(world.discord.messages(LEADERBOARD_CHANNEL).is_empty());
    assert_eq!(board_requests(&world), before);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finish_over_the_runner_limit_does_not_touch_the_board() {
    // P09: a finish that the runner's limit filters out never reaches the board.
    let board = format!("{BOARD}`9:00`\t\talice");
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\ne2e_runner:10/10/10/10/10/2\n```")
            .message(LEADERBOARD_CHANNEL, BOT_NAME, &board),
    )
    .await;
    let before = board_requests(&world);
    world.paceman.send(&finish(120_000));
    world
        .wait_for_log("finish time is above the defined amount", 1)
        .await;
    assert_eq!(board_requests(&world), before);
    assert_eq!(
        world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"].as_str(),
        Some(board.as_str())
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_channel_created_later_is_used_once_it_is_chosen() {
    // B11, changed: creating the board channel changes nothing. /lb_channel_115
    // set in it makes the next finish create the board there.
    let world = World::start(private()).await;
    world.discord.create_channel(LEADERBOARD_CHANNEL);
    let token = world.discord.run_command_as(
        OWNER_ID,
        LEADERBOARD_CHANNEL,
        "lb_channel_115",
        subcommand("set", vec![]),
    );
    world.discord.reply(&token, &|| world.report()).await;
    world.paceman.send(&finish(500_000));
    world.wait_for_log(UPDATED, 1).await;
    assert_eq!(
        world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"].as_str(),
        Some(format!("{BOARD}`8:20`\t\te2eˍrunner").as_str())
    );
    world.assert_discord_contract();
}
