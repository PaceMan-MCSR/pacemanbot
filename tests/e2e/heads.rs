//! Player heads on pace cards: UserService faults, warm-up and the disk cache.

use std::{io::Cursor, time::Duration};

use serde_json::Value;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, live,
    paceman::{card_shows_face, Endpoint, Fault, RUNNER_UUID, TEXTURE},
    World,
};

const WARMED: &str = "Finished head warm-up for 1 active players";

/// A live second-structure pace whose feed texture is `texture`.
fn pace(texture: &str) -> Value {
    let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
    pace["texture"] = texture.into();
    pace
}

/// The card PNG of the nth message (1-based) in #pacemanbot.
async fn card(world: &World, n: usize) -> Vec<u8> {
    let message = world.wait_for_message(PACE_CHANNEL, n).await;
    world.discord.uploads(message["id"].as_str().unwrap())[0]
        .bytes
        .clone()
}

fn world_with_pace_role() -> GuildSpec {
    GuildSpec::public().roles(&["*SS2:0"])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warmed_face_is_drawn_on_the_card() {
    // HEAD-01, CARD-07: start-up warms the live runner's face from UserService.
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let profiles = world.paceman.requests_to("/api/us/profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].query, format!("ids={RUNNER_UUID}&live=1"));
    world.paceman.send(&pace(TEXTURE));
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_non_square_head_keeps_the_last_good_face() {
    // HEAD-06: the feed's new texture downloads a 8x4 PNG, which the bot
    // refuses, so later cards still show the restored face.
    let mut world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let saved = world.bot.head_cache_dir().join("faces-v1.json");
    let log = || world.report();
    eventually("the head cache file", Duration::from_secs(10), &log, || {
        let written = saved.exists();
        async move { written.then_some(()) }
    })
    .await;
    let mut png = Vec::new();
    image::RgbImage::new(8, 4)
        .write_to(&mut Cursor::new(&mut png), image::ImageOutputFormat::Png)
        .unwrap();
    world
        .paceman
        .set_fault(Endpoint::Heads, Some(Fault::Body("image/png", png)));
    let feed_texture = fixture("1.16.1/02-bastion.json")["texture"]
        .as_str()
        .unwrap()
        .to_owned();
    world
        .paceman
        .set_profile(RUNNER_UUID, Some(&feed_texture), false);
    let wanted = format!("/api/us/heads/{feed_texture}.png");
    world.restart_bot().await;
    // The warm-up logs this line only after every head download it started has
    // finished, so the refused PNG has been rejected once it is printed.
    world.wait_for_log(WARMED, 2).await;
    assert_eq!(world.paceman.requests_to(&wanted).len(), 1);
    world.paceman.send(&pace(&feed_texture));
    let png = card(&world, 1).await;
    assert!(card_shows_face(&png, TEXTURE));
    assert!(!card_shows_face(&png, &feed_texture));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_texture_refreshes_the_warmed_face() {
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let texture = fixture("1.16.1/02-bastion.json")["texture"]
        .as_str()
        .unwrap()
        .to_owned();
    world.paceman.send(&pace(&texture));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let saved = world.bot.head_cache_dir().join("faces-v1.json");
    let log = || world.report();
    eventually(
        "the refreshed face to be saved",
        Duration::from_secs(10),
        &log,
        || {
            let found = std::fs::read(&saved)
                .ok()
                .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                .is_some_and(|rows| {
                    rows.as_array()
                        .is_some_and(|rows| rows.iter().any(|row| row["texture"] == texture))
                });
            async move { found.then_some(()) }
        },
    )
    .await;
    world.paceman.send(&pace(&texture));
    assert!(card_shows_face(&card(&world, 2).await, &texture));
    assert_eq!(
        world
            .paceman
            .requests_to(&format!("/api/us/heads/{texture}.png"))
            .len(),
        1
    );
    assert_eq!(world.paceman.requests_to("/api/us/profiles").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_paces_use_the_warmed_profile_face() {
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let mut payload = pace(TEXTURE);
    payload.as_object_mut().unwrap().remove("texture");
    world.paceman.send(&payload);
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    assert_eq!(world.paceman.requests_to("/api/us/profiles").len(), 1);
    assert_eq!(world.paceman.head_requests(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_feed_texture_does_not_replace_the_warmed_face() {
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    world.paceman.send(&pace("invalid-texture"));
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    assert_eq!(world.paceman.head_requests(), 1);
    assert_eq!(world.paceman.requests_to("/api/us/profiles").len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_profile_texture_does_not_prevent_a_pace() {
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_profile(RUNNER_UUID, None, false))
        .start()
        .await;
    world.wait_for_log(WARMED, 1).await;
    assert_eq!(world.paceman.head_requests(), 0);
    let mut payload = pace(TEXTURE);
    payload.as_object_mut().unwrap().remove("texture");
    world.paceman.send(&payload);
    assert!(!card_shows_face(&card(&world, 1).await, TEXTURE));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_profiles_skip_warm_up_but_not_paces() {
    // HEAD-07: profile lookup fails after the live roster succeeds.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_fault(Endpoint::Profiles, Some(Fault::Status(500))))
        .start()
        .await;
    world
        .wait_for_log("Could not load profiles for head warm-up", 1)
        .await;
    assert_eq!(world.paceman.requests_to("/api/us/profiles").len(), 1);
    world.paceman.send(&pace(TEXTURE));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_profile_is_asked_again_after_five_seconds() {
    // HEAD-05: UserService has no texture yet; the warm-up retries.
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
    // HEAD-07.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_fault(Endpoint::LiveRuns, Some(Fault::Status(500))))
        .start()
        .await;
    world
        .wait_for_log("Could not read live runs for head warm-up", 1)
        .await;
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(world.paceman.requests_to("/api/us/profiles").is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_head_service_does_not_delay_paces() {
    // HEAD-12: heads take 10 s; the bot gives up after 4 s, and dispatch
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
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let took = sent.elapsed();
    assert!(took < Duration::from_secs(3), "the pace took {took:?}");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_disk_cache_does_not_prevent_fresh_faces() {
    let mut world = World::start(world_with_pace_role()).await;
    let dir = world.bot.head_cache_dir();
    for (index, warning) in [
        "Ignoring unreadable head cache",
        "Using memory-only head cache",
    ]
    .into_iter()
    .enumerate()
    {
        // Stop the cache writer before corrupting its file or blocking the directory.
        world.bot.kill();
        if index == 0 {
            std::fs::write(dir.join("faces-v1.json"), "[").unwrap();
        } else {
            std::fs::remove_dir_all(&dir).unwrap();
            std::fs::write(&dir, "not a directory").unwrap();
        }
        let warmed = world.log_count(WARMED);
        world.restart_bot().await;
        world.wait_for_log(warning, 1).await;
        world.wait_for_log(WARMED, warmed + 1).await;
        world.paceman.send(&pace(TEXTURE));
        assert!(card_shows_face(&card(&world, index + 1).await, TEXTURE));
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cached_faces_survive_a_restart_while_user_service_is_down() {
    // HEAD-09.
    let mut world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let saved = world.bot.head_cache_dir().join("faces-v1.json");
    let log = || world.report();
    eventually("the head cache file", Duration::from_secs(10), &log, || {
        let written = saved.exists();
        async move { written.then_some(()) }
    })
    .await;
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
