//! Private guilds: `/whitelist_115` and `/whitelist_uuid_115` rewrite the
//! config message in #pacemanbot-runner-names-115, the bot reloads it, and
//! `/setup_pings_115` checks it.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, RUNNER_NAMES_CHANNEL},
    Ready, World, CONFIG_LOADED,
};
use crate::util::{
    command, command_error, edited, next_pace, options, pace, pace_roles, pinged, role_ids, UUID,
};

fn whitelist(action: &str, key: (&str, &str), times: &[(&str, i64)]) -> Value {
    let mut pairs = vec![("action", json!(action)), (key.0, json!(key.1))];
    pairs.extend(times.iter().map(|(name, t)| (*name, json!(t))));
    options(&pairs)
}

fn all_splits(t: i64) -> Vec<(&'static str, i64)> {
    [
        "enter_nether",
        "enter_fortress",
        "blind",
        "eye_spy",
        "end_enter",
    ]
    .into_iter()
    .map(|s| (s, t))
    .collect()
}

fn config(world: &World) -> String {
    let messages = world.discord.messages(RUNNER_NAMES_CHANNEL);
    assert_eq!(messages.len(), 1, "one config message");
    messages[0]["content"].as_str().unwrap().to_owned()
}

/// Runs a whitelist command and waits for the reload its edit causes.
async fn update(world: &World, name: &str, options: Value) {
    let loads = world.log_count(CONFIG_LOADED);
    let reply = command(world, name, options).await;
    assert_eq!(reply, "Updated config!", "/{name}");
    world.wait_for_log(CONFIG_LOADED, loads + 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn whitelist_rewrites_the_config_and_the_bot_reloads_it() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F1:0", "*115FPB"])
            .runner_names("```\nCharlie:1/1/1/1/1\nalpha:2/2/2/2/2/9\n```"),
    )
    .await;

    // G07: setup_pings only accepts listed runners in a private guild.
    let pings = |ign: &str| {
        options(&[
            ("action", json!("add_or_update")),
            ("ign", json!(ign)),
            ("split", json!("F")),
            ("time", json!(2)),
        ])
    };
    let reply = command(&world, "setup_pings_115", pings("x")).await;
    assert_eq!(
        reply,
        command_error("failed to setup pings: Runner with name: 'x' not found in guild."),
        "G07"
    );
    // G08: the lookup ignores case.
    let reply = command(&world, "setup_pings_115", pings("ALPHA")).await;
    assert_eq!(
        reply,
        "Added/Updated pings for runner with ign: 'ALPHA' for split: 'Enter Fortress' with time: '2m'",
        "G08"
    );
    assert!(
        pace_roles(&world).contains(&"*115F2:0+ALPHA".to_owned()),
        "G08"
    );

    // H02: add a runner with a finish time; lines are sorted ignoring case.
    let mut times = all_splits(3);
    times.push(("finish", 7));
    update(
        &world,
        "whitelist_115",
        whitelist("add_or_update", ("ign", "Bravo"), &times),
    )
    .await;
    assert_eq!(
        config(&world),
        "```\n\nalpha:2/2/2/2/2/9\nBravo:3/3/3/3/3/7\nCharlie:1/1/1/1/1\n```",
        "H02"
    );
    edited(&world, RUNNER_NAMES_CHANNEL, 1).await;

    // H03: remove a runner.
    update(
        &world,
        "whitelist_115",
        whitelist("remove", ("ign", "Charlie"), &[]),
    )
    .await;
    assert_eq!(
        config(&world),
        "```\n\nalpha:2/2/2/2/2/9\nBravo:3/3/3/3/3/7\n```",
        "H03"
    );

    // H09 and H14: without split options every time is 0, and the reload lets
    // the runner's offline paces post. With PB 0, *115FPB never pings.
    update(
        &world,
        "whitelist_115",
        whitelist("add_or_update", ("ign", "e2e_runner"), &[]),
    )
    .await;
    assert_eq!(
        config(&world),
        "```\n\nalpha:2/2/2/2/2/9\nBravo:3/3/3/3/3/7\ne2e_runner:0/0/0/0/0\n```",
        "H09"
    );
    world.paceman.send(&pace("02-fortress.json"));
    let message = next_pace(&world, 1, "H09/H14").await;
    assert!(
        message["content"].as_str().unwrap().starts_with("⚪ 0:20"),
        "H14"
    );
    assert_eq!(pinged(&message), role_ids(&world, &["*115F1:0"]), "H09");

    // H11 and M09: listed by uuid instead, with PB 10, the same pace posts
    // and pings the PB role.
    update(
        &world,
        "whitelist_115",
        whitelist("remove", ("ign", "e2e_runner"), &[]),
    )
    .await;
    update(
        &world,
        "whitelist_uuid_115",
        whitelist("add_or_update", ("uuid", UUID), &all_splits(10)),
    )
    .await;
    assert_eq!(
        config(&world),
        format!("```\n\nalpha:2/2/2/2/2/9\nBravo:3/3/3/3/3/7\n{UUID}:10/10/10/10/10\n```"),
        "H11"
    );
    world.paceman.send(&pace("02-fortress.json"));
    let message = next_pace(&world, 2, "H11/M09").await;
    assert_eq!(
        pinged(&message),
        role_ids(&world, &["*115F1:0", "*115FPB"]),
        "M09"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG H04: whitelist keys are case-sensitive, so removing 'runner' leaves 'Runner' listed"]
async fn whitelist_remove_ignores_case() {
    let world = World::start(GuildSpec::public().runner_names("```\nRunner:1/1/1/1/1\n```")).await;
    let reply = command(
        &world,
        "whitelist_115",
        whitelist("remove", ("ign", "runner"), &[]),
    )
    .await;
    assert_eq!(reply, "Updated config!");
    let content = config(&world);
    assert!(
        !content.to_lowercase().contains("runner:"),
        "the runner should be removed: {content:?}"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG H10: whitelist times above 255 wrap around (300 becomes 44) instead of being rejected"]
async fn whitelist_rejects_times_above_255() {
    let world = World::start(GuildSpec::public().runner_names("```\nother:1/1/1/1/1\n```")).await;
    let mut times = all_splits(1);
    times[1] = ("enter_fortress", 300);
    let reply = command(
        &world,
        "whitelist_115",
        whitelist("add_or_update", ("ign", "x"), &times),
    )
    .await;
    assert!(
        reply.starts_with("Failed to handle application command interaction: "),
        "expected an error reply, got {reply:?}; config: {:?}",
        config(&world)
    );
    assert_eq!(
        config(&world),
        "```\nother:1/1/1/1/1\n```",
        "config unchanged"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_from_an_empty_runner_names_channel_is_reported() {
    // H05: there is no config to remove the runner from.
    let world = World::build(GuildSpec::public().channel(RUNNER_NAMES_CHANNEL))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(
        &world,
        "whitelist_115",
        whitelist("remove", ("ign", "e2e_runner"), &[]),
    )
    .await;
    assert_eq!(
        reply,
        command_error(&format!(
            "failed to remove names from in guild id: {}",
            world.discord.guild_id()
        ))
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_config_line_is_reported_by_whitelist() {
    // H08: the existing config has a line that does not parse.
    let world = World::build(GuildSpec::public().runner_names("```\nx:1/2\n```"))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(
        &world,
        "whitelist_115",
        whitelist("add_or_update", ("ign", "e2e_runner"), &[]),
    )
    .await;
    assert_eq!(
        reply,
        command_error("failed to parse line contents: 'x:1/2'.")
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_over_2000_characters_is_refused_by_discord() {
    // H13: the new line takes the config past Discord's 2000-character limit,
    // so the edit is refused and the config stays as it was.
    let lines: Vec<String> = (0..90).map(|i| format!("player{i:03}:1/2/3/4/5")).collect();
    let config = format!("```\n{}\n```", lines.join("\n"));
    let world = World::start(GuildSpec::public().runner_names(&config)).await;
    world.discord.strict();
    let long_name = "x".repeat(200);
    let reply = command(
        &world,
        "whitelist_115",
        whitelist("add_or_update", ("ign", long_name.as_str()), &[]),
    )
    .await;
    assert!(
        reply.starts_with(
            "Failed to handle application command interaction: failed to execute command: "
        ),
        "{reply:?}"
    );
    assert!(world
        .discord
        .violations()
        .iter()
        .any(|v| v.contains("over 2000")));
    assert_eq!(
        world.discord.messages(RUNNER_NAMES_CHANNEL)[0]["content"].as_str(),
        Some(config.as_str())
    );
}
