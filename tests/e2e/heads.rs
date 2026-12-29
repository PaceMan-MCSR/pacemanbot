//! Player heads: the embed author icon comes from the feed texture or the
//! last known one, and each new texture is downloaded once.

use std::time::Duration;

use serde_json::{json, Value};

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL},
        eventually, fixture,
        paceman::TEXTURE,
        World,
    },
};

fn icon(message: &Value) -> Value {
    message["embeds"][0]["author"]["icon_url"].clone()
}

async fn wait_for_heads(world: &World, n: usize) {
    let log = || world.report();
    eventually(
        &format!("{n} head downloads"),
        Duration::from_secs(15),
        &log,
        || {
            let count = world.paceman.head_requests();
            async move { (count >= n).then_some(()) }
        },
    )
    .await
}

/// Sends a live 0:10 tower start with this texture (and uuid) and returns
/// the `n`th post.
async fn post(world: &World, n: usize, texture: Value, uuid: Option<&str>) -> Value {
    let mut p = live_pace(TOWER, ms(0, 10), "e2e_runner");
    p["texture"] = texture;
    if let Some(uuid) = uuid {
        p["user"]["uuid"] = json!(uuid);
    }
    world.paceman.send(&p);
    world.wait_for_message(PACE_CHANNEL, n).await
}

#[tokio::test(flavor = "multi_thread")]
async fn feed_textures_pick_the_head_and_each_is_downloaded_once() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0"])
            .without_attach_files(),
    )
    .await;
    // Start-up warms the one active player with UserService's texture.
    world
        .wait_for_log("Finished head warm-up for 1 active players", 1)
        .await;
    assert_eq!(world.paceman.head_requests(), 1);
    let url = |texture: &str| {
        json!(format!(
            "{}/api/us/heads/{texture}.png",
            world.paceman.url()
        ))
    };
    let mut n = 0;

    // V3: textures that are not lower-case hex of 40 to 64 characters are
    // ignored for the one already known.
    for bad in [
        TEXTURE.to_uppercase(),
        TEXTURE[..39].to_owned(),
        "../x".into(),
    ] {
        n += 1;
        let message = post(&world, n, json!(bad), None).await;
        assert_eq!(icon(&message), url(TEXTURE), "V3: {bad}");
    }
    // V4: an invalid uuid has no head at all.
    n += 1;
    let message = post(&world, n, json!(TEXTURE), Some("bad")).await;
    assert!(icon(&message).is_null(), "V4: {message}");
    assert!(
        world
            .paceman
            .requests()
            .iter()
            .all(|r| !r.path.contains("bad") && !r.query.contains("bad")),
        "V4: no UserService request for the uuid"
    );

    // V2: a new texture is the icon at once and is downloaded once.
    let texture = fixture("1.7.10/01-tower_start.json")["texture"]
        .as_str()
        .unwrap()
        .to_owned();
    for _ in 0..2 {
        n += 1;
        let message = post(&world, n, json!(texture), None).await;
        assert_eq!(icon(&message), url(&texture), "V2");
        wait_for_heads(&world, 2).await;
    }

    // V12: the same player with another texture switches heads.
    let other = "ab".repeat(32);
    n += 1;
    let message = post(&world, n, json!(other), None).await;
    assert_eq!(icon(&message), url(&other), "V12");
    wait_for_heads(&world, 3).await;
    // Allow any stray download to land: the last pace's cleanup edit comes
    // five seconds after it.
    edited(&world, n).await;
    assert_eq!(world.paceman.head_requests(), 3, "one download per texture");
    world.assert_discord_contract();
}
