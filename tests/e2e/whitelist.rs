//! /whitelist_17 and /whitelist_uuid_17: the runner-names config message of
//! a private guild, and the paces it lets through.

use serde_json::{json, Value};

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
        World, CONFIG_LOADED,
    },
};

const UPDATED: &str = "Updated config!";

fn whitelist(action: &str, ign: &str, splits: &[(&str, i64)]) -> Value {
    let mut options = vec![opt("action", action), opt("ign", ign)];
    options.extend(splits.iter().map(|(name, v)| opt(name, *v)));
    Value::Array(options)
}

fn config(world: &World) -> String {
    let messages = world.discord.messages(RUNNER_NAMES_CHANNEL);
    assert_eq!(messages.len(), 1, "one config message: {messages:#?}");
    messages[0]["content"].as_str().unwrap().to_owned()
}

/// The config message as the bot writes it: one `name:t/e[/f]` per line,
/// sorted case-insensitively.
fn written(lines: &[&str]) -> String {
    let body: String = lines.iter().map(|l| format!("\n{l}")).collect();
    format!("```\n{body}\n```")
}

#[tokio::test(flavor = "multi_thread")]
async fn whitelist_edits_the_config_message_and_the_next_pace_follows_it() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17TPB"])
            .runner_names("```\nc_runner:5/5\n```"),
    )
    .await;

    // P5: b_runner is not listed yet, so the guild skips their pace.
    world
        .paceman
        .send(&pace(TOWER, ms(8, 30), "b_runner", None));
    world
        .wait_for_log(
            "Skipping guild because player name: b_runner is not in the runners channel for guild name: PaceMan E2E",
            1,
        )
        .await;
    flush_feed(&world).await;
    assert_posts(&world, 0, "P5");

    // K1: the bot rewrites its config message.
    let loads = world.log_count(CONFIG_LOADED);
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "b_runner",
            &[("tower_start", 9), ("end_enter", 12)],
        ),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world),
        written(&["b_runner:9/12", "c_runner:5/5"]),
        "K1"
    );

    // C6 and K2: the edit reloads the config, and b_runner's 8:30 tower start
    // is under their new 9 minute PB.
    world.wait_for_log(CONFIG_LOADED, loads + 1).await;
    world
        .paceman
        .send(&pace(TOWER, ms(8, 30), "b_runner", None));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17TPB"]), "K2");
    assert!(
        ping["content"]
            .as_str()
            .unwrap()
            .starts_with("⚪ 8:30 - Tower Start bˍrunner\n"),
        "K2: {ping}"
    );

    // K3: a finish limit is a third number.
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "A_runner",
            &[("tower_start", 9), ("end_enter", 12), ("finish", 15)],
        ),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world),
        written(&["A_runner:9/12/15", "b_runner:9/12", "c_runner:5/5"]),
        "K3"
    );

    // K4: removing drops the line.
    command_expect(
        &world,
        "whitelist_17",
        whitelist("remove", "c_runner", &[]),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world),
        written(&["A_runner:9/12/15", "b_runner:9/12"]),
        "K4"
    );

    // K5: removing a runner who is not listed changes nothing.
    command_expect(
        &world,
        "whitelist_17",
        whitelist("remove", "nobody", &[]),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world),
        written(&["A_runner:9/12/15", "b_runner:9/12"]),
        "K5"
    );

    // K9: a negative time is refused and the message is left alone.
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "d_runner",
            &[("tower_start", -1), ("end_enter", 12)],
        ),
        &format!("{COMMAND_FAILED}failed to parse u64 for tower start option."),
    )
    .await;
    assert_eq!(
        config(&world),
        written(&["A_runner:9/12/15", "b_runner:9/12"]),
        "K9"
    );

    // K14: a runner listed by uuid is posted whatever their nickname.
    let uuid = "e2e00000000000000000000000000003";
    let loads = world.log_count(CONFIG_LOADED);
    command_expect(
        &world,
        "whitelist_uuid_17",
        json!([
            opt("action", "add_or_update"),
            opt("uuid", uuid),
            opt("tower_start", 10),
            opt("end_enter", 10)
        ]),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world),
        written(&[
            "A_runner:9/12/15",
            "b_runner:9/12",
            &format!("{uuid}:10/10")
        ]),
        "K14"
    );
    world.wait_for_log(CONFIG_LOADED, loads + 1).await;
    let mut by_uuid = pace(TOWER, ms(0, 10), "renamed", None);
    by_uuid["user"]["uuid"] = json!(uuid);
    world.paceman.send(&by_uuid);
    let ping = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17TPB"]), "K14");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG? K6 (unconfirmed intent): /whitelist_17 matches names case-sensitively, unlike the config"]
async fn whitelist_matches_names_in_any_case() {
    let world = World::start(GuildSpec::public().runner_names("```\nRunner:10/10\n```")).await;
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "runner",
            &[("tower_start", 9), ("end_enter", 9)],
        ),
        UPDATED,
    )
    .await;
    let content = config(&world);
    let lines: Vec<&str> = content
        .lines()
        .filter(|l| l.to_lowercase().starts_with("runner:"))
        .collect();
    assert_eq!(lines.len(), 1, "add replaces Runner: {content:?}");
    assert!(lines[0].ends_with(":9/9"), "{content:?}");
    command_expect(
        &world,
        "whitelist_17",
        whitelist("remove", "RUNNER", &[]),
        UPDATED,
    )
    .await;
    assert_eq!(config(&world), written(&[]), "remove matches runner");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG K7: /whitelist_17 add without split times writes 0/0 instead of failing"]
async fn whitelist_add_requires_split_times() {
    let world = World::start(GuildSpec::public().runner_names("```\nrunner:10/10\n```")).await;
    let reply = command(
        &world,
        "whitelist_17",
        whitelist("add_or_update", "other", &[]),
    )
    .await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to get value for first structure option.")
    );
    assert_eq!(config(&world), "```\nrunner:10/10\n```");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG K8: /whitelist_17 split times over 255 wrap (300 becomes 44) instead of being refused"]
async fn whitelist_refuses_times_over_255() {
    let world = World::start(GuildSpec::public().runner_names("```\nrunner:10/10\n```")).await;
    let reply = command(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "other",
            &[("tower_start", 300), ("end_enter", 10)],
        ),
    )
    .await;
    assert!(
        reply.starts_with(COMMAND_FAILED),
        "an error reply: {reply:?}"
    );
    assert_eq!(config(&world), "```\nrunner:10/10\n```");
    world.assert_discord_contract();
}
