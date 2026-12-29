//! Paces from the ActiveRunsService feed becoming Discord messages.

use std::time::Duration;

use serde_json::Value;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, from_tracker, live, World, CONFIG_LOADED,
};

const V2: u64 = 1 << 15;
/// The runner in every fixture; the bot shows `_` as `ˍ`.
const SHOWN_NAME: &str = "e2eˍrunner";

/// Enter Fortress at 0:20 with 10 crafted pearls, as the tracker sends it.
fn fortress() -> Value {
    from_tracker(fixture("1.15.2/02-fortress.json"))
}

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
    // Enter Fortress at 0:20 beats 1:00 and 0:30 but not 0:20 itself, and
    // *115B1:0 is another split.
    let world =
        World::start(GuildSpec::public().roles(&["*115F1:0", "*115F0:3", "*115F0:2", "*115B1:0"]))
            .await;
    world.paceman.send(&live(fortress(), "e2e_runner"));

    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        sorted(strings(&ping["mention_roles"])),
        sorted(role_ids(&world, &["*115F1:0", "*115F0:3"])),
        "pinged roles"
    );
    let content = ping["content"].as_str().unwrap();
    assert!(
        content.starts_with(&format!("🔴 0:20 - Enter Fortress {SHOWN_NAME}\n-# ")),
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

    // After the ping, the bot drops the native content and shows the card.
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
async fn each_split_pings_only_its_own_roles() {
    let world =
        World::start(GuildSpec::public().roles(&["*115B1:0", "*115E1:0", "*115F1:0"])).await;
    // rsg.first_portal at 0:30 is Blind; rsg.enter_stronghold at 0:40 after a
    // first portal is Eye Spy.
    for (n, (file, split, role)) in [
        ("1.15.2/03-nether_exit.json", "First Portal", "*115B1:0"),
        ("1.15.2/04-stronghold.json", "Enter Stronghold", "*115E1:0"),
    ]
    .into_iter()
    .enumerate()
    {
        world
            .paceman
            .send(&live(from_tracker(fixture(file)), "e2e_runner"));
        let ping = world.wait_for_message(PACE_CHANNEL, n + 1).await;
        assert!(
            ping["content"].as_str().unwrap().contains(split),
            "{split}: {}",
            ping["content"]
        );
        assert_eq!(strings(&ping["mention_roles"]), role_ids(&world, &[role]));
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn split_without_crafted_pearls_is_not_pinged() {
    let world = World::start(GuildSpec::public().roles(&["*115EE1:0", "*115E1:0"])).await;
    // Enter End at 0:50 carries no itemData, so no 10 crafted pearls.
    world
        .paceman
        .send(&live(fixture("1.15.2/05-end.json"), "e2e_runner"));
    // The feed is read in order, so once the next pace is posted the first
    // one has been handled.
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/04-stronghold.json")),
        "e2e_runner",
    ));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(ping["content"]
        .as_str()
        .unwrap()
        .contains("Enter Stronghold"));
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_runner_is_not_posted_in_a_public_guild() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    world.paceman.send(&fortress());
    world.wait_for_log("is not live", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn without_attach_files_the_pace_is_an_embed() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F1:0"])
            .without_attach_files(),
    )
    .await;
    world.paceman.send(&live(fortress(), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(world
        .discord
        .uploads(message["id"].as_str().unwrap())
        .is_empty());
    let embed = &message["embeds"][0];
    assert_eq!(embed["author"]["name"], SHOWN_NAME);
    let splits = embed["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "Splits")
        .expect("Splits field");
    assert_eq!(
        splits["value"],
        "[Link](https://paceman.gg/stats/run/test-id)"
    );
    assert_eq!(
        strings(&message["mention_roles"]),
        role_ids(&world, &["*115F1:0"])
    );

    // The cleanup edit drops the summary line and keeps the embed.
    let log = || world.report();
    let edited = eventually("the cleanup edit", Duration::from_secs(15), &log, || {
        let m = world.discord.messages(PACE_CHANNEL).pop();
        async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
    })
    .await;
    let role = world.discord.role_id("*115F1:0").unwrap();
    assert_eq!(edited["content"], format!("-# <@&{role}>"));
    assert_eq!(edited["embeds"][0]["author"]["name"], SHOWN_NAME);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guild_posts_offline_paces_of_listed_runners() {
    // e2e_runner's PB roles ping under 10 minutes on every split.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F1:0", "*115FPB", "*115BPB"])
            .runner_names("```\ne2e_runner : 10/10/10/10/10\n```"),
    )
    .await;
    world.paceman.send(&fortress());
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        sorted(strings(&ping["mention_roles"])),
        sorted(role_ids(&world, &["*115F1:0", "*115FPB"]))
    );
    assert!(ping["content"].as_str().unwrap().starts_with("⚪ 0:20"));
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
async fn sub_fifteen_finish_is_sent_as_a_final_card() {
    // Finishes never ping, even when the guild has pace roles.
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    // rsg.credits at 1:00; public guilds get finishes under 15 minutes.
    world
        .paceman
        .send(&live(fixture("1.15.2/06-completion.json"), "e2e_runner"));
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_ne!(message["flags"].as_u64().unwrap() & V2, 0);
    assert_eq!(message["content"], "");
    assert!(message["mention_roles"].as_array().unwrap().is_empty());
    assert_eq!(
        world.discord.uploads(message["id"].as_str().unwrap()).len(),
        1
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn feed_noise_and_restarts_do_not_stop_paces() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    let pace = live(fortress(), "e2e_runner");

    // What ActiveRunsService sends a client it refuses: not a pace.
    world.paceman.send_raw("Connection refused.");
    world.paceman.send(&pace);
    world.wait_for_message(PACE_CHANNEL, 1).await;

    // An ActiveRunsService restart drops the socket; the bot reconnects.
    world.paceman.disconnect_all();
    let log = || world.report();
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
    world.paceman.send(&pace);
    world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(world.paceman.refused_connections(), 0);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn gateway_reconnect_keeps_one_feed_listener() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    world.discord.drop_gateway();
    // The bot identifies again, gets a second READY and loads the guild again.
    world.wait_for_log("listener already running", 1).await;
    world.wait_for_log(CONFIG_LOADED, 2).await;

    world.paceman.send(&live(fortress(), "e2e_runner"));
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
    let world = World::start(GuildSpec::public().roles(&["*115F1:0", "*115B1:0"])).await;
    // A real 1.16.1 Enter Fortress, and the 1.15.2 one relabeled as 1.16.1,
    // which this bot would otherwise ping.
    world
        .paceman
        .send(&live(fixture("1.16.1/03-fortress.json"), "e2e_runner"));
    let mut relabeled = live(fortress(), "e2e_runner");
    relabeled["gameVersion"] = "1.16.1".into();
    world.paceman.send(&relabeled);
    // The feed is read in order: once this pace is posted, both were handled.
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/03-nether_exit.json")),
        "e2e_runner",
    ));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(
        ping["content"].as_str().unwrap().contains("First Portal"),
        "{}",
        ping["content"]
    );
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}
