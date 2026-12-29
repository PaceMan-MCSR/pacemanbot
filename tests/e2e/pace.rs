//! Paces from the ActiveRunsService feed becoming Discord messages.

use std::time::Duration;

use serde_json::Value;

use crate::common::{edited, live_pace, ms, END};
use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, live, World, CONFIG_LOADED,
};

const V2: u64 = 1 << 15;
/// The runner in every fixture; the bot shows `_` as `ˍ`.
const SHOWN_NAME: &str = "e2eˍrunner";

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn role_ids(world: &World, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|n| world.discord.role_id(n).unwrap())
        .collect()
}

/// Every component in a Components V2 tree, depth first.
fn components(value: &Value) -> Vec<Value> {
    let mut out = vec![];
    for c in value.as_array().into_iter().flatten() {
        out.push(c.clone());
        out.extend(components(&c["components"]));
        if c.get("accessory").is_some() {
            out.extend(components(&Value::Array(vec![c["accessory"].clone()])));
        }
    }
    out
}

/// The card once the bot's cleanup edit has turned it into Components V2.
async fn final_card(world: &World, n: usize) -> Value {
    let log = || world.report();
    eventually(
        "the bot to edit the pace message into its final card",
        Duration::from_secs(15),
        &log,
        || {
            let m = world.discord.messages(PACE_CHANNEL).get(n - 1).cloned();
            async move { m.filter(|m| m["flags"].as_u64().unwrap() & V2 != 0) }
        },
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn live_split_pings_the_roles_it_beats_then_becomes_a_card() {
    // Tower start at 0:10. A role pings when the split is strictly under its
    // time, and the digit after the colon is tens of seconds: *17T0:2 (0:20)
    // and *17T1:0 (1:00) ping, *17T0:1 (0:10) does not, and *17EE1:0 is
    // another split.
    let world =
        World::start(GuildSpec::public().roles(&["*17T0:1", "*17T0:2", "*17T1:0", "*17EE1:0"]))
            .await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));

    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    let pinged = role_ids(&world, &["*17T0:2", "*17T1:0"]);
    assert_eq!(
        sorted(strings(&ping["mention_roles"])),
        sorted(pinged.clone()),
        "pinged roles"
    );
    let content = ping["content"].as_str().unwrap();
    assert!(
        content.starts_with(&format!("🔴 0:10 - Tower Start {SHOWN_NAME}\n-# ")),
        "the ping names the split time and runner for mobile notifications: {content:?}"
    );
    let uploads = world.discord.uploads(ping["id"].as_str().unwrap());
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].filename, "pace.png");
    let card = image::load_from_memory(&uploads[0].bytes).expect("the card is a PNG");
    assert!(
        card.width() > card.height(),
        "a wide card, got {}x{}",
        card.width(),
        card.height()
    );

    // After the ping, the bot drops the native content and the summary line,
    // and shows the card. Only runner-specific (+) role mentions are removed.
    let card = final_card(&world, 1).await;
    assert_eq!(card["content"], "");
    let kept: Vec<&Value> = card["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["filename"])
        .collect();
    assert_eq!(kept, ["pace.png"], "the edit keeps the uploaded card");
    let parts = components(&card["components"]);
    let text = parts
        .iter()
        .find(|c| c["type"] == 10)
        .expect("text display")["content"]
        .as_str()
        .unwrap();
    assert!(text.starts_with("-# "), "{text:?}");
    for id in &pinged {
        assert!(text.contains(&format!("<@&{id}>")), "{text:?}");
    }
    let gallery = parts
        .iter()
        .find(|c| c["type"] == 12)
        .expect("media gallery");
    assert_eq!(gallery["items"][0]["media"]["url"], "attachment://pace.png");
    let button = parts.iter().find(|c| c["type"] == 2).expect("button");
    assert_eq!(button["url"], "https://twitch.tv/e2e_runner");
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_runner_is_not_posted_in_a_public_guild() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    world.wait_for_log("is not live", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn without_attach_files_the_pace_is_an_embed() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17EE1:0"])
            .without_attach_files(),
    )
    .await;
    // End enter at 0:20.
    world
        .paceman
        .send(&live(fixture("1.7.10/02-end.json"), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(world
        .discord
        .uploads(message["id"].as_str().unwrap())
        .is_empty());
    let embed = &message["embeds"][0];
    assert_eq!(embed["author"]["name"], SHOWN_NAME);
    let names: Vec<&str> = embed["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "<:end:1322180424742600786>  0:20 - Enter End",
            "<:twitch:1322180525083066369> https://twitch.tv/e2e_runner",
            "Stats",
            "Time",
        ]
    );
    assert_eq!(
        strings(&message["mention_roles"]),
        role_ids(&world, &["*17EE1:0"])
    );

    // The cleanup edit drops the summary line and keeps the embed.
    let log = || world.report();
    let edited = eventually("the cleanup edit", Duration::from_secs(15), &log, || {
        let m = world.discord.messages(PACE_CHANNEL).pop();
        async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
    })
    .await;
    let role = world.discord.role_id("*17EE1:0").unwrap();
    assert_eq!(edited["content"], format!("-# <@&{role}>"));
    assert_eq!(edited["embeds"][0]["author"]["name"], SHOWN_NAME);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guild_posts_offline_paces_of_listed_runners() {
    // The runner's PBs are 10 minutes for both splits: *17TPB pings for a
    // 0:10 tower start, *17EEPB is another split.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0", "*17TPB", "*17EEPB"])
            .runner_names("```\ne2e_runner : 10/10\n```"),
    )
    .await;
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        sorted(strings(&ping["mention_roles"])),
        sorted(role_ids(&world, &["*17T1:0", "*17TPB"]))
    );
    assert!(ping["content"]
        .as_str()
        .unwrap()
        .starts_with(&format!("⚪ 0:10 - Tower Start {SHOWN_NAME}\n")));
    let card = final_card(&world, 1).await;
    let button = components(&card["components"])
        .into_iter()
        .find(|c| c["type"] == 2)
        .expect("button");
    assert_eq!(button["label"], "Offline");
    assert_eq!(button["disabled"], true);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sub_twenty_finish_is_sent_as_a_final_card() {
    // Finishes never ping, even when the guild has pace roles.
    let world = World::start(GuildSpec::public().roles(&["*17EE9:0"])).await;
    // rsg.credits at 0:30.
    world
        .paceman
        .send(&live(fixture("1.7.10/03-completion.json"), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_ne!(message["flags"].as_u64().unwrap() & V2, 0);
    assert_eq!(message["content"], "");
    assert!(message["mention_roles"].as_array().unwrap().is_empty());
    assert_eq!(
        world.discord.uploads(message["id"].as_str().unwrap()).len(),
        1
    );
    // A later pace gets its cleanup edit; the finish is never edited.
    world.paceman.send(&live_pace(END, ms(0, 20), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    edited(&world, 2).await;
    assert!(world.discord.messages(PACE_CHANNEL)[0]["edited_timestamp"].is_null());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn feed_noise_and_restarts_do_not_stop_paces() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    let pace = live(fixture("1.7.10/01-tower_start.json"), "e2e_runner");

    // What ActiveRunsService sends a client it refuses: not a pace.
    world.paceman.send_raw("Connection refused.");
    world
        .wait_for_log("[ERROR] Websocket get next error", 1)
        .await;
    world.paceman.send(&pace);
    world.wait_for_message(PACE_CHANNEL, 1).await;

    // An ActiveRunsService restart drops the socket; the bot reconnects after
    // about five seconds.
    world.paceman.disconnect_all();
    let log = || world.report();
    world
        .wait_for_log(
            "[ERROR] Websocket get next error: websocket closed unexpectedly.",
            1,
        )
        .await;
    eventually(
        "the bot to rejoin the feed",
        Duration::from_secs(20),
        &log,
        || {
            let back = world.paceman.client_count() == 1;
            async move { back.then_some(()) }
        },
    )
    .await;
    let attempts = world.paceman.requests_to("/ws");
    assert_eq!(attempts.len(), 2, "one connection, then one reconnect");
    let gap = attempts[1].at - attempts[0].at;
    assert!(
        gap >= Duration::from_millis(4900),
        "reconnected after {gap:?}"
    );
    world.paceman.send(&pace);
    world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(world.paceman.refused_connections(), 0);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn gateway_reconnect_keeps_one_feed_listener() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    world.discord.drop_gateway();
    // The bot identifies again, gets a second READY and loads the guild again.
    world.wait_for_log("listener already running", 1).await;
    world.wait_for_log(CONFIG_LOADED, 2).await;

    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(world.paceman.client_count(), 1, "feed connections");
    assert_eq!(
        world.discord.messages(PACE_CHANNEL).len(),
        1,
        "one ping per split"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn other_game_versions_are_ignored() {
    // A 1.16.1 end enter at 1:00 would ping *17EE2:0 if the bot read it.
    let world = World::start(GuildSpec::public().roles(&["*17EE2:0"])).await;
    world
        .paceman
        .send(&live(fixture("1.16.1/06-end.json"), "e2e_runner"));
    // The bot drops other versions silently, and handles the feed in order:
    // once the 1.7.10 pace is posted, the 1.16.1 one has been handled.
    world
        .paceman
        .send(&live(fixture("1.7.10/02-end.json"), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(
        message["content"]
            .as_str()
            .unwrap()
            .starts_with("🔴 0:20 - Enter End"),
        "{message}"
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    assert_eq!(
        world.log_count("Websocket get next error"),
        0,
        "the 1.16.1 payload parsed"
    );
    world.assert_discord_contract();
}
