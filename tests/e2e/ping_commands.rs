//! /setup_pings_17: runner-specific (+) roles for the member who runs it.

use serde_json::Value;

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, OWNER_ID, PACE_CHANNEL},
        World,
    },
};

fn pings(action: &str, ign: &str, split: &str, time: Option<i64>) -> Value {
    let mut options = vec![opt("action", action), opt("ign", ign), opt("split", split)];
    // Discord leaves unset optional options out.
    if let Some(time) = time {
        options.push(opt("time", time));
    }
    Value::Array(options)
}

fn added(ign: &str, split: &str, time: u64) -> String {
    format!("Added/Updated pings for runner with ign: '{ign}' for split: '{split}' with time: '{time}m'")
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_pings_adds_updates_and_removes_runner_roles() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0", "*17T9:0+other"])).await;

    // J1: a new role for the runner, given to the member who asked.
    let posts = count_requests(&world, "POST", "/roles");
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "runner", "T", Some(5)),
        &added("runner", "Tower Start", 5),
    )
    .await;
    assert_eq!(count_requests(&world, "POST", "/roles"), posts + 1, "J1");
    assert!(world.discord.role_id("*17T5:0+runner").is_some(), "J1");
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*17T5:0+runner", "Admin"],
        "J1"
    );

    // J2 and D15: the role is tower start under 5:00 for "runner" only, in
    // any letter case. A 0:10 tower start also pings *17T1:0.
    world.wait_for_log("with 3 pace roles", 1).await;
    world.paceman.send(&live_pace(TOWER, ms(0, 10), "Runner"));
    world.paceman.send(&live_pace(TOWER, ms(0, 10), "someone"));
    let runner = world.wait_for_message(PACE_CHANNEL, 1).await;
    let someone = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(
        pinged(&runner),
        ids(&world, &["*17T1:0", "*17T5:0+runner"]),
        "J2: Runner"
    );
    assert_eq!(pinged(&someone), ids(&world, &["*17T1:0"]), "J2: someone");

    // J3: updating swaps the member's role; the old one stays in the guild.
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "runner", "T", Some(7)),
        &added("runner", "Tower Start", 7),
    )
    .await;
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*17T7:0+runner", "Admin"],
        "J3"
    );
    assert!(world.discord.role_id("*17T5:0+runner").is_some(), "J3");

    // J4: an existing role is reused, not created again.
    let posts = count_requests(&world, "POST", "/roles");
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "other", "T", Some(9)),
        &added("other", "Tower Start", 9),
    )
    .await;
    assert_eq!(count_requests(&world, "POST", "/roles"), posts, "J4");
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*17T7:0+runner", "*17T9:0+other", "Admin"],
        "J4"
    );

    // J5: the end split.
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "runner", "EE", Some(5)),
        &added("runner", "Enter End", 5),
    )
    .await;
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        [
            "*17EE5:0+runner",
            "*17T7:0+runner",
            "*17T9:0+other",
            "Admin"
        ],
        "J5"
    );

    // J6, J7 and J9: a time is required, and must be a positive whole number.
    let undefined = format!(
        "{COMMAND_FAILED}failed to setup pings: Parameter 'time' is undefined for 'add_or_update'."
    );
    for (case, time) in [("J6", None), ("J7", Some(0))] {
        let reply = command(
            &world,
            "setup_pings_17",
            pings("add_or_update", "runner", "T", time),
        )
        .await;
        assert_eq!(reply, undefined, "{case}");
    }
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "runner", "T", Some(-1)),
        &format!("{COMMAND_FAILED}failed to setup pings: convert 'time' value to u64"),
    )
    .await;

    // J14: removing deletes the role from the guild.
    command_expect(
        &world,
        "setup_pings_17",
        pings("remove", "other", "T", None),
        "Removed pings for runner with ign: 'other' for split: 'Tower Start'",
    )
    .await;
    assert!(world.discord.role_id("*17T9:0+other").is_none(), "J14");
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*17EE5:0+runner", "*17T7:0+runner", "Admin"],
        "J14"
    );

    // J15: nothing to remove.
    command_expect(
        &world,
        "setup_pings_17",
        pings("remove", "nobody", "T", None),
        &format!("{COMMAND_FAILED}failed to setup pings: get role name for 'remove' action."),
    )
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn private_guild_pings_only_listed_runners() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T1:0"])
            .runner_names("```\nRunner:10/10\ne2e00000000000000000000000000002:10/10\n```"),
    )
    .await;
    // J11: listed as "Runner", asked for as "runner".
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "runner", "T", Some(5)),
        &added("runner", "Tower Start", 5),
    )
    .await;
    // J10 and J12: a runner not listed by name, even one listed by uuid.
    for ign in ["stranger", "uuid_runner"] {
        command_expect(
            &world,
            "setup_pings_17",
            pings("add_or_update", ign, "T", Some(5)),
            &format!(
                "{COMMAND_FAILED}failed to setup pings: Runner with name: '{ign}' not found in guild."
            ),
        )
        .await;
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_reload_keeps_the_last_good_config() {
    // C14: Minecraft names are ASCII, so "*17T5:0+ä" cannot be read and the
    // reload after its GUILD_ROLE_CREATE fails. Paces keep the old config.
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "ä", "T", Some(5)),
        &added("ä", "Tower Start", 5),
    )
    .await;
    world
        .wait_for_log(
            "[ERROR] Failed to parse config for guild: failed to make role data for role: *17T5:0+ä in guild name: PaceMan E2E",
            1,
        )
        .await;
    world.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T1:0"]));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG J8: a time over 255 minutes wraps (300 becomes 44) instead of being refused"]
async fn setup_pings_refuses_times_over_255() {
    let world = World::start(GuildSpec::public()).await;
    let reply = command(
        &world,
        "setup_pings_17",
        pings("add_or_update", "runner", "T", Some(300)),
    )
    .await;
    assert!(
        reply.starts_with(COMMAND_FAILED),
        "an error reply: {reply:?}"
    );
    assert_eq!(pace_roles(&world), Vec::<String>::new(), "no role created");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG J17: /setup_pings_17 matches runner and split by substring"]
async fn setup_pings_matches_runner_and_split_exactly() {
    let world = World::start(GuildSpec::public().roles(&["*17EE5:0+Tom"])).await;
    // Following "abc" must not drop the member's pings for "abcdef".
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "abcdef", "T", Some(5)),
        &added("abcdef", "Tower Start", 5),
    )
    .await;
    command_expect(
        &world,
        "setup_pings_17",
        pings("add_or_update", "abc", "T", Some(6)),
        &added("abc", "Tower Start", 6),
    )
    .await;
    assert_eq!(
        world.discord.member_roles(OWNER_ID),
        ["*17T5:0+abcdef", "*17T6:0+abc", "Admin"],
        "the abcdef role is kept"
    );
    // Tom has end pings only, so there are no tower pings to remove.
    command_expect(
        &world,
        "setup_pings_17",
        pings("remove", "Tom", "T", None),
        &format!("{COMMAND_FAILED}failed to setup pings: get role name for 'remove' action."),
    )
    .await;
    assert!(
        world.discord.role_id("*17EE5:0+Tom").is_some(),
        "the EE role is kept"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG J18: runner pings for igns with digits or \"PB\" never ping (or break the config)"]
async fn setup_pings_works_for_igns_with_digits_or_pb() {
    let world = World::start(GuildSpec::public()).await;
    for ign in ["abc123", "xPBx"] {
        command_expect(
            &world,
            "setup_pings_17",
            pings("add_or_update", ign, "T", Some(5)),
            &added(ign, "Tower Start", 5),
        )
        .await;
    }
    world.wait_for_log("with 2 pace roles", 1).await;
    for (n, ign) in ["abc123", "xPBx"].into_iter().enumerate() {
        world.paceman.send(&live_pace(TOWER, ms(0, 10), ign));
        let ping = world.wait_for_message(PACE_CHANNEL, n + 1).await;
        assert_eq!(
            pinged(&ping),
            ids(&world, &[&format!("*17T5:0+{ign}")]),
            "{ign}"
        );
    }
    world.assert_discord_contract();
}
