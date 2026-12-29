//! Role setup/removal commands, beyond the default-role smoke test in commands.rs.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{Fault, GuildSpec},
    eventually, fixture, live, Ready, World,
};

fn range_options(split: &str, start: i64, end: i64) -> Value {
    json!([
        {"name": "split_name", "type": 3, "value": split},
        {"name": "split_start", "type": 4, "value": start},
        {"name": "split_end", "type": 4, "value": end}
    ])
}

fn pace_roles(world: &World) -> Vec<String> {
    let mut roles: Vec<_> = world
        .discord
        .role_names()
        .into_iter()
        .filter(|name| name.starts_with('*'))
        .collect();
    roles.sort();
    roles
}

async fn command(world: &World, name: &str, options: Value) -> Value {
    let token = world.discord.run_command(name, options);
    world.discord.reply(&token, &|| world.report()).await
}

// SR-01, SR-05: assert the complete range, then prove gateway reloads made it usable.
#[tokio::test(flavor = "multi_thread")]
async fn sr_01_sr_05_range_roles_are_used_by_the_next_pace() {
    let world = World::start(GuildSpec::public()).await;
    let reply = command(
        &world,
        "setup_roles",
        range_options("second_structure", 3, 5),
    )
    .await;
    assert_eq!(reply["content"], "Pace-roles for split name: second_structure with lower bound: 3 minutes and upper bound: 5 minutes have been setup!");
    let expected = ["*SS3:0", "*SS3:3", "*SS4:0", "*SS4:3", "*SS5:0"];
    assert_eq!(pace_roles(&world), expected);
    world.wait_for_log("with 5 pace roles", 1).await;
    world
        .paceman
        .send(&live(fixture("1.16.1/02-bastion.json"), "e2e_runner"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    let mut mentions: Vec<_> = message["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    mentions.sort();
    let mut ids: Vec<_> = expected
        .iter()
        .map(|name| world.discord.role_id(name).unwrap())
        .collect();
    ids.sort();
    assert_eq!(mentions, ids);
    world.assert_discord_contract();
}

// SR-02: second_structure is exercised in SR-01; cover the other four choices.
#[tokio::test(flavor = "multi_thread")]
async fn sr_02_each_split_choice_has_the_correct_prefix() {
    let world = World::start(GuildSpec::public()).await;
    for (split, prefix) in [
        ("first_structure", "FS"),
        ("blind", "B"),
        ("eye_spy", "E"),
        ("end_enter", "EE"),
    ] {
        let reply = command(&world, "setup_roles", range_options(split, 1, 2)).await;
        assert_eq!(reply["content"], format!("Pace-roles for split name: {split} with lower bound: 1 minutes and upper bound: 2 minutes have been setup!"));
        for suffix in ["1:0", "1:3", "2:0"] {
            assert!(world
                .discord
                .role_id(&format!("*{prefix}{suffix}"))
                .is_some());
        }
    }
    assert_eq!(pace_roles(&world).len(), 12);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sr_03_equal_and_reversed_bounds_create_only_the_upper_bound() {
    let world = World::start(GuildSpec::public()).await;
    for (split, start, end) in [("blind", 5, 5), ("eye_spy", 6, 4)] {
        let reply = command(&world, "setup_roles", range_options(split, start, end)).await;
        assert_eq!(reply["content"], format!("Pace-roles for split name: {split} with lower bound: {start} minutes and upper bound: {end} minutes have been setup!"));
    }
    assert_eq!(pace_roles(&world), ["*B5:0", "*E4:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sr_04_negative_bounds_are_rejected_without_creating_roles() {
    let world = World::start(GuildSpec::public()).await;
    let reply = command(&world, "setup_roles", range_options("blind", -1, 5)).await;
    assert_eq!(reply["content"], "Failed to handle application command interaction: failed to execute command: failed to convert 'split_start' into 'u64'.");
    assert!(pace_roles(&world).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sdr_02_repeating_default_setup_reuses_every_existing_role() {
    let world = World::start(GuildSpec::public()).await;
    command(&world, "setup_default_roles", json!([])).await;
    world.wait_for_log("with 21 pace roles", 1).await;
    let roles = pace_roles(&world);
    let ids: Vec<_> = roles
        .iter()
        .map(|name| world.discord.role_id(name))
        .collect();
    let before = world.discord.requests().len();
    let reply = command(&world, "setup_default_roles", json!([])).await;
    assert_eq!(reply["content"], "Default pace-roles have been setup!");
    assert_eq!(pace_roles(&world), roles);
    assert_eq!(
        roles
            .iter()
            .map(|name| world.discord.role_id(name))
            .collect::<Vec<_>>(),
        ids
    );
    let requests = world.discord.requests();
    let role_requests: Vec<_> = requests[before..]
        .iter()
        .filter(|request| request.path.ends_with("/roles"))
        .collect();
    assert_eq!(role_requests.len(), 21);
    assert!(role_requests.iter().all(|request| request.method == "GET"));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sdr_03_midway_creation_failure_keeps_the_roles_already_created() {
    let world = World::start(GuildSpec::public()).await;
    world
        .discord
        .fail(Fault::new("POST", "/guilds/*/roles", 403, 30005).nth(3));
    let reply = command(&world, "setup_default_roles", json!([])).await;
    let content = reply["content"].as_str().unwrap();
    assert!(content.starts_with("Failed to handle application command interaction: failed to execute command: failed to setup default roles:"), "{reply}");
    assert!(
        content.contains("Maximum number of guild roles reached (250)"),
        "{reply}"
    );
    assert_eq!(pace_roles(&world), ["*FS2:0", "*FS2:3"]);
    assert_eq!(
        world
            .discord
            .requests()
            .iter()
            .filter(|r| r.method == "POST" && r.path.ends_with("/roles"))
            .count(),
        3
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn spb_01_setup_creates_all_five_pb_roles() {
    let world = World::start(GuildSpec::public()).await;
    let reply = command(&world, "setup_pb_roles", json!([])).await;
    assert_eq!(reply["content"], "PB pace-roles have been setup!");
    assert_eq!(
        pace_roles(&world),
        ["*BPB", "*EEPB", "*EPB", "*FSPB", "*SSPB"]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn rr_01_rr_02_remove_only_split_time_roles_and_reload_before_the_next_pace() {
    let world = World::start(GuildSpec::public().roles(&[
        "*SS2:0",
        "*SS3:3",
        "*SSPB",
        "*SS5:0+bob",
        "*B5:0",
    ]))
    .await;
    let pace = live(fixture("1.16.1/02-bastion.json"), "e2e_runner");
    world.paceman.send(&pace);
    let before = world.wait_for_message("pacemanbot", 1).await;
    assert_eq!(before["mention_roles"].as_array().unwrap().len(), 2);
    let reply = command(
        &world,
        "remove_roles",
        json!([
            {"name": "split_name", "type": 3, "value": "second_structure"}
        ]),
    )
    .await;
    assert_eq!(
        reply["content"],
        "Removed all roles for split name: second_structure"
    );
    assert_eq!(pace_roles(&world), ["*B5:0", "*SS5:0+bob", "*SSPB"]);
    world.wait_for_log("with 3 pace roles", 1).await;
    world.paceman.send(&pace);
    world
        .wait_for_log(
            "Skipping split: 'Enter Bastion' because there are no roles to ping",
            1,
        )
        .await;
    assert_eq!(world.discord.messages("pacemanbot").len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn rr_03_malformed_role_reports_error_after_deleting_valid_roles() {
    let world = World::build(GuildSpec::public().roles(&["*Mods", "*SS2:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    let token = world.discord.run_command(
        "remove_roles",
        json!([
            {"name": "split_name", "type": 3, "value": "second_structure"}
        ]),
    );
    // This handler edits the reply twice. Wait for the final error, not the interim success.
    let reply = eventually(
        "the final malformed-role error",
        Duration::from_secs(20),
        &|| world.report(),
        || async {
            let reply = world.discord.reply(&token, &|| world.report()).await;
            reply["content"]
                .as_str()
                .unwrap()
                .starts_with("Failed to handle")
                .then_some(reply)
        },
    )
    .await;
    assert_eq!(reply["content"], "Failed to handle application command interaction: failed to execute command: succeded but with some errors: failed to extract split from role name: '*Mods': failed to capture regex for role name: 'Mods'.");
    assert_eq!(pace_roles(&world), ["*Mods"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG B3: unknown split letters panic instead of reporting a malformed role"]
async fn rr_04_unknown_split_is_reported_and_valid_roles_are_still_removed() {
    let world = World::build(GuildSpec::public().roles(&["*X5:0", "*SS2:0"]))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(
        &world,
        "remove_roles",
        json!([
            {"name": "split_name", "type": 3, "value": "second_structure"}
        ]),
    )
    .await;
    let content = reply["content"].as_str().unwrap();
    assert!(
        content.starts_with("Failed to handle application command interaction:"),
        "{reply}"
    );
    assert!(
        content.contains("failed to extract split from role name: '*X5:0'"),
        "{reply}"
    );
    assert_eq!(pace_roles(&world), ["*X5:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn rr_05_delete_failure_is_reported_and_the_role_is_retained() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0"])).await;
    world
        .discord
        .fail(Fault::new("DELETE", "/guilds/*/roles/*", 403, 50013));
    let reply = command(
        &world,
        "remove_roles",
        json!([
            {"name": "split_name", "type": 3, "value": "second_structure"}
        ]),
    )
    .await;
    let content = reply["content"].as_str().unwrap();
    assert!(content.starts_with("Failed to handle application command interaction: failed to execute command: failed to delete role:"), "{reply}");
    assert!(content.contains("Missing Permissions"), "{reply}");
    assert_eq!(pace_roles(&world), ["*SS2:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn rpb_01_remove_pb_roles_preserves_time_and_runner_roles() {
    // PBfan triggers the separately tracked config bug B5, but must not prevent cleanup.
    let world =
        World::build(GuildSpec::public().roles(&["*SSPB", "*BPB", "*SS2:0", "*SS5:0+PBfan"]))
            .until(Ready::Connected)
            .start()
            .await;
    let reply = command(&world, "remove_pb_roles", json!([])).await;
    assert_eq!(reply["content"], "Removed all PB pace-roles!");
    assert_eq!(pace_roles(&world), ["*SS2:0", "*SS5:0+PBfan"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn rpb_02_delete_failure_is_reported_and_the_pb_role_is_retained() {
    let world = World::start(GuildSpec::public().roles(&["*SSPB"])).await;
    world
        .discord
        .fail(Fault::new("DELETE", "/guilds/*/roles/*", 403, 50013));
    let reply = command(&world, "remove_pb_roles", json!([])).await;
    let content = reply["content"].as_str().unwrap();
    assert!(content.starts_with("Failed to handle application command interaction: failed to execute command: failed to delete role:"), "{reply}");
    assert!(content.contains("Missing Permissions"), "{reply}");
    assert_eq!(pace_roles(&world), ["*SSPB"]);
    world.assert_discord_contract();
}
