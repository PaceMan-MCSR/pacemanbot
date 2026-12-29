//! Feed payloads the bot cannot use, and how each guild type routes a pace.

use serde_json::json;

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL},
        fixture, World,
    },
};

#[tokio::test(flavor = "multi_thread")]
async fn unusable_feed_payloads_are_dropped_and_the_feed_continues() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    let parse_errors = || world.log_count("Websocket get next error");

    // O4: an event the bot cannot model, and a payload missing a field.
    let mut unknown = live_pace(TOWER, ms(0, 10), "runner");
    unknown["eventList"][0]["eventId"] = json!("rsg.new_thing");
    world.paceman.send(&unknown);
    let mut no_nickname = live_pace(TOWER, ms(0, 10), "runner");
    no_nickname.as_object_mut().unwrap().remove("nickname");
    world.paceman.send(&no_nickname);
    // O5: no gameVersion is dropped silently, like another version.
    let mut no_version = live_pace(TOWER, ms(0, 10), "runner");
    no_version.as_object_mut().unwrap().remove("gameVersion");
    world.paceman.send(&no_version);
    // P6: a 1.7.10 event that is neither a pace nor a finish.
    world
        .paceman
        .send(&live_pace("rsg.enter_nether", ms(0, 10), "runner"));
    // O8: no events at all.
    flush_feed(&world).await;

    world
        .wait_for_log(
            "Websocket get next error: unknown variant `rsg.new_thing`",
            1,
        )
        .await;
    world
        .wait_for_log("Websocket get next error: missing field `nickname`", 1)
        .await;
    assert_eq!(parse_errors(), 2, "O5: no parse error without gameVersion");
    world
        .wait_for_log(
            "[WARN] Unknown event type: RsgEnterNether. Skipping all guilds.",
            1,
        )
        .await;
    world
        .wait_for_log(
            "[ERROR] Failed to dispatch pace due to: failed to get last event from events list of size: 0",
            1,
        )
        .await;
    assert_posts(&world, 0, "none of them is posted");

    // The same connection still delivers paces.
    world.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T1:0"]));
    assert_eq!(world.log_count("websocket closed unexpectedly"), 0);
    assert_eq!(world.paceman.client_count(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guild_posts_live_paces_of_listed_runners() {
    // D4: listed as "E2E_Runner", the feed says "e2e_runner".
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0"])
            .runner_names("```\nE2E_Runner : 10/10\n```"),
    )
    .await;
    // P4: live, so the red dot and a Watch Live button.
    world.paceman.send(&crate::harness::live(
        fixture("1.7.10/01-tower_start.json"),
        "e2e_tv",
    ));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        ping["content"],
        format!(
            "🔴 0:10 - Tower Start e2eˍrunner\n-# {}",
            mention(&world, "*17T1:0")
        )
    );
    let card = final_card(&world, 1).await;
    let button = components(&card["components"])
        .into_iter()
        .find(|c| c["type"] == 2)
        .expect("button");
    assert_eq!(button["label"], "Watch Live");
    assert_eq!(button["url"], "https://twitch.tv/e2e_tv");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn binary_pace_frames_are_read_and_control_frames_are_logged() {
    // O7: a binary frame holding a pace's JSON is dispatched. An empty ping is
    // a frame the bot cannot read: it is logged and the connection stays.
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    world.paceman.send_ping();
    world
        .wait_for_log("[ERROR] Websocket get next error", 1)
        .await;
    world
        .paceman
        .send_binary(&live_pace(TOWER, ms(0, 10), "runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T1:0"]));
    assert_eq!(
        world.paceman.client_count(),
        1,
        "the connection stayed open"
    );
    assert_eq!(world.paceman.requests_to("/ws").len(), 1, "no reconnect");
    world.assert_discord_contract();
}
