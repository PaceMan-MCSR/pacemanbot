//! Configuration parsing through guild startup and /validate_config.

use serde_json::json;

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    fixture, live, Ready, World, CONFIG_LOADED,
};

async fn validate(world: &World) -> String {
    let token = world.discord.run_command("validate_config", json!([]));
    let log = || world.report();
    world.discord.reply(&token, &log).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn cfg03_vc02_private_config_matches_names_case_insensitively() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("```\nE2E_Runner:1/1/1/1/1\n```"),
    )
    .await;
    let pace = world.discord.channel_id(PACE_CHANNEL).unwrap();
    assert_eq!(
        validate(&world).await,
        format!("Config validation successful! Bot will send paces in <#{pace}>.")
    );
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message("pacemanbot", 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cfg02_sixth_field_limits_finishes() {
    let world = World::start(GuildSpec::public().runner_names("e2e_runner:1/1/1/1/1/9")).await;
    let mut finish = fixture("1.16.1/07-completion.json");
    finish["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["igt"] = json!(539999);
    world.paceman.send(&finish);
    world.wait_for_message("pacemanbot", 1).await;
    finish["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["igt"] = json!(540000);
    world.paceman.send(&finish);
    world
        .wait_for_log("finish time is above the defined amount", 1)
        .await;
    assert_eq!(world.discord.messages("pacemanbot").len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn cfg04_to_07_vc05_invalid_runner_lines_are_reported() {
    for (line, expected) in [
        ("a:1/2/3/4", "failed to parse line contents: 'a:1/2/3/4'."),
        (
            "a:1/2/3/4/5/6/7",
            "failed to parse line contents: 'a:1/2/3/4/5/6/7'.",
        ),
        (
            "a 1/2/3/4/5",
            "failed to parse line contents: 'a1/2/3/4/5'.",
        ),
        (
            "a:b:1/2/3/4/5",
            "failed to parse line contents: 'a:b:1/2/3/4/5'.",
        ),
        (
            "a:1//3/4/5",
            "failed to parse to u8 due to: cannot parse integer from empty string",
        ),
        (
            "a:x/2/3/4/5",
            "failed to parse to u8 due to: invalid digit found in string",
        ),
        (
            "a:256/2/3/4/5",
            "failed to parse to u8 due to: number too large to fit in target type",
        ),
        (
            "```text\na:1/2/3/4/5\n```",
            "failed to parse line contents: '```text'.",
        ),
    ] {
        let world = World::build(GuildSpec::public().runner_names(line))
            .until(Ready::Connected)
            .start()
            .await;
        world
            .wait_for_log("Failed to parse config for guild", 1)
            .await;
        // The automatic import failed, so the reply points at /migrate.
        assert_eq!(
            validate(&world).await,
            format!("Error: {expected} Run /migrate to import what can be read."),
            "line: {line}"
        );
        world.assert_discord_contract();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cfg09_vc06_bad_role_is_reported() {
    for (role, detail) in [
        ("*Mods", "failed to capture regex"),
        ("*SS300:0", "number too large to fit"),
    ] {
        let world = World::build(GuildSpec::public().roles(&[role]))
            .until(Ready::Connected)
            .start()
            .await;
        world
            .wait_for_log("Failed to parse config for guild", 1)
            .await;
        let reply = validate(&world).await;
        assert!(reply.starts_with(&format!("Error: failed to make role data for role: {role} in guild name: PaceMan E2E due to:")), "{reply}");
        assert!(reply.contains(detail), "{reply}");
        world.assert_discord_contract();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG B3: unknown split names panic instead of returning a validation error"]
async fn vc07_unknown_role_split_returns_error() {
    let world = World::build(GuildSpec::public().roles(&["*X5:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = validate(&world).await;
    assert!(
        reply.starts_with("Error: failed to make role data for role: *X5:0"),
        "{reply}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cfg08_cfg10_role_seconds_and_spaces_are_parsed() {
    let world = World::start(GuildSpec::public().roles(&["*SS1:3", "*SS1:5", "*SS 5:0"])).await;
    let mut pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
    pace["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["igt"] = json!(90000);
    world.paceman.send(&pace);
    let msg = world.wait_for_message("pacemanbot", 1).await;
    let roles = msg["mention_roles"].as_array().unwrap();
    assert!(!roles.contains(&json!(world.discord.role_id("*SS1:3").unwrap())));
    assert!(roles.contains(&json!(world.discord.role_id("*SS1:5").unwrap())));
    assert!(roles.contains(&json!(world.discord.role_id("*SS 5:0").unwrap())));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn vc04_empty_runner_names_channel_is_a_private_empty_whitelist() {
    // VC-04, changed: an empty runner-names channel imports as a private
    // guild with no runners; there is no config message to fail on.
    let world = World::build(GuildSpec::public().channel(RUNNER_NAMES_CHANNEL))
        .until(Ready::Connected)
        .start()
        .await;
    world.wait_for_log(CONFIG_LOADED, 1).await;
    assert_eq!(
        validate(&world).await,
        format!(
            "Config validation successful! Bot will send paces in <#{}>.",
            world.discord.channel_id(PACE_CHANNEL).unwrap()
        )
    );
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}
