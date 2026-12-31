//! /setup_roles_17, /setup_pb_roles_17, /remove_roles_17, /remove_pb_roles_17
//! and /send_message_17: the roles they leave in the guild and their replies.

use serde_json::{json, Value};

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL},
        subcommand, World,
    },
};

fn setup_roles(split: &str, start: i64, end: i64) -> Value {
    json!([
        opt("split_name", split),
        opt("split_start", start),
        opt("split_end", end)
    ])
}

fn setup_reply(split: &str, start: i64, end: i64) -> String {
    format!(
        "Pace-roles for split name: {split} with lower bound: {start} minutes and upper bound: {end} minutes have been setup!"
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_commands_create_each_role_once() {
    let world = World::start(GuildSpec::public()).await;

    // F2: end_enter 1..2 is a role every 30 seconds from 1:00 to 2:00.
    command_expect(
        &world,
        "setup_roles_17",
        setup_roles("end_enter", 1, 2),
        &setup_reply("end_enter", 1, 2),
    )
    .await;
    assert_eq!(
        pace_roles(&world),
        ["*17EE1:0", "*17EE1:3", "*17EE2:0"],
        "F2"
    );

    // F4: an overlapping rerun does not duplicate *17EE2:0.
    command_expect(
        &world,
        "setup_roles_17",
        setup_roles("end_enter", 2, 3),
        &setup_reply("end_enter", 2, 3),
    )
    .await;
    assert_eq!(
        pace_roles(&world),
        ["*17EE1:0", "*17EE1:3", "*17EE2:0", "*17EE2:3", "*17EE3:0"],
        "F4"
    );

    // F5: start == end is the single role at that minute.
    command_expect(
        &world,
        "setup_roles_17",
        setup_roles("tower_start", 3, 3),
        &setup_reply("tower_start", 3, 3),
    )
    .await;
    // F6: start > end creates only the upper bound, and the reply repeats
    // the bounds as given.
    command_expect(
        &world,
        "setup_roles_17",
        setup_roles("tower_start", 5, 2),
        &setup_reply("tower_start", 5, 2),
    )
    .await;
    let towers: Vec<String> = pace_roles(&world)
        .into_iter()
        .filter(|n| n.starts_with("*17T"))
        .collect();
    assert_eq!(towers, ["*17T2:0", "*17T3:0"], "F5 and F6");

    // G1 and G2: both PB roles, once each however often it runs.
    for _ in 0..2 {
        command_expect(
            &world,
            "setup_pb_roles_17",
            json!([]),
            "PB pace-roles have been setup!",
        )
        .await;
    }
    let names = world.discord.role_names();
    for pb in ["*17TPB", "*17EEPB"] {
        assert_eq!(names.iter().filter(|n| *n == pb).count(), 1, "G2: {pb}");
    }

    // F3: every role the bot creates has its colour, 0x36393F.
    for role in guild_roles(&world).await {
        if role["name"].as_str().unwrap().starts_with("*17") {
            assert_eq!(role["color"], 3553599, "F3: {role}");
        }
    }

    // F7 and E2: a negative bound fails before any role is created, and the
    // error becomes the visible reply.
    let before = pace_roles(&world);
    for (option, start, end) in [("split_start", -1, 1), ("split_end", 0, -1)] {
        command_expect(
            &world,
            "setup_roles_17",
            setup_roles("tower_start", start, end),
            &format!("{COMMAND_FAILED}failed to convert '{option}' into 'u64'."),
        )
        .await;
    }
    assert_eq!(pace_roles(&world), before, "F7 created no roles");
    world
        .wait_for_log(
            "[ERROR] Failed to handle application command interaction: failed to execute command: failed to convert 'split_end' into 'u64'.",
            1,
        )
        .await;

    // K10, changed: a guild without the old runner-names channel gets an empty
    // whitelist, and the first add stores the runner and turns the whitelist on.
    command_expect(
        &world,
        "whitelist_17",
        subcommand(
            "add_or_update",
            vec![
                opt("ign", "runner"),
                opt("tower_start", 9),
                opt("end_enter", 12),
            ],
        ),
        "Updated config!",
    )
    .await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG F8: /setup_roles_17 creates roles past 255 minutes, which no reload can parse"]
async fn setup_roles_refuses_minutes_the_bot_cannot_read() {
    let world = World::start(GuildSpec::public().roles(&["*17T1:0"])).await;
    let reply = command(
        &world,
        "setup_roles_17",
        setup_roles("tower_start", 299, 300),
    )
    .await;
    assert!(
        reply.starts_with(COMMAND_FAILED),
        "an error reply: {reply:?}"
    );
    assert_eq!(pace_roles(&world), ["*17T1:0"], "no role was created");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_commands_delete_only_their_roles() {
    let world = World::start(GuildSpec::public().roles(&[
        "*17T0:3",
        "*17T1:0",
        "*17EE1:0",
        "*17TPB",
        "*17EEPB",
        "*17T5:0+runner",
    ]))
    .await;

    // H1: tower sub roles go; PB, runner and end roles stay.
    command_expect(
        &world,
        "remove_roles_17",
        json!([opt("split_name", "tower_start")]),
        "Removed all roles for split name: tower_start",
    )
    .await;
    assert_eq!(
        pace_roles(&world),
        ["*17EE1:0", "*17EEPB", "*17T5:0+runner", "*17TPB"],
        "H1"
    );
    // H2: the same for end roles.
    command_expect(
        &world,
        "remove_roles_17",
        json!([opt("split_name", "end_enter")]),
        "Removed all roles for split name: end_enter",
    )
    .await;
    assert_eq!(
        pace_roles(&world),
        ["*17EEPB", "*17T5:0+runner", "*17TPB"],
        "H2"
    );

    // H5: nothing left to remove is still a success, without a DELETE.
    let deletes = count_requests(&world, "DELETE", "/roles/");
    command_expect(
        &world,
        "remove_roles_17",
        json!([opt("split_name", "tower_start")]),
        "Removed all roles for split name: tower_start",
    )
    .await;
    assert_eq!(count_requests(&world, "DELETE", "/roles/"), deletes, "H5");

    // C3: each GUILD_ROLE_DELETE reloads the config, so the deleted roles no
    // longer ping. A 0:10 tower start by "runner" would have pinged
    // *17T0:3 and *17T1:0; now only the runner role is left to ping.
    world.wait_for_log("with 3 pace roles", 1).await;
    world.paceman.send(&live_pace(TOWER, ms(0, 10), "runner"));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17T5:0+runner"]), "C3");

    // I1: only the PB roles go.
    command_expect(
        &world,
        "remove_pb_roles_17",
        json!([]),
        "Removed all PB pace-roles!",
    )
    .await;
    assert_eq!(pace_roles(&world), ["*17T5:0+runner"], "I1");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_pb_roles_keeps_a_runner_role_named_like_pb() {
    // I2: "*17T5:0+xPBx" follows runner xPBx; it is not a PB role.
    let world = start_any(GuildSpec::public().roles(&["*17TPB", "*17T5:0+xPBx"])).await;
    command_expect(
        &world,
        "remove_pb_roles_17",
        json!([]),
        "Removed all PB pace-roles!",
    )
    .await;
    assert_eq!(pace_roles(&world), ["*17T5:0+xPBx"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_roles_reports_unparseable_roles_after_removing_the_rest() {
    // H3: "*17 helpers" is not a pace role. The others are still removed,
    // then the reply lists the role it could not read.
    let world = start_any(GuildSpec::public().roles(&["*17T1:0", "*17 helpers"])).await;
    command_expect(
        &world,
        "remove_roles_17",
        json!([opt("split_name", "tower_start")]),
        &format!(
            "{COMMAND_FAILED}succeded but with some errors: failed to extract split from role name: '*17 helpers': failed to capture regex for role name: 'helpers'."
        ),
    )
    .await;
    assert_eq!(pace_roles(&world), ["*17 helpers"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG H4: a *17 role with an unknown split letter or seconds digit >= 26 panics /remove_roles_17"]
async fn remove_roles_reports_roles_with_bad_split_or_seconds() {
    for bad in ["*17X1:0", "*17T0:26"] {
        let world = start_any(GuildSpec::public().roles(&["*17T1:0", bad])).await;
        let reply = command(
            &world,
            "remove_roles_17",
            json!([opt("split_name", "tower_start")]),
        )
        .await;
        assert!(
            reply.starts_with(&format!(
                "{COMMAND_FAILED}succeded but with some errors: failed to extract split from role name: '{bad}'"
            )),
            "{bad}: {reply:?}"
        );
        assert_eq!(pace_roles(&world), [bad]);
        world.assert_discord_contract();
    }
}

fn option_labels(menu: &Value) -> Vec<(String, String)> {
    menu["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["label"].as_str().unwrap().to_owned(),
                o["value"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn send_message_posts_the_role_menu() {
    let world = World::start(GuildSpec::public().roles(&[
        "*17T1:0", "*17T0:3", "*17TPB", "*17EE2:0", "*17EE1:3", "*17EEPB",
    ]))
    .await;
    command_expect(&world, "send_message_17", json!([]), "Sent message!").await;

    // M1: the menu is posted where the command ran.
    let menu = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        menu["content"],
        "Select roles based on the splits and paces you wish to follow."
    );
    let rows = menu["components"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{menu:#}");
    let tower = &rows[0]["components"][0];
    let end = &rows[1]["components"][0];
    let button = &rows[2]["components"][0];
    assert_eq!(tower["custom_id"], "select_tower_start_role");
    assert_eq!(end["custom_id"], "select_end_enter_role");
    assert_eq!(button["type"], 2);
    assert_eq!(button["style"], 1, "primary");
    assert_eq!(button["label"], "Remove ALL PMB Roles");
    assert_eq!(button["custom_id"], "remove_pmb_roles");

    // M2: PB first, then sub roles by time; each value is the role id.
    let id = |n: &str| role_id(&world, n);
    let pair = |label: &str, role: &str| (label.to_owned(), id(role));
    assert_eq!(
        option_labels(tower),
        [
            pair("PB Pace Tower Start", "*17TPB"),
            pair("Sub 0:30 Tower Start", "*17T0:3"),
            pair("Sub 1:00 Tower Start", "*17T1:0"),
        ]
    );
    assert_eq!(
        option_labels(end),
        [
            pair("PB Pace Enter End", "*17EEPB"),
            pair("Sub 1:30 Enter End", "*17EE1:3"),
            pair("Sub 2:00 Enter End", "*17EE2:0"),
        ]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG M5: an unparseable *17 role ends its select menu early, dropping valid roles sorted after it"]
async fn send_message_skips_an_unparseable_role() {
    // M5. Many valid roles make it likely that some sort after the bad one.
    let mut roles = vec!["*17 helpers"];
    let names: Vec<String> = (1..=6)
        .flat_map(|m| [format!("*17T{m}:0"), format!("*17EE{m}:0")])
        .collect();
    roles.extend(names.iter().map(String::as_str));
    let world = start_any(GuildSpec::public().roles(&roles)).await;
    let reply = command_until(&world, "send_message_17", json!([]), "an error", |c| {
        c.starts_with(COMMAND_FAILED)
    })
    .await;
    assert!(
        reply.starts_with(&format!(
            "{COMMAND_FAILED}succeded but with some errors: failed to get split from role name: '*17 helpers': failed to capture regex for role name: 'helpers'."
        )),
        "{reply:?}"
    );
    let menu = world.wait_for_message(PACE_CHANNEL, 1).await;
    let offered = |row: usize| option_labels(&menu["components"][row]["components"][0]).len();
    assert_eq!(
        (offered(0), offered(1)),
        (6, 6),
        "every valid role is offered"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG? M6 (unconfirmed intent): runner (+) roles are offered in the public role menu"]
async fn send_message_does_not_offer_runner_roles() {
    let world =
        World::start(GuildSpec::public().roles(&["*17T1:0", "*17EE1:0", "*17T5:0+runner"])).await;
    command_expect(&world, "send_message_17", json!([]), "Sent message!").await;
    let menu = world.wait_for_message(PACE_CHANNEL, 1).await;
    let tower = option_labels(&menu["components"][0]["components"][0]);
    assert_eq!(
        tower,
        [(
            "Sub 1:00 Tower Start".to_owned(),
            role_id(&world, "*17T1:0")
        )]
    );
    world.assert_discord_contract();
}
