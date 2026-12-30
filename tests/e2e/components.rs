//! The role picker from /send_message, clicked by a member without admin rights.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{Fault, GuildSpec, OWNER_ID, PACE_CHANNEL},
    eventually, fixture, Ready, World, CONFIG_LOADED,
};

const EPHEMERAL: u64 = 1 << 6;
const DEFERRED_CHANNEL_MESSAGE: u64 = 5;
/// One time role per split, so /send_message fills every menu.
const PICKER_ROLES: [&str; 5] = ["*FS3:0", "*SS5:0", "*B7:0", "*E8:0", "*EE9:0"];

/// Runs /send_message and returns the select menu message and the button message.
async fn post_picker(world: &World) -> (Value, Value) {
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Sent message!"
    );
    let menus = world.wait_for_message(PACE_CHANNEL, 1).await;
    let button = world.wait_for_message(PACE_CHANNEL, 2).await;
    (menus, button)
}

fn id(message: &Value) -> &str {
    message["id"].as_str().unwrap()
}

fn menu_ids(message: &Value) -> Vec<&str> {
    message["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["components"][0]["custom_id"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn picker_layout_options_and_other_version_filtering() {
    // SM-01, SM-03, SM-04: PB first, then increasing times; values are ids.
    let world = World::start(GuildSpec::public().roles(&PICKER_ROLES).roles(&[
        "*SS5:3",
        "*SSPB",
        "*SS4:3",
        "*115SS5:0",
        "*17B5:0",
        "*aaB5:0",
    ]))
    .await;
    let (menus, button) = post_picker(&world).await;
    assert_eq!(
        menus["content"],
        "Select roles based on the splits and paces you wish to follow."
    );
    assert_eq!(
        menu_ids(&menus),
        [
            "select_structure1_role",
            "select_structure2_role",
            "select_blind_role",
            "select_eye_spy_role",
            "select_end_enter_role"
        ]
    );
    let expected = [
        (
            "Choose a First Structure Role...",
            vec![("*FS3:0", "Sub 3:00 Structure 1")],
        ),
        (
            "Choose a Second Structure Role...",
            vec![
                ("*SSPB", "PB Pace Structure 2"),
                ("*SS4:3", "Sub 4:30 Structure 2"),
                ("*SS5:0", "Sub 5:00 Structure 2"),
                ("*SS5:3", "Sub 5:30 Structure 2"),
            ],
        ),
        ("Choose a Blind Role...", vec![("*B7:0", "Sub 7:00 Blind")]),
        (
            "Choose an Eye Spy Role...",
            vec![("*E8:0", "Sub 8:00 Eye Spy")],
        ),
        (
            "Choose an End Enter Role...",
            vec![("*EE9:0", "Sub 9:00 End Enter")],
        ),
    ];
    for (row, (placeholder, options)) in
        menus["components"].as_array().unwrap().iter().zip(expected)
    {
        let menu = &row["components"][0];
        assert_eq!(menu["type"], 3);
        assert_eq!(menu["placeholder"], placeholder);
        let expected_options: Vec<Value> = options.iter().map(|(role, label)| json!({"label": label, "value": world.discord.role_id(role).unwrap()})).collect();
        let actual: Vec<Value> = menu["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| json!({"label": o["label"], "value": o["value"]}))
            .collect();
        assert_eq!(actual, expected_options);
    }
    assert_eq!(button["content"], "");
    assert_eq!(menu_ids(&button), ["remove_pmb_roles"]);
    assert_eq!(
        button["components"][0]["components"][0]["label"],
        "Remove ALL PMB Roles"
    );
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 2);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn without_first_structure_the_button_shares_the_menu_message() {
    // SM-02: four populated selects and the remove button fit in five rows.
    let world = World::start(GuildSpec::public().roles(&PICKER_ROLES[1..])).await;
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Sent message!"
    );
    let menus = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        menu_ids(&menus),
        [
            "select_structure2_role",
            "select_blind_role",
            "select_eye_spy_role",
            "select_end_enter_role",
            "remove_pmb_roles"
        ]
    );
    for row in &menus["components"].as_array().unwrap()[..4] {
        assert_eq!(row["components"][0]["options"].as_array().unwrap().len(), 1);
    }
    assert_eq!(
        menus["components"][4]["components"][0]["label"],
        "Remove ALL PMB Roles"
    );
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_keeps_the_splits_pb_subscription() {
    // CMP-03.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*SSPB", "*SS4:3"])
            .member("runner_fan", &["*SSPB", "*SS4:3", "*B7:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let role = world.discord.role_id("*SS5:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_structure2_role", &[&role]);
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Roles updated"
    );
    assert_eq!(
        world.discord.member_roles(&fan),
        ["*B7:0", "*SS5:0", "*SSPB"]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_pb_keeps_time_and_other_split_subscriptions() {
    // CMP-04: selecting PB again also exercises removal and re-addition.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*SSPB", "*BPB"])
            .member("runner_fan", &["*SS5:0", "*BPB"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let role = world.discord.role_id("*SSPB").unwrap();
    for _ in 0..2 {
        let token = world
            .discord
            .select(&fan, id(&menus), "select_structure2_role", &[&role]);
        let log = || world.report();
        assert_eq!(
            world.discord.reply(&token, &log).await["content"],
            "Roles updated"
        );
        assert_eq!(
            world.discord.member_roles(&fan),
            ["*BPB", "*SS5:0", "*SSPB"]
        );
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn every_select_custom_id_replaces_only_its_split() {
    // CMP-05: each member starts with a different time for the target split,
    // plus an unrelated split (avoid the separately documented CMP-06 bug).
    let cases = [
        (
            "fs_fan",
            "select_structure1_role",
            "*FS2:0",
            "*FS3:0",
            "*B7:0",
        ),
        (
            "ss_fan",
            "select_structure2_role",
            "*SS4:0",
            "*SS5:0",
            "*B7:0",
        ),
        ("b_fan", "select_blind_role", "*B6:0", "*B7:0", "*FS3:0"),
        ("e_fan", "select_eye_spy_role", "*E7:0", "*E8:0", "*FS3:0"),
        (
            "ee_fan",
            "select_end_enter_role",
            "*EE8:0",
            "*EE9:0",
            "*E8:0",
        ),
    ];
    let mut spec = GuildSpec::public().roles(&PICKER_ROLES);
    for (fan, _, old, _, unrelated) in cases {
        spec = spec.roles(&[old]).member(fan, &[old, unrelated]);
    }
    let world = World::start(spec).await;
    let (menus, _) = post_picker(&world).await;
    for (fan, custom_id, _, selected, unrelated) in cases {
        let fan = world.discord.user_id(fan);
        let role = world.discord.role_id(selected).unwrap();
        let token = world.discord.select(&fan, id(&menus), custom_id, &[&role]);
        let log = || world.report();
        assert_eq!(
            world.discord.reply(&token, &log).await["content"],
            "Roles updated"
        );
        let mut expected = vec![selected, unrelated];
        expected.sort();
        assert_eq!(world.discord.member_roles(&fan), expected);
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_picker_option_reports_the_missing_role() {
    // CMP-09: the old message still offers the deleted role id.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &["*FS3:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let role = world.discord.role_id("*SS5:0").unwrap();
    let loads = world.log_count(CONFIG_LOADED);
    world.discord.delete_role("*SS5:0");
    world.wait_for_log(CONFIG_LOADED, loads + 1).await;
    let token = world
        .discord
        .select(&fan, id(&menus), "select_structure2_role", &[&role]);
    let log = || world.report();
    assert_eq!(world.discord.reply(&token, &log).await["content"], format!("Failed to handle message component interaction: error while handling interaction: failed to convert role id: {} to role for guild id: {}.", role, world.discord.guild_id()));
    assert_eq!(world.discord.member_roles(&fan), ["*FS3:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_custom_id_gets_an_error_reply() {
    // CMP-10: raw public API models a stale/custom interaction, not a click
    // offered by the current picker (the checked click API rightly refuses it).
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &["*SS5:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (_, button) = post_picker(&world).await;
    let token = world.discord.raw_interaction(
        &fan,
        PACE_CHANNEL,
        json!({"type": 3, "message": button, "data": {"custom_id": "x", "component_type": 2}}),
    );
    let log = || world.report();
    assert_eq!(world.discord.reply(&token, &log).await["content"], "Failed to handle message component interaction: error while handling interaction: unknown custom id: x.");
    assert_eq!(world.discord.member_roles(&fan), ["*SS5:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_who_left_gets_an_error_reply() {
    // The member clicks and leaves at once. The bot still caches them, so it
    // removes their PMB role by REST, which Discord answers with 404 Unknown Member.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &["*SS5:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (_, button) = post_picker(&world).await;
    let token = world
        .discord
        .click_and_leave(&fan, id(&button), "remove_pmb_roles");
    let log = || world.report();
    assert_eq!(world.discord.reply(&token, &log).await["content"],
        "Failed to handle message component interaction: error while handling interaction: Unknown Member");
    assert!(world.discord.requests().iter().any(|r| r.method == "DELETE"
        && r.path.ends_with(&format!(
            "/members/{fan}/roles/{}",
            world.discord.role_id("*SS5:0").unwrap()
        ))
        && r.status == 404));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SM-05: empty split menus are sent with zero options; Discord rejects the picker instead of omitting them or explaining setup"]
async fn empty_splits_are_omitted_or_explained_without_invalid_menus() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world.discord.strict();
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert!(
        !reply["content"]
            .as_str()
            .unwrap()
            .contains("failed to send role selection message"),
        "{reply}"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SM-06: more than 25 options are sent in one select, so Discord rejects the picker"]
async fn many_roles_still_produce_a_usable_picker() {
    let names: Vec<String> = (1..=26).map(|m| format!("*B{m}:0")).collect();
    let roles: Vec<&str> = names.iter().map(String::as_str).collect();
    let world = World::start(
        GuildSpec::public()
            .roles(&["*FS3:0", "*SS5:0", "*E8:0", "*EE9:0"])
            .roles(&roles),
    )
    .await;
    world.discord.strict();
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Sent message!"
    );
    let offered: Vec<String> = world
        .discord
        .messages(PACE_CHANNEL)
        .iter()
        .flat_map(|message| {
            message["components"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|row| {
                    row["components"][0]["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|o| o["value"].as_str().map(str::to_owned))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    for role in roles {
        assert!(
            offered.contains(&world.discord.role_id(role).unwrap()),
            "missing {role}"
        );
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SM-07: malformed roles stop option generation early, nondeterministically producing empty menus rejected by Discord (same validation defect as SM-05)"]
async fn malformed_role_names_report_partial_success() {
    // SM-07: the final error can overwrite the initial success response.
    let world = World::build(GuildSpec::public().roles(&PICKER_ROLES).roles(&["*Mods"]))
        .until(Ready::Connected)
        .start()
        .await;
    let token = world.discord.run_command("send_message", json!([]));
    world
        .wait_for_log("succeded but with some errors:", 1)
        .await;
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction:"),
        "{content}"
    );
    assert!(
        content.contains("succeded but with some errors:")
            && content.contains("failed to get split from role name: '*Mods'"),
        "{content}"
    );
    assert!(!world.discord.messages(PACE_CHANNEL).is_empty());
    // Reporting the bad role must not leave invalid menus behind.
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SM-07: the unknown split is reported now, but option generation stops early and leaves menus Discord rejects"]
async fn unknown_split_letters_are_reported_instead_of_panicking() {
    let world = World::build(GuildSpec::public().roles(&PICKER_ROLES).roles(&["*X5:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction:")
            && content.contains("*X5:0"),
        "{content}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn posting_the_picker_without_send_permission_reports_the_error() {
    // SM-09: error injection matches Discord's SEND_MESSAGES denial.
    let world = World::start(GuildSpec::public().roles(&PICKER_ROLES)).await;
    world
        .discord
        .fail(Fault::new("POST", "/channels/*/messages", 403, 50013));
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction:")
            && content.contains("failed to send role selection message: Missing Permissions"),
        "{content}"
    );
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_remove_button_message_leaves_the_select_message() {
    // SM-10.
    let world = World::start(GuildSpec::public().roles(&PICKER_ROLES)).await;
    world
        .discord
        .fail(Fault::new("POST", "/channels/*/messages", 403, 50013).nth(2));
    let token = world.discord.run_command("send_message", json!([]));
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction:")
            && content.contains("failed to send bastion message: Missing Permissions"),
        "{content}"
    );
    let messages = world.discord.messages(PACE_CHANNEL);
    assert_eq!(messages.len(), 1);
    assert_eq!(menu_ids(&messages[0]).len(), 5);
    assert!(!menu_ids(&messages[0]).contains(&"remove_pmb_roles"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn picker_is_posted_where_the_command_was_run() {
    // SM-11.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .channel("role-pickers"),
    )
    .await;
    let token = world
        .discord
        .run_command_as(OWNER_ID, "role-pickers", "send_message", json!([]));
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Sent message!"
    );
    let menus = world.wait_for_message("role-pickers", 1).await;
    let button = world.wait_for_message("role-pickers", 2).await;
    assert_eq!(menu_ids(&menus).len(), 5);
    assert_eq!(menu_ids(&button), ["remove_pmb_roles"]);
    assert_eq!(
        menus["channel_id"],
        world.discord.channel_id("role-pickers").unwrap()
    );
    assert_eq!(button["channel_id"], menus["channel_id"]);
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_replaces_the_members_other_roles_of_that_split() {
    // CMP-01, CMP-02: the member follows second structures under 4:30 and
    // picks 5:00 instead.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*SS4:3"])
            .member("runner_fan", &["*SS4:3", "*FS3:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let sub_five = world.discord.role_id("*SS5:0").unwrap();

    let token = world
        .discord
        .select(&fan, id(&menus), "select_structure2_role", &[&sub_five]);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    assert_eq!(reply["content"], "Roles updated");
    let callback = &world.discord.interaction_callbacks(&token)[0];
    assert_eq!(callback["type"], DEFERRED_CHANNEL_MESSAGE);
    assert_eq!(
        callback["data"]["flags"].as_u64().unwrap() & EPHEMERAL,
        EPHEMERAL
    );
    // Other splits are untouched.
    assert_eq!(world.discord.member_roles(&fan), ["*FS3:0", "*SS5:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_a_time_role_removes_runner_roles_of_that_split() {
    // CMP-07, confirmed as intended: runner-specific roles of the split go too.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*SS4:0", "*SS5:0+bob"])
            .member("runner_fan", &["*SS5:0+bob"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let sub_four = world.discord.role_id("*SS4:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_structure2_role", &[&sub_four]);
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "Roles updated"
    );
    assert_eq!(world.discord.member_roles(&fan), ["*SS4:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG CMP-06: the Eye Spy prefix *E also matches End Enter roles, so picking *E8:0 removes *EE9:0"]
async fn picking_an_eye_spy_role_keeps_end_enter_roles() {
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .member("runner_fan", &["*EE9:0"]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let eye_spy = world.discord.role_id("*E8:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_eye_spy_role", &[&eye_spy]);
    let log = || world.report();
    world.discord.reply(&token, &log).await;
    assert_eq!(world.discord.member_roles(&fan), ["*E8:0", "*EE9:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_button_drops_every_role_of_this_bot_only() {
    // CMP-08: PB and runner roles go; another version's *115 role stays.
    let world = World::start(
        GuildSpec::public()
            .roles(&PICKER_ROLES)
            .roles(&["*SSPB", "*SS5:0+bob", "*115SS5:0"])
            .member(
                "runner_fan",
                &["*SS5:0", "*SSPB", "*SS5:0+bob", "*115SS5:0"],
            ),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (_, button) = post_picker(&world).await;
    let token = world.discord.click(&fan, id(&button), "remove_pmb_roles");
    let log = || world.report();
    assert_eq!(
        world.discord.reply(&token, &log).await["content"],
        "PaceManBot roles removed"
    );
    assert_eq!(world.discord.member_roles(&fan), ["*115SS5:0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_above_the_bot_cannot_be_given() {
    // CMP-11: Discord refuses to let the bot grant a role above its own.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*FS3:0", "*B7:0", "*E8:0", "*EE9:0"])
            .roles_above_bot(&["*SS5:0"])
            .member("runner_fan", &[]),
    )
    .await;
    let fan = world.discord.user_id("runner_fan");
    let (menus, _) = post_picker(&world).await;
    let sub_five = world.discord.role_id("*SS5:0").unwrap();
    let token = world
        .discord
        .select(&fan, id(&menus), "select_structure2_role", &[&sub_five]);
    let log = || world.report();
    let reply = world.discord.reply(&token, &log).await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle message component interaction:")
            && content.contains("Missing Permissions"),
        "{content:?}"
    );
    assert!(world.discord.member_roles(&fan).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[should_panic(expected = "pace_offline is disabled")]
async fn the_offline_button_on_a_private_pace_cannot_be_clicked() {
    // CARD-06: the Offline badge is a disabled button; Discord's client
    // offers no click, and neither does the harness.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("```\ne2e_runner:10/10/10/10/10\n```")
            .member("runner_fan", &[]),
    )
    .await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    let log = || world.report();
    let card = eventually("the final card", Duration::from_secs(15), &log, || {
        let m = world.discord.messages(PACE_CHANNEL).pop();
        async move { m.filter(|m| !m["edited_timestamp"].is_null()) }
    })
    .await;
    let fan = world.discord.user_id("runner_fan");
    world.discord.click(&fan, id(&card), "pace_offline");
}
