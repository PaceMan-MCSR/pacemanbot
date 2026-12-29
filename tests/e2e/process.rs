//! The bot process: its environment, exit status and feed connection retries.

use std::time::Duration;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL},
    eventually, fixture, live, Ready, World,
};

#[tokio::test(flavor = "multi_thread")]
async fn missing_credentials_stop_startup() {
    for key in ["BOT_TOKEN", "API_AUTH_KEY"] {
        let mut world = World::build(GuildSpec::public())
            .env(key, None)
            .until(Ready::Spawned)
            .start()
            .await;
        let status = world.bot.wait_exit(Duration::from_secs(20)).await;
        assert!(!status.success(), "{status:?}");
        assert!(
            world
                .bot
                .log()
                .contains(&format!("Environment parse error: Expected {key}")),
            "{}",
            world.bot.log()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_discord_credentials_never_reach_the_feed() {
    let mut world = World::build(GuildSpec::public())
        .env("BOT_TOKEN", Some("wrong.token.value"))
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(20)).await;
    assert!(!status.success());
    let requests = world.discord.requests();
    assert_eq!(requests.len(), 1, "{}", world.report());
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/v10/gateway");
    assert_eq!(requests[0].status, 401);
    world
        .discord
        .expect_violations(&["missing or wrong `Authorization: Bot <token>` header"]);
    assert!(world.paceman.requests_to("/ws").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_frames_do_not_interrupt_an_ordered_burst() {
    use axum::extract::ws::Message;
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.paceman.send_frame(Message::Ping(vec![]));
    world.paceman.send_frame(Message::Binary(vec![0xff]));
    let mut pace = live(fixture("1.16.1/02-bastion.json"), "runner");
    for i in 0..10 {
        pace["nickname"] = format!("Runner{i}").into();
        world.paceman.send(&pace);
    }
    world.wait_for_log("Websocket get next error", 2).await;
    for i in 0..10 {
        let post = world.wait_for_message(PACE_CHANNEL, i + 1).await;
        assert!(
            post["content"]
                .as_str()
                .unwrap()
                .contains(&format!("Runner{i}")),
            "{post}"
        );
    }
    assert_eq!(world.paceman.requests_to("/ws").len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn log_level_error_hides_info_and_warnings() {
    // ENV-04: a frame that is not a pace is logged as an error, nothing else.
    let world = World::build(GuildSpec::public())
        .env("LOG_LEVEL", Some("error"))
        .until(Ready::Connected)
        .start()
        .await;
    world.paceman.send_raw("not a pace");
    world
        .wait_for_log("[ERROR] Websocket get next error", 1)
        .await;
    world.wait_for_log("Log webhook error", 1).await;
    let log = world.bot.log();
    assert!(!log.contains("[INFO]") && !log.contains("[WARN]"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_feed_key_is_refused_and_retried_every_five_seconds() {
    // WS-04: ActiveRunsService refuses the key; the bot reconnects after 5 s.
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
    // WS-03 with an outage: while upgrades get 503 the bot keeps trying; once
    // they are accepted again, paces flow.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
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
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG WS-05: a failed feed connect retries at once, without the 5 s wait"]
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
