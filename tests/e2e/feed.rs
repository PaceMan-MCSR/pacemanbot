//! Feed frames the bot must drop or not ping, and how a pace's last event and
//! crafted pearls pick the split.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    fixture, live, World,
};
use crate::util::{at, next_pace, pace, pinged, role_ids, streamed, SHOWN_NAME};

/// Enter Fortress at 0:20 with 10 crafted pearls, live.
fn fortress() -> Value {
    streamed(pace("02-fortress.json"))
}

/// The pace each case sends after the frames under test. The feed is read in
/// order, so once it is posted the frames before it were handled.
fn marker() -> Value {
    at(fortress(), 10_000)
}

const MARKER: &str = "🔴 0:10 - Enter Fortress";

/// The same pace with this itemData.
fn items(mut pace: Value, item_data: Value) -> Value {
    pace["itemData"] = item_data;
    pace
}

/// A live pace whose events end with `last`, after a first portal.
fn ending_with(last: &str) -> Value {
    let mut pace = fortress();
    pace["eventList"] = json!([
        {"eventId": "rsg.first_portal", "igt": 15000, "rta": 15000},
        {"eventId": last, "igt": 20000, "rta": 20000},
    ]);
    pace
}

#[tokio::test(flavor = "multi_thread")]
async fn frames_and_events_that_must_not_ping_are_skipped() {
    let world =
        World::start(GuildSpec::public().roles(&["*115F1:0", "*115E1:0", "*115EE1:0"])).await;
    let mut posted = 0;

    // Frames the bot cannot read. Each would otherwise ping *115F1:0.
    let mut unknown_event = fortress();
    unknown_event["eventList"].as_array_mut().unwrap().insert(
        0,
        json!({"eventId": "rsg.enter_village", "igt": 1000, "rta": 1000}),
    );
    let mut unknown_context = fortress();
    unknown_context["contextEventList"] =
        json!([{"eventId": "rsg.enter_village", "igt": 1000, "rta": 1000}]);
    let unknown_item = items(
        fortress(),
        json!({"estimatedCounts": {}, "crafted": {"minecraft:ender_pearl": 10, "minecraft:gold_ingot": 1}}),
    );
    let mut no_world_id = fortress();
    no_world_id.as_object_mut().unwrap().remove("worldId");
    let mut no_is_hidden = fortress();
    no_is_hidden.as_object_mut().unwrap().remove("isHidden");
    let unreadable = [
        (
            "K08 unknown eventList id",
            unknown_event,
            "unknown variant `rsg.enter_village`",
        ),
        (
            "K08 unknown contextEventList id",
            unknown_context,
            "unknown variant `rsg.enter_village`",
        ),
        (
            "K08 unknown crafted item",
            unknown_item,
            "unknown variant `minecraft:gold_ingot`",
        ),
        ("K09 no worldId", no_world_id, "missing field `worldId`"),
        ("K09 no isHidden", no_is_hidden, "missing field `isHidden`"),
    ];
    for (case, frame, error) in unreadable {
        let errors = world.log_count(error);
        world.paceman.send(&frame);
        world.paceman.send(&marker());
        posted += 1;
        let message = next_pace(&world, posted, case).await;
        assert!(
            message["content"].as_str().unwrap().starts_with(MARKER),
            "{case}: {}",
            message["content"]
        );
        world.wait_for_log(error, errors + 1).await;
    }
    assert_eq!(
        world.log_count("Websocket get next error: "),
        5,
        "each unreadable frame logs one read error"
    );
    assert_eq!(
        world.paceman.client_count(),
        1,
        "the feed connection is kept"
    );
    assert_eq!(world.paceman.refused_connections(), 0);

    // K10: a pace with no events.
    let mut no_events = fortress();
    no_events["eventList"] = json!([]);
    world.paceman.send(&no_events);
    world.paceman.send(&marker());
    posted += 1;
    next_pace(&world, posted, "K10 empty eventList").await;
    world
        .wait_for_log(
            "[ERROR] Failed to dispatch pace due to: failed to get last event from events list of size: 0",
            1,
        )
        .await;

    // K12: no gameVersion, or null.
    let mut no_version = fortress();
    no_version.as_object_mut().unwrap().remove("gameVersion");
    let mut null_version = fortress();
    null_version["gameVersion"] = Value::Null;
    for (case, frame) in [
        ("K12 no gameVersion", no_version),
        ("K12 null gameVersion", null_version),
    ] {
        world.paceman.send(&frame);
        world.paceman.send(&marker());
        posted += 1;
        let message = next_pace(&world, posted, case).await;
        assert!(
            message["content"].as_str().unwrap().starts_with(MARKER),
            "{case}"
        );
    }

    // L06: Enter End with 10 crafted pearls pings the End Enter roles only.
    world.paceman.send(&items(
        streamed(fixture("1.15.2/05-end.json")),
        json!({"estimatedCounts": {}, "crafted": {"minecraft:ender_pearl": 10}}),
    ));
    posted += 1;
    let end = next_pace(&world, posted, "L06 Enter End").await;
    let role = world.discord.role_id("*115EE1:0").unwrap();
    assert_eq!(
        end["content"],
        format!("🔴 0:50 - Enter End {SHOWN_NAME}\n-# <@&{role}>"),
        "L06"
    );
    assert_eq!(pinged(&end), role_ids(&world, &["*115EE1:0"]), "L06");

    // L07: 9 crafted pearls do not ping; 10 do.
    let pearls = |n: u32| json!({"estimatedCounts": {}, "crafted": {"minecraft:ender_pearl": n}});
    world.paceman.send(&items(fortress(), pearls(9)));
    world.paceman.send(&items(fortress(), pearls(10)));
    posted += 1;
    let ten = next_pace(&world, posted, "L07 9 then 10 pearls").await;
    assert!(
        ten["content"]
            .as_str()
            .unwrap()
            .starts_with("🔴 0:20 - Enter Fortress"),
        "L07: {}",
        ten["content"]
    );
    assert_eq!(pinged(&ten), role_ids(&world, &["*115F1:0"]), "L07");

    // Paces that are recognized but not pinged, with the warning each logs.
    let mut no_portal = streamed(pace("04-stronghold.json"));
    no_portal["eventList"].as_array_mut().unwrap().remove(0);
    let skipped = [
        (
            "L09 crafted null",
            items(fortress(), json!({"estimatedCounts": {}, "crafted": null})),
            "unrecognized event id: RsgEnterFortress.",
        ),
        (
            "L09 no crafted pearls",
            items(
                fortress(),
                json!({"estimatedCounts": {}, "crafted": {"minecraft:obsidian": 3}}),
            ),
            "unrecognized event id: RsgEnterFortress.",
        ),
        (
            "L05 Enter Stronghold without a first portal",
            no_portal,
            "unrecognized event id: RsgEnterStronghold.",
        ),
        (
            "L10 second portal last",
            ending_with("rsg.second_portal"),
            "Unknown event type: RsgSecondPortal. Skipping all guilds.",
        ),
        (
            "L10 kill dragon last",
            ending_with("rsg.kill_dragon"),
            "Unknown event type: RsgKillDragon. Skipping all guilds.",
        ),
        (
            "L10 obtain iron pickaxe last",
            ending_with("rsg.obtain_iron_pickaxe"),
            "Unknown event type: RsgObtainIronPickaxe. Skipping all guilds.",
        ),
        (
            "L11 enter bastion last",
            ending_with("rsg.enter_bastion"),
            "unrecognized event id: RsgEnterBastion.",
        ),
    ];
    for (case, frame, warning) in skipped {
        let warnings = world.log_count(warning);
        world.paceman.send(&frame);
        world.paceman.send(&marker());
        posted += 1;
        let message = next_pace(&world, posted, case).await;
        assert!(
            message["content"].as_str().unwrap().starts_with(MARKER),
            "{case}: {}",
            message["content"]
        );
        world.wait_for_log(warning, warnings + 1).await;
    }
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), posted);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG L01: rsg.enter_nether is an unknown event type, so Enter Nether never pings"]
async fn enter_nether_pings_enter_nether_roles() {
    let world = World::start(GuildSpec::public().roles(&["*115NE1:0", "*115F1:0"])).await;
    // rsg.enter_nether at 0:10 with 10 crafted pearls.
    world.paceman.send(&streamed(pace("01-nether.json")));
    world.paceman.send(&fortress());
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    let role = world.discord.role_id("*115NE1:0").unwrap();
    assert_eq!(
        message["content"],
        format!("🔴 0:10 - Enter Nether {SHOWN_NAME}\n-# <@&{role}>"),
        "the first message should be the Enter Nether ping\n{}",
        world.bot.log()
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG K07: itemData without estimatedCounts is rejected, so the whole pace is dropped"]
async fn item_data_without_estimated_counts_still_pings() {
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    // The fixture as stored: itemData has only `crafted`.
    world
        .paceman
        .send(&live(fixture("1.15.2/02-fortress.json"), "e2e_runner"));
    world.paceman.send(&marker());
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(
        message["content"]
            .as_str()
            .unwrap()
            .starts_with("🔴 0:20 - Enter Fortress"),
        "the first message should be the 0:20 pace without estimatedCounts, got {}\n{}",
        message["content"],
        world.bot.log()
    );
    world.assert_discord_contract();
}
