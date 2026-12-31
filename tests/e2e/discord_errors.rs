//! Discord answering with errors, injected per route or from contract checks.

use std::time::Duration;

use serde_json::json;

use crate::harness::{
    discord::{Fault, GuildSpec, PACE_CHANNEL},
    eventually, fixture, live, Ready, World, CONFIG_LOADED,
};

const V2: u64 = 1 << 15;

fn live_bastion() -> serde_json::Value {
    live(fixture("1.16.1/02-bastion.json"), "e2e_runner")
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_runner_command_options_have_the_expected_schema() {
    // CMD-02: required string arguments, choices, and optional integer times.
    let world = World::start(GuildSpec::public()).await;
    let commands = world.discord.commands();
    let pings = commands
        .iter()
        .find(|c| c["name"] == "setup_pings")
        .unwrap();
    let options = pings["options"].as_array().unwrap();
    assert_eq!(options.len(), 4);
    for (name, kind, required) in [
        ("action", 3, true),
        ("ign", 3, true),
        ("split", 3, true),
        ("time", 4, false),
    ] {
        let option = options.iter().find(|o| o["name"] == name).unwrap();
        assert_eq!(option["type"], kind);
        assert_eq!(option["required"].as_bool().unwrap_or(false), required);
    }
    let values = |name: &str| -> Vec<String> {
        options.iter().find(|o| o["name"] == name).unwrap()["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["value"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(values("action"), ["add_or_update", "remove"]);
    assert_eq!(values("split"), ["FS", "SS", "B", "E", "EE"]);
    // /whitelist is made of subcommands; the split options belong to add_or_update.
    let whitelist = commands.iter().find(|c| c["name"] == "whitelist").unwrap();
    let subcommands = whitelist["options"].as_array().unwrap();
    let mut names: Vec<&str> = subcommands
        .iter()
        .inspect(|o| assert_eq!(o["type"], 1))
        .map(|o| o["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["add_or_update", "disable", "enable", "list", "remove"]
    );
    let add = subcommands
        .iter()
        .find(|o| o["name"] == "add_or_update")
        .unwrap();
    let options = add["options"].as_array().unwrap();
    for name in [
        "first_structure",
        "second_structure",
        "blind",
        "eye_spy",
        "end_enter",
        "finish",
    ] {
        let option = options.iter().find(|o| o["name"] == name).unwrap();
        assert_eq!(option["type"], 4);
        assert!(!option["required"].as_bool().unwrap_or(false));
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_registers_commands_again_and_reloads_config() {
    // CMD-10: a fresh GUILD_CREATE repeats registration and config loading.
    let world = World::start(GuildSpec::public()).await;
    world.discord.drop_gateway();
    world.wait_for_log(CONFIG_LOADED, 2).await;
    let registrations: Vec<_> = world
        .discord
        .requests()
        .into_iter()
        .filter(|r| {
            r.method == "PUT" && r.path.contains("/applications/") && r.path.ends_with("/commands")
        })
        .collect();
    assert_eq!(registrations.len(), 2, "{registrations:?}");
    assert!(registrations.iter().all(|r| r.status == 200));
    // Thirteen default commands: the ten of before plus /pace_channel, /lb_channel and /migrate.
    assert_eq!(world.discord.commands().len(), 13);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_command_defer_still_executes_and_logs_reply_failure() {
    // CMD-07: a failed acknowledgement does not prevent command execution.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/interactions/*/*/callback", 404, 10062));
    let token = world.discord.run_command("validate_config", json!([]));
    world
        .wait_for_log(
            "Failed to defer_ephemeral on application command interaction: Unknown interaction",
            1,
        )
        .await;
    world
        .wait_for_log("Failed to edit application command: Unknown Message", 1)
        .await;
    let requests = world.discord.requests();
    assert!(
        requests
            .iter()
            .any(|r| r.method == "PATCH" && r.path.contains(&token) && r.status == 404),
        "{requests:?}"
    );
    assert!(world.discord.interaction_callbacks(&token).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_non_admin_can_run_setup_pb_roles() {
    // E5: these commands are registered without default member restrictions.
    let world = World::start(GuildSpec::public().member("runner_fan", &[])).await;
    let command = world
        .discord
        .commands()
        .into_iter()
        .find(|command| command["name"] == "setup_pb_roles")
        .unwrap();
    assert!(command["default_member_permissions"].is_null());
    let fan = world.discord.user_id("runner_fan");
    assert!(world.discord.member_roles(&fan).is_empty());
    let token = world
        .discord
        .run_command_as(&fan, PACE_CHANNEL, "setup_pb_roles", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "PB pace-roles have been setup!"
    );
    assert!(world.discord.role_id("*SSPB").is_some());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_role_lookup_is_reported_in_the_deferred_command_reply() {
    // ERR-05 and CMD-05.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("GET", "/guilds/*/roles", 403, 50013));
    let token = world.discord.run_command("setup_default_roles", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(
        reply["content"],
        "Failed to handle application command interaction: failed to execute command: failed to setup default roles: Missing Permissions"
    );
    assert_eq!(world.discord.interaction_callbacks(&token)[0]["type"], 5);
    assert_eq!(reply["flags"].as_u64().unwrap() & (1 << 6), 1 << 6);
    assert!(world
        .discord
        .requests()
        .iter()
        .any(|r| r.method == "GET" && r.path.ends_with("/roles") && r.status == 403));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_channel_on_pace_post_does_not_discard_the_guild() {
    // ERR-02: a subsequent split still uses the cached channel.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world
        .discord
        .fail(Fault::new("POST", &format!("/channels/{channel}/messages"), 404, 10003).nth(1));
    world.paceman.send(&live_bastion());
    world
        .wait_for_log(
            "Failed to send split: 'Enter Bastion' due to: Unknown Channel",
            1,
        )
        .await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let requests = world.discord.requests();
    let posts: Vec<_> = requests
        .iter()
        .filter(|r| {
            r.method == "POST" && r.path.ends_with(&format!("/channels/{channel}/messages"))
        })
        .collect();
    assert_eq!(
        posts.iter().map(|r| r.status).collect::<Vec<_>>(),
        [404, 200]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_command_registration_still_loads_the_config() {
    // CMD-06.
    let world = World::build(GuildSpec::public().roles(&["*SS2:0"]))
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
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_pace_post_does_not_stop_later_paces() {
    // ERR-01: only the first create in #pacemanbot gets 403 Missing Permissions.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world
        .discord
        .fail(Fault::new("POST", &format!("/channels/{channel}/messages"), 403, 50013).nth(1));
    world.paceman.send(&live_bastion());
    world
        .wait_for_log(
            "Failed to send split: 'Enter Bastion' due to: Missing Permissions",
            1,
        )
        .await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rate_limited_pace_post_is_dropped_without_a_retry() {
    // ERR-03: the proxy turns off serenity's rate limiter, so a 429 is not retried.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world
        .discord
        .fail(Fault::new("POST", &format!("/channels/{channel}/messages"), 429, 0).nth(1));
    world.paceman.send(&live_bastion());
    world
        .wait_for_log("Failed to send split: 'Enter Bastion' due to:", 1)
        .await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    let posts = world
        .discord
        .requests()
        .iter()
        .filter(|r| {
            r.method == "POST" && r.path.ends_with(&format!("/channels/{channel}/messages"))
        })
        .count();
    assert_eq!(posts, 2);
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_cleanup_edit_keeps_the_ping_message() {
    // ERR-04: the 5 s cleanup PATCH gets 500; the ping stays as sent.
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world
        .discord
        .fail(Fault::new("PATCH", "/channels/*/messages/*", 500, 0));
    world.paceman.send(&live_bastion());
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
    // CMP-12: the defer gets 404 Unknown interaction; the bot logs it and
    // sends nothing else for that click.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*FS3:0", "*SS5:0", "*B7:0", "*E8:0", "*EE9:0"])
            .member("runner_fan", &["*SS5:0"]),
    )
    .await;
    let token = world.discord.run_command("send_message", json!([]));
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
    assert_eq!(world.discord.member_roles(&fan), ["*SS5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG EMB-06: offline embeds set author.url to \"\", which Discord rejects with 50035"]
async fn a_private_offline_pace_without_attach_files_is_posted_as_an_embed() {
    // In strict mode the mock answers the invalid embed with 400, as Discord does.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```"),
    )
    .await;
    world.discord.strict();
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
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
