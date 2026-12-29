//! The bot process: its environment, exit status and feed connection retries.

use std::time::Duration;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, Ready, World,
};
use crate::util::{pace, streamed};

/// Starts the bot without one of its variables: it must exit nonzero, naming
/// that variable, before any request reaches Discord.
async fn exits_without(variable: &str) {
    let mut world = World::build(GuildSpec::public())
        .env(variable, None)
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(20)).await;
    assert!(!status.success(), "{status:?}");
    let expected = format!("Environment parse error: Expected {variable}");
    assert!(world.bot.log().contains(&expected), "{}", world.bot.log());
    assert!(world.discord.requests().is_empty(), "no Discord traffic");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_bot_token_the_bot_exits_with_an_error() {
    // A05: missing BOT_TOKEN exits nonzero before contacting Discord.
    exits_without("BOT_TOKEN").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_api_key_the_bot_exits_with_an_error() {
    // A06: missing API_AUTH_KEY, as A05.
    exits_without("API_AUTH_KEY").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_bot_token_is_refused_at_the_gateway_and_the_bot_exits() {
    // A07: the gateway closes with 4004, so the client fails and the process exits.
    let mut world = World::build(GuildSpec::public())
        .env("BOT_TOKEN", Some("wrong-token"))
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(30)).await;
    assert!(!status.success(), "{status:?}");
    let gateway = world.discord.gateway_log();
    assert!(
        gateway.iter().any(|l| l.contains("close 4004")),
        "{gateway:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_level_error_hides_info_and_warnings() {
    // A08 error-level variant: a bad frame logs an error, nothing else.
    let world = World::build(GuildSpec::public())
        .env("LOG_LEVEL", Some("error"))
        .until(Ready::Connected)
        .start()
        .await;
    world.paceman.send_raw("not a pace");
    world
        .wait_for_log("[ERROR] Websocket get next error", 1)
        .await;
    let log = world.bot.log();
    assert!(!log.contains("[INFO]") && !log.contains("[WARN]"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_feed_key_is_refused_and_retried_every_five_seconds() {
    // K02: the mock feed refuses the key; the bot reconnects after 5 s.
    let world = World::build(GuildSpec::public())
        .env("API_AUTH_KEY", Some("wrong-key"))
        .until(Ready::Registered)
        .start()
        .await;
    let log = || world.report();
    eventually(
        "two refused connections",
        Duration::from_secs(20),
        &log,
        || {
            let refused = world.paceman.refused_connections() >= 2;
            async move { refused.then_some(()) }
        },
    )
    .await;
    let attempts = world.paceman.requests_to("/ws");
    let gap = attempts[1].at - attempts[0].at;
    assert!(gap >= Duration::from_millis(4900), "retried after {gap:?}");
    assert_eq!(world.paceman.client_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bot_rejoins_the_feed_once_it_accepts_again() {
    // K05 with an outage: while upgrades get 503 the bot keeps trying; once
    // they are accepted again, paces flow.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    world.paceman.refuse_feed(Some(503));
    let before = world.paceman.requests_to("/ws").len();
    world.paceman.disconnect_all();
    let log = || world.report();
    eventually("a refused reconnect", Duration::from_secs(20), &log, || {
        let tried = world.paceman.requests_to("/ws").len() > before;
        async move { tried.then_some(()) }
    })
    .await;
    world.wait_for_log("Websocket connect error", 1).await;
    world.paceman.refuse_feed(None);
    eventually("the bot to rejoin", Duration::from_secs(20), &log, || {
        let back = world.paceman.client_count() == 1;
        async move { back.then_some(()) }
    })
    .await;
    world.paceman.send(&streamed(pace("02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG K03: a failed feed connect retries at once, without the 5 s wait"]
async fn an_unreachable_feed_is_retried_every_five_seconds() {
    let world = World::start(GuildSpec::public()).await;
    world.paceman.refuse_feed(Some(503));
    let before = world.paceman.requests_to("/ws").len();
    world.paceman.disconnect_all();
    let log = || world.report();
    eventually(
        "two refused reconnects",
        Duration::from_secs(20),
        &log,
        || {
            let tried = world.paceman.requests_to("/ws").len() >= before + 2;
            async move { tried.then_some(()) }
        },
    )
    .await;
    let attempts = world.paceman.requests_to("/ws");
    let gap = attempts[before + 1].at - attempts[before].at;
    assert!(gap >= Duration::from_millis(4900), "retried after {gap:?}");
}
