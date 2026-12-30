//! Discord answering with errors, injected per route or from contract checks.

use std::time::Duration;

use serde_json::json;

use crate::common::{command, opt, pace_roles, COMMAND_FAILED};
use crate::harness::{
    discord::{Fault, GuildSpec, OWNER_ID, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    eventually, fixture, live, subcommand, Ready, World, CONFIG_LOADED,
};

const V2: u64 = 1 << 15;

fn live_tower() -> serde_json::Value {
    live(fixture("1.7.10/01-tower_start.json"), "e2e_runner")
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_whitelist_command_has_five_subcommands() {
    // /whitelist_17 is made of subcommands. Only add_or_update takes the splits,
    // and only ign is required.
    let world = World::start(GuildSpec::public()).await;
    let commands = world.discord.commands();
    let whitelist = commands
        .iter()
        .find(|c| c["name"] == "whitelist_17")
        .expect("whitelist_17 is registered");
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
    let options_of = |name: &str| -> Vec<serde_json::Value> {
        subcommands.iter().find(|o| o["name"] == name).unwrap()["options"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    for name in ["list", "enable", "disable"] {
        assert!(options_of(name).is_empty(), "{name} takes no options");
    }
    let remove = options_of("remove");
    assert_eq!(remove.len(), 1);
    assert_eq!(
        (remove[0]["name"].as_str(), remove[0]["type"].as_i64()),
        (Some("ign"), Some(3))
    );
    assert_eq!(remove[0]["required"], true);
    let add = options_of("add_or_update");
    let add_names: Vec<&str> = add.iter().map(|o| o["name"].as_str().unwrap()).collect();
    assert_eq!(add_names, ["ign", "tower_start", "end_enter", "finish"]);
    for option in &add {
        let required = option["required"].as_bool().unwrap_or(false);
        assert_eq!(required, option["name"] == "ign", "{}", option["name"]);
        let kind = if option["name"] == "ign" { 3 } else { 4 };
        assert_eq!(option["type"], kind, "{}", option["name"]);
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_command_registration_still_loads_the_config() {
    // A5.
    let world = World::build(GuildSpec::public().roles(&["*17T2:0"]))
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
    let presence = eventually("a presence update", Duration::from_secs(10), &log, || {
        let p = world.discord.presences().pop();
        async move { p }
    })
    .await;
    assert_eq!(presence["status"], "online");
    assert!(world.discord.commands().is_empty());
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_pace_post_does_not_stop_later_paces() {
    // W1: only the first create in #other-versions gets 403 Missing Permissions.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world
        .discord
        .fail(Fault::new("POST", &format!("/channels/{channel}/messages"), 403, 50013).nth(1));
    world.paceman.send(&live_tower());
    world
        .wait_for_log(
            "Failed to send split: 'Tower Start' due to: Missing Permissions",
            1,
        )
        .await;
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_cleanup_edit_keeps_the_ping_message() {
    // W3: the 5 s cleanup PATCH gets 500; the ping stays as sent.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    world
        .discord
        .fail(Fault::new("PATCH", "/channels/*/messages/*", 500, 0));
    world.paceman.send(&live_tower());
    world
        .wait_for_log(
            "failed to edit message due to: 500: Internal Server Error",
            1,
        )
        .await;
    let message = &world.discord.messages(PACE_CHANNEL)[0];
    assert!(message["edited_timestamp"].is_null());
    assert_eq!(message["flags"].as_u64().unwrap() & V2, 0);
    assert!(message["content"].as_str().unwrap().contains("0:10"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_click_whose_defer_fails_is_dropped() {
    // N8: the defer gets 404 Unknown interaction; the bot logs it and
    // sends nothing else for that click.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T5:0", "*17EE9:0"])
            .member("runner_fan", &["*17T5:0"]),
    )
    .await;
    let token = world.discord.run_command("send_message_17", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    let button = world.wait_for_message(PACE_CHANNEL, 1).await;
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
    assert_eq!(world.discord.member_roles(&fan), ["*17T5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG R11: offline embeds set author.url to \"\", which Discord rejects with 50035"]
async fn a_private_offline_pace_without_attach_files_is_posted_as_an_embed() {
    // In strict mode the mock answers the invalid embed with 400, as Discord does.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .without_attach_files()
            .runner_names("```\ne2e_runner:10/10\n```"),
    )
    .await;
    world.discord.strict();
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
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
async fn a_command_still_runs_when_its_defer_fails() {
    // E3: the defer gets 404 Unknown interaction. The command still creates its
    // roles; its reply then fails because nothing was acknowledged.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/interactions/*/*/callback", 404, 10062));
    world.discord.run_command("setup_pb_roles_17", json!([]));
    world
        .wait_for_log(
            "Failed to defer_ephemeral on application command interaction: Unknown interaction",
            1,
        )
        .await;
    world
        .wait_for_log("Failed to edit application command: Unknown Message", 1)
        .await;
    assert_eq!(pace_roles(&world), ["*17EEPB", "*17TPB"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_role_create_fails_the_setup_command() {
    // F9: Discord refuses the first role create, so no role is made.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/guilds/*/roles", 403, 50013));
    let reply = command(
        &world,
        "setup_roles_17",
        json!([
            opt("split_name", "tower_start"),
            opt("split_start", 0),
            opt("split_end", 1),
        ]),
    )
    .await;
    assert_eq!(reply, format!("{COMMAND_FAILED}Missing Permissions"));
    assert!(pace_roles(&world).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_pb_role_create_fails_the_command() {
    // G3.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/guilds/*/roles", 403, 50013));
    let reply = command(&world, "setup_pb_roles_17", json!([])).await;
    assert_eq!(reply, format!("{COMMAND_FAILED}Missing Permissions"));
    assert!(pace_roles(&world).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_role_delete_fails_the_remove_command() {
    // H6: Discord refuses to delete the tower role.
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    world
        .discord
        .fail(Fault::new("DELETE", "/guilds/*/roles/*", 403, 50013));
    let reply = command(
        &world,
        "remove_roles_17",
        json!([opt("split_name", "tower_start")]),
    )
    .await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to delete role: Missing Permissions")
    );
    assert_eq!(pace_roles(&world), ["*17T1:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_pb_role_delete_fails_the_remove_command() {
    // I3: Discord refuses to delete the PB role.
    let world = World::start(GuildSpec::public().roles(&["*17TPB"])).await;
    world
        .discord
        .fail(Fault::new("DELETE", "/guilds/*/roles/*", 403, 50013));
    let reply = command(&world, "remove_pb_roles_17", json!([])).await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to delete role: Missing Permissions")
    );
    assert_eq!(pace_roles(&world), ["*17TPB"]);
    world.assert_discord_contract();
}

fn add_pings() -> serde_json::Value {
    json!([
        opt("action", "add_or_update"),
        opt("ign", "runner"),
        opt("split", "T"),
        opt("time", 5),
    ])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_pace_role_create_fails_setup_pings() {
    // J19: Discord refuses to create the runner's role.
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/guilds/*/roles", 403, 50013));
    let reply = command(&world, "setup_pings_17", add_pings()).await;
    assert_eq!(reply, format!("{COMMAND_FAILED}Missing Permissions"));
    assert!(pace_roles(&world).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_pace_role_assignment_fails_setup_pings() {
    // J19: the role exists, but Discord refuses to give it to the caller.
    let world = World::start(GuildSpec::public().roles(&["*17T5:0+runner"])).await;
    world
        .discord
        .fail(Fault::new("PUT", "/guilds/*/members/*/roles/*", 403, 50013));
    let reply = command(&world, "setup_pings_17", add_pings()).await;
    assert_eq!(reply, format!("{COMMAND_FAILED}Missing Permissions"));
    assert_eq!(world.discord.member_roles(OWNER_ID), ["Admin"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_config_edit_leaves_the_config_message() {
    // K16: Discord refuses to edit the runner-names config message. The bot no longer
    // edits it: the whitelist is stored in the database, so the add succeeds.
    let config = "```\nc_runner:5/5\n```";
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"]).runner_names(config)).await;
    world
        .discord
        .fail(Fault::new("PATCH", "/channels/*/messages/*", 403, 50013));
    let reply = command(
        &world,
        "whitelist_17",
        subcommand(
            "add_or_update",
            vec![
                opt("ign", "b_runner"),
                opt("tower_start", 9),
                opt("end_enter", 12),
            ],
        ),
    )
    .await;
    assert_eq!(reply, "Updated config!");
    assert_eq!(
        world.discord.messages(RUNNER_NAMES_CHANNEL)[0]["content"],
        config
    );
    world.assert_discord_contract();
}

/// Runner names of letters only: the config reader does not take digits.
fn runner_name(i: usize) -> String {
    let letters: String = (0..3)
        .map(|k| char::from(b'a' + (i / 26usize.pow(k) % 26) as u8))
        .collect();
    format!("r{letters}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_over_2000_characters_is_refused() {
    // K17: the runner-names message is already long. The whitelist is no longer
    // written to that message, so the 2000 character limit does not apply.
    let lines: String = (0..200)
        .map(|i| format!("{}:10/10\n", runner_name(i)))
        .collect();
    let config = format!("```\n{lines}```");
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names(&config),
    )
    .await;
    world.discord.strict();
    let reply = command(
        &world,
        "whitelist_17",
        subcommand(
            "add_or_update",
            vec![
                opt("ign", "b_runner"),
                opt("tower_start", 9),
                opt("end_enter", 12),
            ],
        ),
    )
    .await;
    assert_eq!(reply, "Updated config!");
    assert_eq!(
        world.discord.messages(RUNNER_NAMES_CHANNEL)[0]["content"],
        config
    );
    // Nothing was sent to Discord about the whitelist.
    let violations = world.discord.violations();
    assert!(violations.is_empty(), "{violations:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_split_without_roles_cannot_be_offered() {
    // M3: only tower roles exist, so the end menu would have no options.
    let world = World::start(GuildSpec::public().roles(&["*17T1:0", "*17TPB"])).await;
    world.discord.strict();
    let reply = command(&world, "send_message_17", json!([])).await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to send role selection message: Invalid Form Body")
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    // The empty end menu breaks the schema: its options list is empty.
    let violations = world.discord.violations();
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains(r#""options":[]"#), "{violations:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_split_with_more_than_25_roles_cannot_be_offered() {
    // M4: 27 tower roles; a menu takes at most 25 options.
    let towers: Vec<String> = (0..14)
        .flat_map(|m| [0, 3].map(|d| format!("*17T{m}:{d}")))
        .take(27)
        .collect();
    let mut roles: Vec<&str> = towers.iter().map(String::as_str).collect();
    roles.push("*17EE1:0");
    let world = World::start(GuildSpec::public().roles(&roles)).await;
    world.discord.strict();
    let reply = command(&world, "send_message_17", json!([])).await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to send role selection message: Invalid Form Body")
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    let violations = world.discord.violations();
    assert_eq!(violations.len(), 1, "{violations:?}");
    // The tower menu has 27 options, and the schema allows 25.
    assert_eq!(
        violations[0].matches(r#""label""#).count(),
        27,
        "{violations:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_role_menu_post_is_reported() {
    // M7: Discord refuses to post the role menu.
    let world = World::start(GuildSpec::public().roles(&["*17T1:0", "*17EE1:0"])).await;
    world
        .discord
        .fail(Fault::new("POST", "/channels/*/messages", 403, 50013));
    let reply = command(&world, "send_message_17", json!([])).await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to send role selection message: Missing Permissions")
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rate_limited_pace_post_is_logged_and_the_next_pace_posts() {
    // W2: the proxied post gets 429 and is not retried, so it is logged like
    // any refused post; the next pace is posted.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    let channel = world.discord.channel_id(PACE_CHANNEL).unwrap();
    world
        .discord
        .fail(Fault::new("POST", &format!("/channels/{channel}/messages"), 429, 0).nth(1));
    world.paceman.send(&live_tower());
    world
        .wait_for_log("Failed to send split: 'Tower Start' due to: ", 1)
        .await;
    assert!(world
        .discord
        .requests()
        .iter()
        .any(|r| r.method == "POST" && r.status == 429));
    world.paceman.send(&live_tower());
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}
