//! Guild configs the bot cannot read: malformed runner-names lines and `*17`
//! roles that are not pace roles. One bad entry fails the whole config.

use serde_json::json;

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
        subcommand, World, CONFIG_LOADED,
    },
};

/// Starts a world whose config must fail to load with `error`, and checks
/// that /validate_config_17 shows the same error.
async fn start_failing(spec: GuildSpec, error: &str) -> World {
    start_failing_with(spec, error, &format!("Error: {error}")).await
}

/// `start_failing` for a reply that differs from the logged error, such as the
/// `/migrate_17` hint of an import that failed.
async fn start_failing_with(spec: GuildSpec, error: &str, reply: &str) -> World {
    let world = start_any(spec).await;
    world
        .wait_for_log(&format!("[ERROR] {CONFIG_FAILED} {error}"), 1)
        .await;
    assert_eq!(world.log_count(CONFIG_LOADED), 0, "{error}");
    // L3
    command_expect(&world, "validate_config_17", json!([]), reply).await;
    world
}

/// Added to the error of a failed import: where the admin can retry it.
const MIGRATE_HINT: &str = " Run /migrate_17 to import what can be read.";

/// No guild is loaded, so a pace that would ping is not posted.
async fn assert_no_pace(world: &World, nickname: &str) {
    world
        .paceman
        .send(&pace(TOWER, ms(0, 10), nickname, Some(nickname)));
    flush_feed(world).await;
    assert_posts(world, 0, "no guild config is loaded");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_runner_line_fails_the_config() {
    // D5, L3: each line after the valid "ok:10/10".
    let cases = [
        ("name", "failed to parse line contents: 'name'."),
        ("name:10", "failed to parse line contents: 'name:10'."),
        (
            "name:1/2/3/4",
            "failed to parse line contents: 'name:1/2/3/4'.",
        ),
        (
            "name:a/1",
            "failed to parse to u8 due to: invalid digit found in string",
        ),
        (
            "name:300/10",
            "failed to parse to u8 due to: number too large to fit in target type",
        ),
        ("a:b:1/2", "failed to parse line contents: 'a:b:1/2'."),
    ];
    for (i, (line, error)) in cases.into_iter().enumerate() {
        let content = format!("```\nok:10/10\n{line}\n```");
        let world = start_failing_with(
            GuildSpec::public()
                .roles(&["*17T1:0"])
                .runner_names(&content),
            error,
            &format!("Error: {error}{MIGRATE_HINT}"),
        )
        .await;
        if i == 0 {
            assert_no_pace(&world, "ok").await;
            // K13: /whitelist_17 refuses to rewrite a config it cannot read.
            command_expect(
                &world,
                "whitelist_17",
                subcommand(
                    "add_or_update",
                    vec![
                        opt("ign", "other"),
                        opt("tower_start", 9),
                        opt("end_enter", 9),
                    ],
                ),
                &format!("{COMMAND_FAILED}{error}{MIGRATE_HINT}"),
            )
            .await;
            let messages = world.discord.messages(RUNNER_NAMES_CHANNEL);
            assert_eq!(messages.len(), 1);
            assert_eq!(messages[0]["content"], content.as_str(), "K13: untouched");
            assert!(messages[0]["edited_timestamp"].is_null(), "K13: untouched");
            // J13: /setup_pings_17 reads the config first.
            command_expect(
                &world,
                "setup_pings_17",
                json!([
                    opt("action", "add_or_update"),
                    opt("ign", "ok"),
                    opt("split", "T"),
                    opt("time", 5)
                ]),
                &format!("{COMMAND_FAILED}{error}{MIGRATE_HINT}"),
            )
            .await;
            assert_eq!(pace_roles(&world), ["*17T1:0"], "J13 created no role");
        }
        world.assert_discord_contract();
    }
}

fn role_error(role: &str, why: &str) -> String {
    format!("failed to make role data for role: {role} in guild name: {GUILD_NAME} due to: {why}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_star_17_role_that_is_not_a_pace_role_is_reported_and_left_out() {
    let cases = [
        // D8
        (
            "*17 helpers",
            "failed to extract split from role name: *17 helpers due to: failed to capture regex for role name: 'helpers'.",
        ),
        (
            "*17Tfoo",
            "failed to extract split from role name: *17Tfoo due to: failed to capture regex for role name: 'Tfoo'.",
        ),
        // D11: minutes are a u8.
        (
            "*17T300:0",
            "failed to extract split from role name: *17T300:0 due to: number too large to fit in target type",
        ),
        // D14
        ("*17PB", "failed to extract split from pb role name: *17PB."),
        ("*17XPB", "failed to extract split from pb role name: *17XPB."),
    ];
    for (i, (role, why)) in cases.into_iter().enumerate() {
        let error = role_error(role, why);
        let world = start_any(GuildSpec::public().roles(&["*17T1:0", role])).await;
        world
            .wait_for_log(&format!("[ERROR] {CONFIG_FAILED} {error}"), 1)
            .await;
        // The other role still loads.
        world.wait_for_log("with 1 pace roles", 1).await;
        command_expect(
            &world,
            "validate_config_17",
            json!([]),
            &format!("Error: {error}"),
        )
        .await;
        if i == 0 {
            // J13
            command_expect(
                &world,
                "setup_pings_17",
                json!([
                    opt("action", "add_or_update"),
                    opt("ign", "runner"),
                    opt("split", "T"),
                    opt("time", 5)
                ]),
                &format!("{COMMAND_FAILED}{error}"),
            )
            .await;
        }
        world.assert_discord_contract();
    }
}

/// Intended: the bot reports the role it cannot read and keeps running.
async fn assert_rejected(role: &str) {
    let world = start_any(GuildSpec::public().roles(&["*17T1:0", role])).await;
    let seen = wait_for_any_log(&world, &[CONFIG_FAILED, "panicked at"]).await;
    assert_eq!(seen, CONFIG_FAILED, "{role}\n\n{}", world.bot.log());
    assert!(
        world.bot.log().contains(&format!(
            "{CONFIG_FAILED} failed to make role data for role: {role} in guild name: {GUILD_NAME}"
        )),
        "{role}\n\n{}",
        world.bot.log()
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_split_letters_are_reported() {
    for role in ["*17X1:0", "*17t1:0"] {
        assert_rejected(role).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG D10: a role seconds digit >= 26 overflows u8 and panics the config load"]
async fn seconds_digits_that_overflow_are_reported() {
    assert_rejected("*17T0:26").await;
}

/// Intended: every runner role loads, and pings its runner's 0:10 tower start.
async fn assert_runner_roles_ping(runners: &[&str]) {
    let roles: Vec<String> = runners.iter().map(|r| format!("*17T5:0+{r}")).collect();
    let names: Vec<&str> = roles.iter().map(String::as_str).collect();
    let world = start_any(GuildSpec::public().roles(&names)).await;
    assert_eq!(
        wait_for_any_log(&world, &[CONFIG_LOADED, CONFIG_FAILED, "panicked at"]).await,
        CONFIG_LOADED,
        "{}",
        world.bot.log()
    );
    for (n, (runner, role)) in runners.iter().zip(&names).enumerate() {
        world.paceman.send(&live_pace(TOWER, ms(0, 10), runner));
        let ping = world.wait_for_message(PACE_CHANNEL, n + 1).await;
        assert_eq!(pinged(&ping), ids(&world, &[role]), "{runner}");
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG D16: runner role names are cut at the first digit, or fail the config"]
async fn runner_roles_for_names_with_digits() {
    assert_runner_roles_ping(&["abc123", "1abc", "123"]).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG D17: a runner role whose name contains \"PB\" is read as a PB role and fails the config"]
async fn runner_roles_for_names_containing_pb() {
    assert_runner_roles_ping(&["xPBx"]).await;
}
