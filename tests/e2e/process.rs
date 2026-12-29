//! The bot process: its environment, exit status and feed connection retries.

use std::time::Duration;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, live, Ready, World,
};

#[tokio::test(flavor = "multi_thread")]
async fn without_a_bot_token_the_bot_exits_with_an_error() {
    // A2.
    let mut world = World::build(GuildSpec::public())
        .env("BOT_TOKEN", None)
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(20)).await;
    assert!(!status.success(), "{status:?}");
    assert!(
        world
            .bot
            .log()
            .contains("Environment parse error: Expected BOT_TOKEN"),
        "{}",
        world.bot.log()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_feed_key_the_bot_exits_with_an_error() {
    // A3.
    let mut world = World::build(GuildSpec::public())
        .env("API_AUTH_KEY", None)
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(20)).await;
    assert!(!status.success(), "{status:?}");
    assert!(
        world
            .bot
            .log()
            .contains("Environment parse error: Expected API_AUTH_KEY"),
        "{}",
        world.bot.log()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn log_level_error_hides_info_and_warnings() {
    // A4: a frame that is not a pace is logged as an error, nothing else.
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
async fn an_unknown_log_level_logs_info() {
    // A4: an unknown LOG_LEVEL is read as info, so info lines are printed.
    let world = World::build(GuildSpec::public())
        .env("LOG_LEVEL", Some("loud"))
        .start()
        .await;
    assert!(
        world
            .bot
            .log()
            .contains("[INFO] Loaded config for guild name:"),
        "{}",
        world.bot.log()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_feed_key_is_refused_and_retried_every_five_seconds() {
    // A6: ActiveRunsService refuses the key; the bot reconnects after 5 s.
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
    world
        .wait_for_log(
            "[ERROR] Websocket get next error: websocket closed unexpectedly.",
            2,
        )
        .await;
    let attempts = world.paceman.requests_to("/ws");
    let gap = attempts[1].at - attempts[0].at;
    assert!(gap >= Duration::from_millis(4900), "retried after {gap:?}");
    assert_eq!(world.paceman.client_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bot_rejoins_the_feed_once_it_accepts_again() {
    // O6 with an outage: while upgrades get 503 the bot keeps trying; once
    // they are accepted again, paces flow.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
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
    world
        .paceman
        .send(&live(fixture("1.7.10/01-tower_start.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG A7: a failed feed connect retries at once, without the 5 s wait"]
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
