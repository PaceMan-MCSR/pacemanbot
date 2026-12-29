//! Finish eligibility, presentation and private runner leaderboards.

use serde_json::{json, Value};

use crate::harness::{
    discord::{Fault, GuildSpec, BOT_NAME, LEADERBOARD_CHANNEL, PACE_CHANNEL},
    fixture, live, World,
};

const BOARD: &str = "## Runner Leaderboard\n\n";
const UPDATED: &str = "Updated leaderboard";
const PUBLIC_LIMIT: &str = "not a sub 10 completion and the guild is public";
const PRIVATE_LIMIT: &str = "finish time is above the defined amount";
const NO_BOARD: &str = "Can't handle non pace event for guild name";

fn private() -> GuildSpec {
    GuildSpec::public().runner_names("```\ne2e_runner:10/10/10/10/10\n```")
}

fn completion(igt: u64) -> Value {
    let mut finish = fixture("1.16.1/07-completion.json");
    let last = finish["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    last["igt"] = json!(igt);
    last["rta"] = json!(igt);
    finish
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
async fn public_finish_requires_strictly_less_than_ten_minutes() {
    // FIN-02, FIN-03: the millisecond boundary is truncated only for display.
    let world = World::start(GuildSpec::public()).await;
    world.paceman.send(&live(completion(600_000), "e2e_runner"));
    world.wait_for_log(PUBLIC_LIMIT, 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());

    world.paceman.send(&live(completion(599_999), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.wait_for_log(NO_BOARD, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_finish_without_a_threshold_or_leaderboard_still_posts() {
    // FIN-04, LB-05: five config fields leave the finish limit unspecified.
    let world = World::start(private()).await;
    world.paceman.send(&completion(1_500_000));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    world.wait_for_log(NO_BOARD, 1).await;
    let gallery = message["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == 12)
        .unwrap();
    assert_eq!(
        gallery["items"][0]["description"],
        "e2e_runner. Finish in 25 minutes 0 seconds."
    );
    assert!(world.discord.channel_id(LEADERBOARD_CHANNEL).is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_finish_limit_skips_the_boundary_without_touching_the_board() {
    // FIN-05, LB-06: the sixth config field is an exclusive finish limit.
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\ne2e_runner:1/1/1/1/1/9\n```")
            .channel(LEADERBOARD_CHANNEL),
    )
    .await;
    let before = board_requests(&world);
    world.paceman.send(&completion(540_000));
    world.wait_for_log(PRIVATE_LIMIT, 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert!(world.discord.messages(LEADERBOARD_CHANNEL).is_empty());
    assert_eq!(board_requests(&world), before);

    world.paceman.send(&completion(539_999));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.wait_for_log(UPDATED, 1).await;
    assert_eq!(
        world.discord.messages(LEADERBOARD_CHANNEL)[0]["content"],
        format!("{BOARD}`8:59`\t\te2eˍrunner")
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn public_offline_finish_is_not_posted() {
    // FIN-06: eligibility is checked before the finish's sub-ten limit.
    let world = World::start(GuildSpec::public()).await;
    world.paceman.send(&completion(500_000));
    world.wait_for_log("is not live", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn finish_gallery_describes_the_finish_without_inventory() {
    // FIN-07: even though the feed includes pearls, finishes have no items.
    let world = World::start(GuildSpec::public()).await;
    world.paceman.send(&live(completion(500_000), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    let parts = message["components"].as_array().unwrap();
    assert_eq!(parts.len(), 2, "a gallery and section, without ping text");
    assert_eq!(parts[0]["type"], 12);
    assert_eq!(parts[0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        parts[0]["items"][0]["description"],
        "e2e_runner. Finish in 8 minutes 20 seconds."
    );
    assert_eq!(
        parts[0]["items"][0]["media"]["url"],
        "attachment://pace.png"
    );
    assert_eq!(parts[1]["type"], 9);
    assert_eq!(parts[1]["accessory"]["label"], "Watch Live");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn finish_uses_an_embed_when_attachments_are_denied() {
    // FIN-08: the live path avoids the separate offline-author URL bug.
    let world = World::start(GuildSpec::public().without_attach_files()).await;
    world.paceman.send(&live(completion(500_000), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(message["content"], "");
    assert_eq!(message["mention_roles"], json!([]));
    assert!(world
        .discord
        .uploads(message["id"].as_str().unwrap())
        .is_empty());
    let fields = message["embeds"][0]["fields"].as_array().unwrap();
    assert_eq!(
        fields[0]["name"],
        "<:credits:1306295962578321471>  8:20 - Finish"
    );
    let items = fields.iter().find(|f| f["name"] == "Items").unwrap();
    assert_eq!(
        items["value"],
        " <:blazerod:1306297336070406196> 0 <:pearl:1306295843766403133> 0"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG FIN-09: u8 minutes wrap a 256:30 public finish into sub-ten eligibility"]
async fn long_public_finish_is_not_a_sub_ten_finish() {
    let world = World::start(GuildSpec::public()).await;
    world
        .paceman
        .send(&live(completion(15_390_000), "e2e_runner"));
    world.wait_for_log(PUBLIC_LIMIT, 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG FIN-09: unspecified private finish limit overflows minutes + 1 at 255:00"]
async fn private_finish_at_255_minutes_keeps_the_listener_alive() {
    let world = World::start(private()).await;
    world.paceman.send(&completion(15_300_000));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.paceman.send(&completion(500_000));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(world.paceman.client_count(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn first_finish_creates_the_leaderboard() {
    // LB-01.
    let world = World::start(private().channel(LEADERBOARD_CHANNEL)).await;
    world.paceman.send(&completion(500_000));
    world.wait_for_log(UPDATED, 1).await;
    let messages = world.discord.messages(LEADERBOARD_CHANNEL);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["author"]["id"], crate::harness::discord::BOT_ID);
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
async fn leaderboard_replaces_a_personal_best_but_keeps_it_after_a_slower_finish() {
    // LB-03: both finishes edit the same board; the second must not regress it.
    let world = World::start(private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`9:00`\t\te2eˍrunner"),
    ))
    .await;
    let id = world.discord.messages(LEADERBOARD_CHANNEL)[0]["id"].clone();
    for (i, igt) in [500_000, 530_000].into_iter().enumerate() {
        world.paceman.send(&completion(igt));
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
async fn public_guild_never_updates_its_leaderboard_channel() {
    // LB-04: having the channel does not make the guild private.
    let world = World::start(GuildSpec::public().channel(LEADERBOARD_CHANNEL)).await;
    let before = board_requests(&world);
    world.paceman.send(&live(completion(500_000), "e2e_runner"));
    world.wait_for_log(NO_BOARD, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    assert!(world.discord.messages(LEADERBOARD_CHANNEL).is_empty());
    assert_eq!(board_requests(&world), before);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_leaderboard_logs_an_error_without_losing_finishes() {
    // LB-07: a line without a tab pair is recoverable, unlike numeric panics.
    let world = World::start(private().message(LEADERBOARD_CHANNEL, BOT_NAME, "hello")).await;
    for count in 1..=2 {
        world.paceman.send(&completion(500_000));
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
    let world = World::start(private().roles(&["*SS2:0"]).message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`{time}`\t\tx"),
    ))
    .await;
    world.paceman.send(&completion(500_000));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.wait_for_log("failed to update leaderboard", 1).await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(world.paceman.client_count(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG LB-08: non-numeric leaderboard time panics in parse::<u8>().unwrap()"]
async fn non_numeric_leaderboard_time_does_not_kill_the_feed() {
    invalid_board_time_is_recoverable("ab").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG LB-08: leaderboard minutes above 255 panic in parse::<u8>().unwrap()"]
async fn oversized_leaderboard_time_does_not_kill_the_feed() {
    invalid_board_time_is_recoverable("300:00").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG LB-10: only the newest 100 messages are searched, so the real board is missed"]
async fn leaderboard_before_the_latest_hundred_messages_is_updated() {
    let mut guild = private().message(
        LEADERBOARD_CHANNEL,
        BOT_NAME,
        &format!("{BOARD}`9:00`\t\talice"),
    );
    for _ in 0..100 {
        guild = guild.message(LEADERBOARD_CHANNEL, BOT_NAME, "unrelated later message");
    }
    let world = World::start(guild).await;
    world.paceman.send(&completion(500_000));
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
async fn failed_finish_send_does_not_update_the_leaderboard() {
    // LB-11: posting the finish must succeed before any leaderboard request.
    let world = World::start(private().channel(LEADERBOARD_CHANNEL)).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.fail(Fault::new(
        "POST",
        &format!("/channels/{channel}/messages"),
        403,
        50013,
    ));
    let before = board_requests(&world);
    world.paceman.send(&completion(500_000));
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
