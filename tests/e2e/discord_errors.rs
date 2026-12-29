//! Discord answering with errors, injected per route or from contract checks.

use std::time::Duration;

use serde_json::json;

use crate::harness::{
    discord::{Fault, GuildSpec, PACE_CHANNEL},
    eventually, Ready, World, CONFIG_LOADED,
};
use crate::util::{command, command_error, options, pace, pace_roles, streamed};

const V2: u64 = 1 << 15;

#[tokio::test(flavor = "multi_thread")]
async fn failed_command_registration_still_loads_the_config() {
    // A01 failure variant: registration errors do not prevent dispatch.
    let world = World::build(GuildSpec::public().roles(&["*115F2:0"]))
        .setup(|discord, _| {
            discord.fail(Fault::new(
                "PUT",
                "/applications/*/guilds/*/commands",
                500,
                0,
            ))
        })
        .until(Ready::Spawned)
        .start()
        .await;
    world
        .wait_for_log("Error creating command: 500: Internal Server Error", 1)
        .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    let log = || world.report();
    eventually("the feed client", Duration::from_secs(30), &log, || {
        let joined = world.paceman.client_count() > 0;
        async move { joined.then_some(()) }
    })
    .await;
    assert!(world.discord.commands().is_empty());
    world.paceman.send(&streamed(pace("02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_pace_post_does_not_stop_later_paces() {
    // O14: only the first create gets 403 Missing Permissions.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world
        .discord
        .fail(Fault::new("POST", &format!("/channels/{channel}/messages"), 403, 50013).nth(1));
    world.paceman.send(&streamed(pace("02-fortress.json")));
    world
        .wait_for_log(
            "Failed to send split: 'Enter Fortress' due to: Missing Permissions",
            1,
        )
        .await;
    world.paceman.send(&streamed(pace("02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_cleanup_edit_keeps_the_ping_message() {
    // O15 error variant: cleanup PATCH gets 500; the ping stays as sent.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    world
        .discord
        .fail(Fault::new("PATCH", "/channels/*/messages/*", 500, 0));
    world.paceman.send(&streamed(pace("02-fortress.json")));
    world
        .wait_for_log(
            "failed to edit message due to: 500: Internal Server Error",
            1,
        )
        .await;
    let message = &world.discord.messages(PACE_CHANNEL)[0];
    assert!(message["edited_timestamp"].is_null());
    assert_eq!(message["flags"].as_u64().unwrap() & V2, 0);
    assert!(message["content"].as_str().unwrap().contains("0:20"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_whose_defer_fails_is_dropped() {
    // C06: the defer gets 404 Unknown interaction; the bot logs it and
    // sends nothing else for that click.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115NE3:0", "*115F5:0", "*115B7:0", "*115E8:0", "*115EE9:0"])
            .member("runner_fan", &["*115F5:0"]),
    )
    .await;
    let token = world.discord.run_command("send_message_115", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    let button = world.wait_for_message(PACE_CHANNEL, 2).await;
    world
        .discord
        .fail(Fault::new("POST", "/interactions/*/*/callback", 404, 10062));
    let fan = world.discord.user_id("runner_fan");
    let click = world
        .discord
        .click(&fan, button["id"].as_str().unwrap(), "remove_pmb_roles");
    world
        .wait_for_log(
            "Failed to defer_ephemeral on message_component failed: Unknown interaction",
            1,
        )
        .await;
    let later: Vec<String> = world
        .discord
        .requests()
        .iter()
        .filter(|r| r.path.contains(&click) || r.path.contains("/members/"))
        .map(|r| format!("{} {} -> {}", r.method, r.path, r.status))
        .collect();
    assert_eq!(later.len(), 1, "{later:?}");
    assert_eq!(world.discord.member_roles(&fan), ["*115F5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG O10: offline embeds set author.url to \"\", which Discord rejects with 50035"]
async fn a_private_offline_pace_without_attach_files_is_posted_as_an_embed() {
    // In strict mode the mock answers the invalid embed with 400, as Discord does.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.discord.strict();
    world.paceman.send(&pace("02-fortress.json"));
    let log = || world.report();
    eventually(
        "the pace to be sent or fail",
        Duration::from_secs(20),
        &log,
        || {
            let log = world.bot.log();
            let done = log.contains("Sent pace-ping") || log.contains("Failed to send split");
            async move { done.then_some(()) }
        },
    )
    .await;
    assert_eq!(
        world.log_count("Failed to send split"),
        0,
        "{}",
        world.report()
    );
    let message = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(message["embeds"][0]["author"]["name"], "e2eˍrunner");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guild_that_cannot_post_does_not_stop_the_others() {
    // Q03: Discord refuses the pace in the first guild; the second still posts.
    let world = World::build(GuildSpec::public().roles(&["*115F2:0"]))
        .guild(GuildSpec::public().roles(&["*115F2:0"]))
        .start()
        .await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world.discord.fail(Fault::new(
        "POST",
        &format!("/channels/{channel}/messages"),
        403,
        50013,
    ));
    world.paceman.send(&streamed(pace("02-fortress.json")));
    world
        .wait_for_log(
            "Failed to send split: 'Enter Fortress' due to: Missing Permissions",
            1,
        )
        .await;
    let second = world.discord.guild(1);
    let log = || world.report();
    eventually(
        "the pace in the second guild",
        Duration::from_secs(20),
        &log,
        || {
            let m = second.messages(PACE_CHANNEL).first().cloned();
            async move { m }
        },
    )
    .await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_role_creation_stops_the_setup_and_keeps_the_earlier_roles() {
    // E08: the second role is refused. The first one stays and the reply names the error.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/guilds/*/roles", 403, 50013).nth(2));
    let reply = command(
        &world,
        "setup_roles_115",
        options(&[
            ("split_name", json!("enter_fortress")),
            ("split_start", json!(1)),
            ("split_end", json!(3)),
        ]),
    )
    .await;
    assert!(
        reply.starts_with(
            "Failed to handle application command interaction: failed to execute command: "
        ) && reply.contains("Missing Permissions"),
        "{reply:?}"
    );
    assert_eq!(pace_roles(&world), ["*115F1:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_pb_role_delete_is_reported() {
    // F04: Discord refuses to delete the PB role.
    let world = World::start(GuildSpec::public().roles(&["*115FPB"])).await;
    world
        .discord
        .fail(Fault::new("DELETE", "/guilds/*/roles/*", 403, 50013));
    let reply = command(&world, "remove_pb_roles_115", json!([])).await;
    let prefix = command_error("failed to delete role: ");
    assert!(reply.starts_with(prefix.as_str()), "{reply:?}");
    assert_eq!(pace_roles(&world), ["*115FPB"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_timed_role_delete_is_reported() {
    // F08: Discord refuses to delete the split's timed role.
    let world = World::start(GuildSpec::public().roles(&["*115F1:0"])).await;
    world
        .discord
        .fail(Fault::new("DELETE", "/guilds/*/roles/*", 403, 50013));
    let reply = command(
        &world,
        "remove_roles_115",
        options(&[("split_name", json!("enter_fortress"))]),
    )
    .await;
    assert!(reply.contains("failed to delete role: "), "{reply:?}");
    assert_eq!(pace_roles(&world), ["*115F1:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_defer_and_edit_still_run_the_command() {
    // C04: the defer and the later edit are refused. The command still creates
    // its roles, and the bot logs the failed edit.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/interactions/*/*/callback", 404, 10062));
    world.discord.fail(Fault::new(
        "PATCH",
        "/webhooks/*/*/messages/@original",
        404,
        10008,
    ));
    world.discord.run_command("setup_pb_roles_115", json!([]));
    world
        .wait_for_log(
            "Failed to defer_ephemeral on application command interaction: Unknown interaction",
            1,
        )
        .await;
    world
        .wait_for_log("Failed to edit application command", 1)
        .await;
    assert_eq!(
        pace_roles(&world),
        ["*115BPB", "*115EEPB", "*115EPB", "*115FPB", "*115NEPB"]
    );
    world.assert_discord_contract();
}
