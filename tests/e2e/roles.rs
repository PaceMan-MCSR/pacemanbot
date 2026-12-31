//! Commands that manage pace roles: their registered schema, setup and
//! removal, and the role picker message.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, GUILD_ID, PACE_CHANNEL},
    Ready, World, CONFIG_LOADED,
};
use crate::util::{
    by, command, command_error, components, guild_roles, next_pace, options, pace, pace_roles,
    pinged, request_count, role_ids, streamed,
};

const SPLIT_PARAMS: [&str; 5] = [
    "enter_nether",
    "enter_fortress",
    "blind",
    "eye_spy",
    "end_enter",
];

/// (name, type, required, choice values) for each option of a command.
fn schema(command: &Value) -> Vec<(String, u64, bool, Vec<String>)> {
    command["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            let choices = o["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| c["value"].as_str().unwrap().to_owned())
                .collect();
            (
                o["name"].as_str().unwrap().to_owned(),
                o["type"].as_u64().unwrap(),
                o["required"].as_bool().unwrap_or(false),
                choices,
            )
        })
        .collect()
}

fn opt(
    name: &str,
    kind: u64,
    required: bool,
    choices: &[&str],
) -> (String, u64, bool, Vec<String>) {
    (
        name.to_owned(),
        kind,
        required,
        choices.iter().map(|c| c.to_string()).collect(),
    )
}

fn setup_roles(split: &str, start: i64, end: i64) -> Value {
    options(&[
        ("split_name", json!(split)),
        ("split_start", json!(start)),
        ("split_end", json!(end)),
    ])
}

fn setup_roles_reply(split: &str, start: i64, end: i64) -> String {
    format!("Pace-roles for split name: {split} with lower bound: {start} minutes and upper bound: {end} minutes have been setup!")
}

fn role_posts(world: &World) -> usize {
    request_count(world, "POST", &format!("/api/v10/guilds/{GUILD_ID}/roles"))
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_commands_create_roles_and_the_picker_lists_them() {
    let world = World::start(GuildSpec::public()).await;

    // A02: the registered options, as each command declares them.
    let commands = world.discord.commands();
    let find = |name: &str| {
        let c = commands.iter().find(|c| c["name"] == name).unwrap();
        schema(c)
    };
    let action = opt("action", 3, true, &["add_or_update", "remove"]);
    let times = |o: &mut Vec<_>| {
        for name in [
            "enter_nether",
            "enter_fortress",
            "blind",
            "eye_spy",
            "end_enter",
            "finish",
        ] {
            o.push(opt(name, 4, false, &[]));
        }
    };
    // /whitelist_115 is made of subcommands; the splits belong to add_or_update.
    let subschema = |parent: &str, sub: &str| {
        let c = commands.iter().find(|c| c["name"] == parent).unwrap();
        let s = c["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["name"] == sub)
            .unwrap();
        schema(s)
    };
    let mut add_or_update = vec![opt("ign", 3, true, &[])];
    times(&mut add_or_update);
    assert_eq!(
        find("whitelist_115"),
        [
            opt("add_or_update", 1, false, &[]),
            opt("remove", 1, false, &[]),
            opt("list", 1, false, &[]),
            opt("enable", 1, false, &[]),
            opt("disable", 1, false, &[]),
        ],
        "A02 /whitelist_115"
    );
    assert_eq!(
        subschema("whitelist_115", "add_or_update"),
        add_or_update,
        "A02 /whitelist_115 add_or_update"
    );
    assert_eq!(
        subschema("whitelist_115", "remove"),
        [opt("ign", 3, true, &[])],
        "A02 /whitelist_115 remove"
    );
    let mut whitelist_uuid = vec![action.clone(), opt("uuid", 3, true, &[])];
    times(&mut whitelist_uuid);
    for (name, expected) in [
        ("send_message_115", vec![]),
        ("setup_pb_roles_115", vec![]),
        ("remove_pb_roles_115", vec![]),
        ("validate_config_115", vec![]),
        (
            "setup_roles_115",
            vec![
                opt("split_name", 3, true, &SPLIT_PARAMS),
                opt("split_start", 4, true, &[]),
                opt("split_end", 4, true, &[]),
            ],
        ),
        (
            "remove_roles_115",
            vec![opt("split_name", 3, true, &SPLIT_PARAMS)],
        ),
        (
            "setup_pings_115",
            vec![
                action.clone(),
                opt("ign", 3, true, &[]),
                opt("split", 3, true, &["NE", "F", "B", "E", "EE"]),
                opt("time", 4, false, &[]),
            ],
        ),
        ("whitelist_uuid_115", whitelist_uuid),
    ] {
        assert_eq!(find(name), expected, "A02 /{name}");
    }

    // B19: a new GUILD_CREATE registers the same 12 commands again.
    world.discord.drop_gateway();
    world.wait_for_log(CONFIG_LOADED, 2).await;
    let puts = request_count(
        &world,
        "PUT",
        &format!(
            "/api/v10/applications/{}/guilds/{GUILD_ID}/commands",
            crate::harness::discord::APP_ID
        ),
    );
    assert_eq!(puts, 2, "B19");
    assert_eq!(world.discord.commands().len(), 12, "B19");

    // F01: one PB role per split.
    let pb = ["*115BPB", "*115EEPB", "*115EPB", "*115FPB", "*115NEPB"];
    let reply = command(&world, "setup_pb_roles_115", json!([])).await;
    assert_eq!(reply, "PB pace-roles have been setup!", "F01");
    assert_eq!(pace_roles(&world), pb, "F01");
    // F02: running it again creates nothing.
    let posts = role_posts(&world);
    let reply = command(&world, "setup_pb_roles_115", json!([])).await;
    assert_eq!(reply, "PB pace-roles have been setup!", "F02");
    assert_eq!(pace_roles(&world), pb, "F02");
    assert_eq!(role_posts(&world), posts, "F02");

    // E02: each split gets its prefix.
    for (split, role) in [
        ("enter_nether", "*115NE1:0"),
        ("blind", "*115B1:0"),
        ("eye_spy", "*115E1:0"),
        ("end_enter", "*115EE1:0"),
    ] {
        let reply = command(&world, "setup_roles_115", setup_roles(split, 1, 1)).await;
        assert_eq!(reply, setup_roles_reply(split, 1, 1), "E02 {split}");
        assert!(pace_roles(&world).contains(&role.to_owned()), "E02 {role}");
    }

    // E04: start == end creates one role. E05: start > end creates only the
    // end role, and the reply still names both bounds.
    for (start, end, created) in [(3, 3, "*115F3:0"), (5, 2, "*115F2:0")] {
        let before = pace_roles(&world);
        let reply = command(
            &world,
            "setup_roles_115",
            setup_roles("enter_fortress", start, end),
        )
        .await;
        assert_eq!(
            reply,
            setup_roles_reply("enter_fortress", start, end),
            "E04/E05"
        );
        let new: Vec<String> = pace_roles(&world)
            .into_iter()
            .filter(|r| !before.contains(r))
            .collect();
        assert_eq!(new, [created], "E04/E05 {start}..{end}");
    }

    // E03: 1..2 creates 1:00 and 1:30 but reuses 2:00; a re-run creates nothing.
    let posts = role_posts(&world);
    command(
        &world,
        "setup_roles_115",
        setup_roles("enter_fortress", 1, 2),
    )
    .await;
    assert_eq!(role_posts(&world), posts + 2, "E03 first run");
    let reply = command(
        &world,
        "setup_roles_115",
        setup_roles("enter_fortress", 1, 2),
    )
    .await;
    assert_eq!(reply, setup_roles_reply("enter_fortress", 1, 2), "E03");
    assert_eq!(role_posts(&world), posts + 2, "E03 re-run");
    let fortress: Vec<String> = pace_roles(&world)
        .into_iter()
        .filter(|r| r.starts_with("*115F"))
        .collect();
    assert_eq!(
        fortress,
        ["*115F1:0", "*115F1:3", "*115F2:0", "*115F3:0", "*115FPB"],
        "E03: no duplicates"
    );

    // E06: a negative bound is rejected.
    let reply = command(
        &world,
        "setup_roles_115",
        setup_roles("enter_fortress", -1, 2),
    )
    .await;
    assert_eq!(
        reply,
        command_error("failed to convert 'split_start' into 'u64'."),
        "E06"
    );

    // E07: every pace role gets the bot's role colour, 0x36393F.
    for role in guild_roles(&world).await {
        if role["name"].as_str().unwrap().starts_with("*115") {
            assert_eq!(role["color"], 0x36393F, "E07 {}", role["name"]);
        }
    }

    // D01: the role picker, posted where the command ran.
    let reply = command(&world, "send_message_115", json!([])).await;
    assert_eq!(reply, "Sent message!", "D01");
    let messages = world.discord.messages(PACE_CHANNEL);
    assert_eq!(messages.len(), 2, "D01: picker and button");
    let picker = &messages[0];
    assert_eq!(
        picker["content"], "Select roles based on the splits and paces you wish to follow.",
        "D01"
    );
    let rows = picker["components"].as_array().unwrap();
    assert_eq!(rows.len(), 5, "D01: one row per split");
    let menus: Vec<(Value, Value)> = rows
        .iter()
        .map(|row| {
            assert_eq!(row["type"], 1);
            let menu = &row["components"][0];
            assert_eq!(menu["type"], 3, "D01: select menu");
            (menu["custom_id"].clone(), menu["placeholder"].clone())
        })
        .collect();
    assert_eq!(
        menus,
        [
            (
                json!("select_enter_nether_role"),
                json!("Choose a Enter Nether Role...")
            ),
            (
                json!("select_enter_fortress_role"),
                json!("Choose a Enter Fortress Role...")
            ),
            (json!("select_blind_role"), json!("Choose a Blind Role...")),
            (
                json!("select_eye_spy_role"),
                json!("Choose an Eye Spy Role...")
            ),
            (
                json!("select_end_enter_role"),
                json!("Choose an End Enter Role...")
            ),
        ],
        "D01"
    );
    let button = &messages[1];
    let parts = components(&button["components"]);
    let buttons: Vec<&Value> = parts.iter().filter(|c| c["type"] == 2).collect();
    assert_eq!(buttons.len(), 1, "D01");
    assert_eq!(buttons[0]["label"], "Remove ALL PMB Roles", "D01");
    assert_eq!(buttons[0]["custom_id"], "remove_pmb_roles", "D01");
    assert_eq!(buttons[0]["style"], 1, "D01: primary");

    // D02: PB first, then by time; each option's value is the role id.
    let id = |n: &str| world.discord.role_id(n).unwrap();
    let options_of = |row: usize| -> Vec<(Value, Value)> {
        rows[row]["components"][0]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (o["label"].clone(), o["value"].clone()))
            .collect()
    };
    assert_eq!(
        options_of(1),
        [
            (json!("PB Pace Enter Fortress"), json!(id("*115FPB"))),
            (json!("Sub 1:00 Enter Fortress"), json!(id("*115F1:0"))),
            (json!("Sub 1:30 Enter Fortress"), json!(id("*115F1:3"))),
            (json!("Sub 2:00 Enter Fortress"), json!(id("*115F2:0"))),
            (json!("Sub 3:00 Enter Fortress"), json!(id("*115F3:0"))),
        ],
        "D02"
    );
    for (row, split, prefix) in [
        (0, "Enter Nether", "NE"),
        (2, "First Portal", "B"),
        (3, "Enter Stronghold", "E"),
        (4, "Enter End", "EE"),
    ] {
        assert_eq!(
            options_of(row),
            [
                (
                    json!(format!("PB Pace {split}")),
                    json!(id(&format!("*115{prefix}PB")))
                ),
                (
                    json!(format!("Sub 1:00 {split}")),
                    json!(id(&format!("*115{prefix}1:0")))
                ),
            ],
            "D02 row {row}"
        );
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_commands_delete_only_their_roles() {
    let world = World::start(GuildSpec::public().roles(&[
        "*115FPB",
        "*115BPB",
        "*115F1:0",
        "*115F0:3",
        "*115E1:0",
        "*115EE1:0",
        "*115F5:0+runner",
    ]))
    .await;

    // F03: PB roles go; timed and runner roles stay. Each delete reloads.
    let reply = command(&world, "remove_pb_roles_115", json!([])).await;
    assert_eq!(reply, "Removed all PB pace-roles!", "F03");
    assert_eq!(
        pace_roles(&world),
        [
            "*115E1:0",
            "*115EE1:0",
            "*115F0:3",
            "*115F1:0",
            "*115F5:0+runner"
        ],
        "F03"
    );
    world.wait_for_log("with 5 pace roles", 1).await;

    // F05: one split's timed roles go; runner roles and other splits stay.
    let reply = command(
        &world,
        "remove_roles_115",
        options(&[("split_name", json!("enter_fortress"))]),
    )
    .await;
    assert_eq!(
        reply, "Removed all roles for split name: enter_fortress",
        "F05"
    );
    assert_eq!(
        pace_roles(&world),
        ["*115E1:0", "*115EE1:0", "*115F5:0+runner"],
        "F05"
    );

    // F06: Eye Spy does not take End Enter roles with it.
    let reply = command(
        &world,
        "remove_roles_115",
        options(&[("split_name", json!("eye_spy"))]),
    )
    .await;
    assert_eq!(reply, "Removed all roles for split name: eye_spy", "F06");
    assert_eq!(pace_roles(&world), ["*115EE1:0", "*115F5:0+runner"], "F06");
    world.wait_for_log("with 2 pace roles", 1).await;

    // B05: the deleted roles no longer ping; *115F1:0 and *115F0:3 would have.
    world
        .paceman
        .send(&streamed(by(pace("02-fortress.json"), "runner")));
    let message = next_pace(&world, 1, "B05").await;
    assert_eq!(
        pinged(&message),
        role_ids(&world, &["*115F5:0+runner"]),
        "B05"
    );

    // E09: a 256-minute role is created, but the config cannot read it, so
    // it is left out and the other roles stay.
    let reply = command(
        &world,
        "setup_roles_115",
        setup_roles("enter_fortress", 256, 256),
    )
    .await;
    assert_eq!(reply, setup_roles_reply("enter_fortress", 256, 256), "E09");
    assert!(pace_roles(&world).contains(&"*115F256:0".to_owned()), "E09");
    world
        .wait_for_log(
            "[ERROR] Failed to parse config for guild: failed to make role data for role: *115F256:0 in guild name: PaceMan E2E due to: failed to extract split from role name: *115F256:0 due to: number too large to fit in target type",
            1,
        )
        .await;
    world
        .paceman
        .send(&streamed(by(pace("02-fortress.json"), "runner")));
    let message = next_pace(&world, 2, "E09 other roles").await;
    assert_eq!(
        pinged(&message),
        role_ids(&world, &["*115F5:0+runner"]),
        "E09"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG D05: the role picker offers runner-specific roles as generic timed roles"]
async fn role_picker_leaves_out_runner_roles() {
    let world = World::start(GuildSpec::public().roles(&[
        "*115NE1:0",
        "*115F1:0",
        "*115F5:0+runner",
        "*115B1:0",
        "*115E1:0",
        "*115EE1:0",
    ]))
    .await;
    let reply = command(&world, "send_message_115", json!([])).await;
    assert_eq!(reply, "Sent message!");
    let picker = &world.discord.messages(PACE_CHANNEL)[0];
    let labels: Vec<Value> = picker["components"][1]["components"][0]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["label"].clone())
        .collect();
    assert_eq!(
        labels,
        [json!("Sub 1:00 Enter Fortress")],
        "fortress options"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_roles_skips_an_unparseable_pace_role_and_reports_it() {
    // F07: the unparseable role is skipped, the split's role is still deleted,
    // and the reply reports the skipped role.
    let world = World::build(GuildSpec::public().roles(&["*115 helpers", "*115F1:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(
        &world,
        "remove_roles_115",
        options(&[("split_name", json!("enter_fortress"))]),
    )
    .await;
    let prefix = command_error(
        "succeded but with some errors: failed to extract split from role name: '*115 helpers': ",
    );
    assert!(reply.starts_with(prefix.as_str()), "{reply:?}");
    assert_eq!(pace_roles(&world), ["*115 helpers"]);
}
