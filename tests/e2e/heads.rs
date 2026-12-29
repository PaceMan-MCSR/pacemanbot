//! Player heads on pace cards: UserService faults, warm-up and the disk cache.

use std::{io::Cursor, time::Duration};

use serde_json::Value;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually,
    paceman::{card_shows_face, Endpoint, Fault, RUNNER_UUID, TEXTURE},
    World,
};
use crate::util::{pace as tracker_pace, streamed};

const WARMED: &str = "Finished head warm-up for 1 active players";

/// A live fortress pace whose feed texture is `texture`.
fn pace(texture: &str) -> Value {
    let mut pace = streamed(tracker_pace("02-fortress.json"));
    pace["texture"] = texture.into();
    pace
}

/// The card PNG of the nth message (1-based) in #other-versions.
async fn card(world: &World, n: usize) -> Vec<u8> {
    let message = world.wait_for_message(PACE_CHANNEL, n).await;
    world.discord.uploads(message["id"].as_str().unwrap())[0]
        .bytes
        .clone()
}

fn world_with_pace_role() -> GuildSpec {
    GuildSpec::public().roles(&["*115F2:0"])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warmed_face_is_drawn_on_the_card() {
    // A09/O06: start-up warms the live runner's face from UserService.
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    // A09: the 1.15.2 live runs are read first, then the runner's profile.
    let live_runs = world.paceman.requests_to("/api/ars/liveruns");
    assert_eq!(live_runs.len(), 1);
    assert_eq!(live_runs[0].query, "gameVersion=1.15.2&liveOnly=false");
    let profiles = world.paceman.requests_to("/api/us/profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].query, format!("ids={RUNNER_UUID}&live=1"));
    assert!(profiles[0].at > live_runs[0].at, "A09 order");
    world.paceman.send(&pace(TEXTURE));
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_non_square_head_keeps_the_last_good_face() {
    // R01/R05: the feed's new texture downloads a 8x4 PNG, which the bot
    // refuses, so later cards still show the warmed face.
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let mut png = Vec::new();
    image::RgbImage::new(8, 4)
        .write_to(&mut Cursor::new(&mut png), image::ImageOutputFormat::Png)
        .unwrap();
    world
        .paceman
        .set_fault(Endpoint::Heads, Some(Fault::Body("image/png", png)));
    let feed_texture = tracker_pace("02-fortress.json")["texture"]
        .as_str()
        .unwrap()
        .to_owned();
    world.paceman.send(&pace(&feed_texture));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let log = || world.report();
    let wanted = format!("/api/us/heads/{feed_texture}.png");
    eventually(
        "the new head download",
        Duration::from_secs(10),
        &log,
        || {
            let asked = !world.paceman.requests_to(&wanted).is_empty();
            async move { asked.then_some(()) }
        },
    )
    .await;
    world.paceman.send(&pace(&feed_texture));
    let png = card(&world, 2).await;
    assert!(card_shows_face(&png, TEXTURE));
    assert!(!card_shows_face(&png, &feed_texture));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_profile_is_asked_again_after_five_seconds() {
    // A12: UserService has no texture yet; the warm-up retries.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_profile(RUNNER_UUID, None, true))
        .start()
        .await;
    let log = || world.report();
    eventually(
        "the first profile lookup",
        Duration::from_secs(10),
        &log,
        || {
            let asked = !world.paceman.requests_to("/api/us/profiles").is_empty();
            async move { asked.then_some(()) }
        },
    )
    .await;
    world.paceman.set_profile(RUNNER_UUID, Some(TEXTURE), false);
    world.wait_for_log(WARMED, 1).await;
    let lookups = world.paceman.requests_to("/api/us/profiles");
    assert_eq!(lookups.len(), 2);
    let gap = lookups[1].at - lookups[0].at;
    assert!(gap >= Duration::from_millis(4900), "retried after {gap:?}");
    let heads = world
        .paceman
        .requests_to(&format!("/api/us/heads/{TEXTURE}.png"));
    assert_eq!(heads.len(), 1);
    assert!(heads[0].at > lookups[1].at);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_live_runs_skip_the_warm_up_but_not_paces() {
    // A10: failed live runs do not prevent pace dispatch.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_fault(Endpoint::LiveRuns, Some(Fault::Status(500))))
        .start()
        .await;
    world
        .wait_for_log("Could not read live runs for head warm-up", 1)
        .await;
    world
        .paceman
        .send(&streamed(tracker_pace("02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(world.paceman.requests_to("/api/us/profiles").is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_head_service_does_not_delay_paces() {
    // R02: heads take 10 s; the bot gives up after 4 s, and dispatch
    // never waits for either.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| {
            paceman.set_fault(Endpoint::Heads, Some(Fault::Delay(Duration::from_secs(10))))
        })
        .start()
        .await;
    let sent = tokio::time::Instant::now();
    world
        .paceman
        .send(&streamed(tracker_pace("02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let took = sent.elapsed();
    assert!(took < Duration::from_secs(3), "the pace took {took:?}");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cached_faces_survive_a_restart_while_user_service_is_down() {
    // A13/A15: persisted faces survive a restart with UserService unavailable.
    let mut world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let saved = world.bot.head_cache_dir().join("1.15.2/faces-v1.json");
    let log = || world.report();
    // A15: one row per cached face, with the runner's uuid and texture.
    let rows: Value = eventually("the head cache file", Duration::from_secs(10), &log, || {
        let rows = std::fs::read(&saved)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        async move { rows }
    })
    .await;
    assert_eq!(rows[0]["id"], RUNNER_UUID, "A15");
    assert_eq!(rows[0]["texture"], TEXTURE, "A15");
    assert_eq!(
        rows[0]["pixels"].as_array().unwrap().len(),
        8 * 8 * 3,
        "A15"
    );
    for endpoint in [Endpoint::LiveRuns, Endpoint::Profiles, Endpoint::Heads] {
        world.paceman.set_fault(endpoint, Some(Fault::Status(503)));
    }
    let heads = world.paceman.head_requests();
    world.restart_bot().await;
    world
        .wait_for_log("Restored 1 cached player heads", 1)
        .await;
    world.paceman.send(&pace(TEXTURE));
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    assert_eq!(world.paceman.head_requests(), heads);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_profile_batch_skips_the_warm_up_but_not_paces() {
    // A11: UserService fails the profile batch; the warm-up gives up and the
    // next pace still posts.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_fault(Endpoint::Profiles, Some(Fault::Status(500))))
        .start()
        .await;
    world
        .wait_for_log("Could not load profiles for head warm-up", 1)
        .await;
    world
        .paceman
        .send(&streamed(tracker_pace("02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}
