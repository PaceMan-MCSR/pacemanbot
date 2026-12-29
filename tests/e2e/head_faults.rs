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

/// A live tower-start pace whose feed texture is `texture`.
fn pace(texture: &str) -> Value {
    let mut pace = live(fixture("1.7.10/01-tower_start.json"), "e2e_runner");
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
    GuildSpec::public().roles(&["*17T2:0"])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warmed_face_is_drawn_on_the_card() {
    // V1, R7: start-up warms the live runner's face from UserService.
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let profiles = world.paceman.requests_to("/api/us/profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].query, format!("ids={RUNNER_UUID}&live=1"));
    world.paceman.send(&pace(TEXTURE));
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    world.assert_discord_contract();
}

fn png(image: image::RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageOutputFormat::Png)
        .unwrap();
    bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_heads_keep_the_last_good_face() {
    // V6: each download the bot refuses leaves no new face, so the next card
    // still shows the warmed one.
    let world = World::start(world_with_pace_role()).await;
    world.wait_for_log(WARMED, 1).await;
    let mut noise = 1u32;
    let noisy = image::RgbImage::from_fn(320, 320, |_, _| {
        noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let b = noise.to_le_bytes();
        image::Rgb([b[0], b[1], b[2]])
    });
    let shapes = [
        ("a 404", Fault::Status(404)),
        (
            "a text/html body",
            Fault::Body("text/html", b"<html></html>".to_vec()),
        ),
        ("an empty body", Fault::Body("image/png", vec![])),
        (
            "a corrupt PNG",
            Fault::Body("image/png", b"not a png".to_vec()),
        ),
        (
            "a non-square PNG",
            Fault::Body("image/png", png(image::RgbImage::new(8, 4))),
        ),
        (
            "a PNG over 512 px",
            Fault::Body("image/png", png(image::RgbImage::new(520, 520))),
        ),
        ("a PNG over 256 KiB", Fault::Body("image/png", png(noisy))),
    ];
    for (n, (what, fault)) in shapes.into_iter().enumerate() {
        let texture = format!("{:064x}", n + 1);
        world.paceman.set_fault(Endpoint::Heads, Some(fault));
        world.paceman.send(&pace(&texture));
        let log = || world.report();
        let wanted = format!("/api/us/heads/{texture}.png");
        eventually(
            &format!("the head download for {what}"),
            Duration::from_secs(10),
            &log,
            || {
                let asked = !world.paceman.requests_to(&wanted).is_empty();
                async move { asked.then_some(()) }
            },
        )
        .await;
        let png = card(&world, n + 1).await;
        assert!(card_shows_face(&png, TEXTURE), "after {what}");
        assert!(!card_shows_face(&png, &texture), "after {what}");
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_profile_is_asked_again_after_five_seconds() {
    // V5: UserService has no texture yet; the warm-up retries.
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
async fn failed_profiles_skip_the_warm_up_but_not_paces() {
    // V8 (profile lookup failure): the live runs are read, the lookup fails.
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_fault(Endpoint::Profiles, Some(Fault::Status(500))))
        .start()
        .await;
    world
        .wait_for_log("Could not load profiles for head warm-up", 1)
        .await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.paceman.requests_to("/api/us/profiles").len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_live_runs_skip_the_warm_up_but_not_paces() {
    // V8 (live-runs failure).
    let world = World::build(world_with_pace_role())
        .setup(|_, paceman| paceman.set_fault(Endpoint::LiveRuns, Some(Fault::Status(500))))
        .start()
        .await;
    world
        .wait_for_log("Could not read live runs for head warm-up", 1)
        .await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(world.paceman.requests_to("/api/us/profiles").is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_head_service_does_not_delay_paces() {
    // V7: heads take 10 s; the bot gives up after 4 s, and dispatch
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
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let took = sent.elapsed();
    assert!(took < Duration::from_secs(3), "the pace took {took:?}");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_head_cache_is_ignored() {
    // V10: the saved faces are not JSON; the bot starts without them.
    let root = std::env::temp_dir().join(format!("pacemanbot-e2e-corrupt-{}", std::process::id()));
    let version = root.join("heads").join("1.7.10");
    std::fs::create_dir_all(&version).unwrap();
    std::fs::write(version.join("faces-v1.json"), "not json").unwrap();
    let world = World::build(world_with_pace_role())
        .env(
            "BOT_HEAD_CACHE_DIR",
            Some(root.join("heads").to_str().unwrap()),
        )
        .start()
        .await;
    world
        .wait_for_log("Ignoring unreadable head cache: ", 1)
        .await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unwritable_head_cache_dir_is_memory_only() {
    // V11: the cache directory is a file, so it cannot be created.
    let file = std::env::temp_dir().join(format!("pacemanbot-e2e-file-{}", std::process::id()));
    std::fs::write(&file, "a file").unwrap();
    let world = World::build(world_with_pace_role())
        .env("BOT_HEAD_CACHE_DIR", Some(file.to_str().unwrap()))
        .start()
        .await;
    world
        .wait_for_log("Using memory-only head cache: ", 1)
        .await;
    world.wait_for_log(WARMED, 1).await;
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    assert!(card_shows_face(&card(&world, 1).await, TEXTURE));
    world.assert_discord_contract();
    std::fs::remove_file(&file).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cached_faces_survive_a_restart_while_user_service_is_down() {
    // V9.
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
