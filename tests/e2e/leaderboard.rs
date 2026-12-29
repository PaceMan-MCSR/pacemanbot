//! Finish leaderboard behavior through the feed and Discord interfaces.

use std::time::Duration;

use serde_json::{json, Value};

use crate::common::{ids, pinged};
use crate::harness::{
    discord::{Fault, GuildSpec, BOT_NAME, LEADERBOARD_CHANNEL, PACE_CHANNEL},
    eventually, fixture, live, World, CONFIG_LOADED,
};

const BOARD: &str = "## Runner Leaderboard\n\n";

fn private() -> GuildSpec {
    GuildSpec::public().runner_names("```\ne2e_runner:10/10\n```")
}

fn finish(igt: u64) -> Value {
    let mut finish = fixture("1.7.10/03-completion.json");
    finish["eventList"][0]["igt"] = json!(igt);
    finish["eventList"][0]["rta"] = json!(igt);
    finish
}

fn board_requests(world: &World) -> Vec<(String, u16)> {
    let channel = world.discord.channel_id(LEADERBOARD_CHANNEL).unwrap();
    let path = format!("/api/v10/channels/{channel}/messages");
    world
        .discord
        .requests()
        .into_iter()
        .filter(|r| r.path.starts_with(&path))
        .map(|r| (r.method, r.status))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn first_finish_creates_a_board() {
    // U7: an empty leaderboard channel gets its first message.
    let world = World::start(private().channel(LEADERBOARD_CHANNEL)).await;
    world.paceman.send(&fixture("1.7.10/03-completion.json"));
    world.wait_for_log("Updated leaderboard", 1).await;
    let messages = world.discord.messages(LEADERBOARD_CHANNEL);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["author"]["id"], crate::harness::discord::BOT_ID);
    assert_eq!(
        messages[0]["content"],
        format!("{BOARD}`0:30`\t\te2eˍrunner")
    );
    assert_eq!(
        board_requests(&world),
        [("GET".into(), 200), ("POST".into(), 200)]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn personal_best_improves_but_never_regresses() {
    // U9: a 0:30 finish does not beat the board's 0:20; a 0:10 finish does.
    let world = World::start(private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`0:20`\t\te2eˍrunner"),
    ))
    .await;
    let id = world.discord.messages(LEADERBOARD_CHANNEL)[0]["id"].clone();
    for (i, (time, best)) in [(30_000, "0:20"), (10_000, "0:10")].into_iter().enumerate() {
        world.paceman.send(&finish(time));
        world.wait_for_log("Updated leaderboard", i + 1).await;
        let messages = world.discord.messages(LEADERBOARD_CHANNEL);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["id"], id);
        assert_eq!(
            messages[0]["content"],
            format!("{BOARD}`{best}`\t\te2eˍrunner")
        );
    }
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 2);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn public_guild_does_not_update_its_board() {
    // U10: a leaderboard channel alone does not make a guild private.
    let world = World::start(GuildSpec::public().channel(LEADERBOARD_CHANNEL)).await;
    let before = board_requests(&world);
    world.paceman.send(&live(finish(30_000), "e2e_runner"));
    world.wait_for_log("Can't handle non pace event", 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    assert!(world.discord.messages(LEADERBOARD_CHANNEL).is_empty());
    assert_eq!(board_requests(&world), before);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_board_does_not_stop_the_feed() {
    // U11: a line without a tab pair is rejected without editing the board.
    let world = World::start(private().message(LEADERBOARD_CHANNEL, BOT_NAME, "hello")).await;
    for count in 1..=2 {
        world.paceman.send(&finish(30_000));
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

#[tokio::test(flavor = "multi_thread")]
async fn failed_finish_send_does_not_touch_board() {
    // U15: the finish must be posted before the leaderboard is updated.
    let world = World::start(private().channel(LEADERBOARD_CHANNEL)).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.fail(Fault::new(
        "POST",
        &format!("/channels/{channel}/messages"),
        403,
        50013,
    ));
    let before = board_requests(&world);
    world.paceman.send(&finish(30_000));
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
#[ignore = "BUG: update_leaderboard fetches only the newest 100 messages and misses an older board"]
async fn board_older_than_one_hundred_messages_is_updated() {
    // U14: the board is the oldest message, even beyond the newest 100.
    let mut guild = private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`1:00`\t\talice"),
    );
    for _ in 0..100 {
        guild = guild.message(LEADERBOARD_CHANNEL, BOT_NAME, "unrelated later message");
    }
    let world = World::start(guild).await;
    world.paceman.send(&finish(30_000));
    world.wait_for_log("Updated leaderboard", 1).await;
    let messages = world.discord.messages(LEADERBOARD_CHANNEL);
    assert_eq!(messages.len(), 101);
    assert_eq!(
        messages[0]["content"],
        format!("{BOARD}`0:30`\t\te2eˍrunner\n`1:00`\t\talice")
    );
    assert!(messages[1..]
        .iter()
        .all(|m| m["content"] == "unrelated later message"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crashed_listener_is_replaced_on_the_next_ready() {
    // B2: a board time that is not a number panics the listener task. The
    // next READY starts a new listener, and paces flow again.
    let world = World::start(private().roles(&["*17TPB"]).message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        "`x:yz`\t\talice",
    ))
    .await;
    world.paceman.send(&finish(30_000));
    world.wait_for_log("panicked at", 1).await;
    world.discord.drop_gateway();
    world
        .wait_for_log(
            "[WARN] PaceMan WebSocket listener exited unexpectedly. Started replacement.",
            1,
        )
        .await;
    // Until the guild arrives again, the bot skips its paces.
    world.wait_for_log(CONFIG_LOADED, 2).await;
    let log = || world.report();
    eventually("the feed client", Duration::from_secs(20), &log, || {
        let joined = world.paceman.client_count() == 1;
        async move { joined.then_some(()) }
    })
    .await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17TPB"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG U12: a leaderboard time that is not a number panics the feed listener"]
async fn malformed_board_time_does_not_stop_the_feed() {
    // U12: a bad time is rejected like any other malformed board line.
    let world =
        World::start(private().message(LEADERBOARD_CHANNEL, BOT_NAME, "`x:yz`\t\talice")).await;
    for count in 1..=2 {
        world.paceman.send(&finish(30_000));
        world
            .wait_for_log("failed to parse leaderboard message.", count)
            .await;
        world.wait_for_message(PACE_CHANNEL, count).await;
    }
    assert_eq!(
        world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"],
        "`x:yz`\t\talice"
    );
    assert_eq!(world.paceman.client_count(), 1);
    world.assert_discord_contract();
}
