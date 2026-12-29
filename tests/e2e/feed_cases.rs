//! Dispatcher eligibility and split classification for the main (1.16.1) feed.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{discord::GuildSpec, eventually, fixture, live, World};

const PACE: &str = "pacemanbot";
const ROLES: &[&str] = &["*FS20:0", "*SS20:0", "*B20:0", "*E20:0", "*EE20:0"];

async fn classification_world() -> World {
    World::start(GuildSpec::public().roles(ROLES).without_attach_files()).await
}

async fn assert_split(
    world: &World,
    pace: Value,
    n: usize,
    role: &str,
    description: &str,
) -> Value {
    world.paceman.send(&live(pace, "e2e_runner"));
    let message = world.wait_for_message(PACE, n).await;
    assert_eq!(
        message["mention_roles"],
        json!([world.discord.role_id(role).unwrap()]),
        "only the classified split's role should ping: {message}"
    );
    let heading = message["embeds"][0]["fields"][0]["name"]
        .as_str()
        .expect("split heading");
    assert!(heading.ends_with(description), "{heading:?}");
    message
}

fn remove_event(pace: &mut Value, list: &str, event: &str) {
    pace[list]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["eventId"] != event);
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_02_null_version_is_accepted_without_admitting_other_versions() {
    let world = classification_world().await;
    // Unlike pace.rs's 1.15.2 fixture check, exercise the same recognized
    // split under other version labels, then null on the same connection.
    for (n, version) in ["1.7.10", "1.16", "1.16.2"].iter().enumerate() {
        let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
        pace["gameVersion"] = json!(version);
        world.paceman.send(&pace);
        world.wait_for_log("not of 1.16.1", n + 1).await;
        assert!(world.discord.messages(PACE).is_empty());
    }
    let mut pace = fixture("1.16.1/02-bastion.json");
    pace["gameVersion"] = Value::Null;
    assert_split(&world, pace, 1, "*SS20:0", "Enter Bastion").await;
    assert_eq!(world.discord.messages(PACE).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_03_empty_events_are_reported_and_the_next_pace_works() {
    let world = classification_world().await;
    let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
    pace["eventList"] = json!([]);
    world.paceman.send(&pace);
    world
        .wait_for_log("failed to get last event from events list of size: 0", 1)
        .await;
    assert!(world.discord.messages(PACE).is_empty());
    assert_split(
        &world,
        fixture("1.16.1/02-bastion.json"),
        1,
        "*SS20:0",
        "Enter Bastion",
    )
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_07_listed_live_runner_has_live_indicator_and_watch_button() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("e2e_runner:10/10/10/10/10"),
    )
    .await;
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "listed_stream"));
    let ping = world.wait_for_message(PACE, 1).await;
    assert!(ping["content"].as_str().unwrap().starts_with('🔴'));
    assert_eq!(
        ping["mention_roles"],
        json!([world.discord.role_id("*SS2:0").unwrap()])
    );
    let log = || world.report();
    let card = eventually("live card button", Duration::from_secs(15), &log, || {
        let card = world.discord.messages(PACE).first().cloned();
        async move { card.filter(|m| m["components"].to_string().contains("Watch Live")) }
    })
    .await;
    assert!(card["components"]
        .to_string()
        .contains("https://twitch.tv/listed_stream"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_08_private_guild_rejects_unlisted_live_and_offline_runners() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("someone_else:10/10/10/10/10"),
    )
    .await;
    let offline = fixture("1.16.1/02-bastion.json");
    for (n, pace) in [offline.clone(), live(offline, "e2e_runner")]
        .iter()
        .enumerate()
    {
        world.paceman.send(pace);
        world
            .wait_for_log("is not in the runners channel", n + 1)
            .await;
        assert!(world.discord.messages(PACE).is_empty());
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_09_private_guild_matches_uuid_independently_of_nickname() {
    let pace = fixture("1.16.1/02-bastion.json");
    let config = format!("{}:10/10/10/10/10", pace["user"]["uuid"].as_str().unwrap());
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"]).runner_names(&config)).await;
    world.paceman.send(&pace);
    let message = world.wait_for_message(PACE, 1).await;
    assert!(message["content"].as_str().unwrap().starts_with('⚪'));
    assert_eq!(
        message["mention_roles"],
        json!([world.discord.role_id("*SS2:0").unwrap()])
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_10_known_non_pace_last_events_do_not_replay_earlier_splits() {
    let world = classification_world().await;
    for (event, logged) in [
        ("rsg.enter_nether", "RsgEnterNether"),
        ("rsg.second_portal", "RsgSecondPortal"),
        ("rsg.kill_dragon", "RsgKillDragon"),
    ] {
        let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
        pace["eventList"].as_array_mut().unwrap().push(json!({
            "eventId": event, "igt": 30000, "rta": 30000
        }));
        world.paceman.send(&pace);
        world
            .wait_for_log(
                &format!("Unknown event type: {logged}. Skipping all guilds."),
                1,
            )
            .await;
        assert!(world.discord.messages(PACE).is_empty());
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_11_cheated_and_hidden_flags_currently_do_not_filter_paces() {
    // Characterize the documented unused fields, not a claim that accepting
    // cheated/hidden runs is the desired product policy.
    let world = classification_world().await;
    for (n, (cheated, hidden)) in [(true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        let mut pace = fixture("1.16.1/02-bastion.json");
        pace["isCheated"] = json!(cheated);
        pace["isHidden"] = json!(hidden);
        assert_split(&world, pace, n + 1, "*SS20:0", "Enter Bastion").await;
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_12_unknown_context_events_or_items_drop_only_their_payload() {
    let world = classification_world().await;
    for (n, unknown_item) in [false, true].into_iter().enumerate() {
        let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
        if unknown_item {
            pace["itemData"]["estimatedCounts"]["minecraft:gold_ingot"] = json!(1);
        } else {
            pace["contextEventList"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "eventId": "rsg.new_thing", "igt": 20000, "rta": 20000
                }));
        }
        world.paceman.send(&pace);
        world
            .wait_for_log("Websocket get next error: unknown variant", n + 1)
            .await;
        assert_eq!(world.discord.messages(PACE).len(), n);
        assert_split(
            &world,
            fixture("1.16.1/02-bastion.json"),
            n + 1,
            "*SS20:0",
            "Enter Bastion",
        )
        .await;
    }
    assert_eq!(world.discord.messages(PACE).len(), 2);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn dsp_13_missing_world_id_does_not_stop_the_next_payload() {
    let world = classification_world().await;
    let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
    pace.as_object_mut().unwrap().remove("worldId");
    world.paceman.send(&pace);
    world
        .wait_for_log("Websocket get next error: missing field `worldId`", 1)
        .await;
    assert!(world.discord.messages(PACE).is_empty());
    assert_split(
        &world,
        fixture("1.16.1/02-bastion.json"),
        1,
        "*SS20:0",
        "Enter Bastion",
    )
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cls_01_03_bastion_is_first_without_both_fortress_and_rod() {
    let world = classification_world().await;
    let mut bastion_first = fixture("1.16.1/02-bastion.json");
    remove_event(&mut bastion_first, "eventList", "rsg.enter_fortress");
    bastion_first["contextEventList"] = json!([]);
    assert_split(&world, bastion_first, 1, "*FS20:0", "Enter Bastion").await;
    let mut no_rod = fixture("1.16.1/02-bastion.json");
    no_rod["contextEventList"] = json!([]);
    assert_split(&world, no_rod, 2, "*FS20:0", "Enter Bastion").await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cls_04_05_06_fortress_requires_bastion_and_two_context_hits_for_second() {
    let world = classification_world().await;
    let two_hits = json!([
        {"eventId": "rsg.obtain_obsidian", "igt": 20001, "rta": 20001},
        {"eventId": "rsg.loot_bastion", "igt": 20002, "rta": 20002}
    ]);
    let mut first = fixture("1.16.1/03-fortress.json");
    remove_event(&mut first, "eventList", "rsg.enter_bastion");
    // Two context hits alone must not make fortress the second structure.
    first["contextEventList"] = two_hits.clone();
    assert_split(&world, first, 1, "*FS20:0", "Enter Fortress").await;
    let mut second = fixture("1.16.1/03-fortress.json");
    second["contextEventList"] = two_hits;
    assert_split(&world, second, 2, "*SS20:0", "Enter Fortress").await;
    assert_split(
        &world,
        fixture("1.16.1/03-fortress.json"),
        3,
        "*FS20:0",
        "Enter Fortress",
    )
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cls_07_08_blind_is_bastionless_only_without_bastion_history() {
    let world = classification_world().await;
    for (n, bastionless) in [false, true].into_iter().enumerate() {
        let mut pace = fixture("1.16.1/04-blind.json");
        if bastionless {
            remove_event(&mut pace, "eventList", "rsg.enter_bastion");
        }
        let message = assert_split(&world, pace, n + 1, "*B20:0", "First Portal").await;
        let field = message["embeds"][0]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["name"] == "Bastionless");
        assert_eq!(field.is_some(), bastionless);
        if let Some(field) = field {
            assert_eq!(field["value"], "Yes");
        }
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cls_07_08_card_alt_text_distinguishes_modern_and_bastionless_blinds() {
    let world = World::start(GuildSpec::public().roles(ROLES)).await;
    for (n, bastionless) in [false, true].into_iter().enumerate() {
        let mut pace = fixture("1.16.1/04-blind.json");
        if bastionless {
            remove_event(&mut pace, "eventList", "rsg.enter_bastion");
        }
        world.paceman.send(&live(pace, "e2e_runner"));
        let message = world.wait_for_message(PACE, n + 1).await;
        assert_eq!(
            message["mention_roles"],
            json!([world.discord.role_id("*B20:0").unwrap()])
        );
    }
    let log = || world.report();
    let descriptions = eventually(
        "both blind card descriptions",
        Duration::from_secs(15),
        &log,
        || {
            let descriptions: Vec<String> = world
                .discord
                .messages(PACE)
                .iter()
                .flat_map(|message| message["components"].as_array().into_iter().flatten())
                .filter(|component| component["type"] == 12)
                .map(|gallery| {
                    gallery["items"][0]["description"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect();
            async move { (descriptions.len() == 2).then_some(descriptions) }
        },
    )
    .await;
    assert!(!descriptions[0].contains("Bastionless"));
    assert!(descriptions[1].contains(" Bastionless."));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cls_09_stronghold_and_end_use_distinct_eye_spy_and_end_enter_roles() {
    let world = classification_world().await;
    assert_split(
        &world,
        fixture("1.16.1/05-stronghold.json"),
        1,
        "*E20:0",
        "Enter Stronghold",
    )
    .await;
    assert_split(
        &world,
        fixture("1.16.1/06-end.json"),
        2,
        "*EE20:0",
        "Enter End",
    )
    .await;
    world.assert_discord_contract();
}
