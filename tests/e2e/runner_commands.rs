//! Runner-specific ping commands through Discord interactions.

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, OWNER_ID},
    fixture, live, Ready, World, CONFIG_LOADED,
};

fn options(action: &str, ign: &str, split: &str, time: Option<i64>) -> Value {
    let mut options = vec![
        json!({"name":"action", "type":3, "value":action}),
        json!({"name":"ign", "type":3, "value":ign}),
        json!({"name":"split", "type":3, "value":split}),
    ];
    if let Some(time) = time {
        options.push(json!({"name":"time", "type":4, "value":time}));
    }
    Value::Array(options)
}

async fn command(world: &World, action: &str, ign: &str, split: &str, time: Option<i64>) -> String {
    let token = world
        .discord
        .run_command("setup_pings", options(action, ign, split, time));
    world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_01_and_11_create_and_remove_runner_role() {
    let world = World::start(GuildSpec::public()).await;
    assert_eq!(command(&world, "add_or_update", "e2e_runner", "SS", Some(5)).await,
        "Added/Updated pings for runner with ign: 'e2e_runner' for split: 'Structure 2' with time: '5m'");
    assert!(world
        .discord
        .member_roles(OWNER_ID)
        .contains(&"*SS5:0+e2e_runner".to_owned()));
    assert_eq!(
        command(&world, "remove", "e2e_runner", "SS", None).await,
        "Removed pings for runner with ign: 'e2e_runner' for split: 'Structure 2'"
    );
    assert!(world.discord.role_id("*SS5:0+e2e_runner").is_none());
    assert!(!world
        .discord
        .member_roles(OWNER_ID)
        .contains(&"*SS5:0+e2e_runner".to_owned()));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_03_existing_role_is_reused() {
    let role = "*SS5:0+e2e_runner";
    let world = World::start(GuildSpec::public().roles(&[role])).await;
    let id = world.discord.role_id(role).unwrap();
    let before = world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == "POST" && r.path.ends_with("/roles"))
        .count();
    assert!(
        command(&world, "add_or_update", "e2e_runner", "SS", Some(5))
            .await
            .starts_with("Added/Updated")
    );
    assert_eq!(world.discord.role_id(role).as_deref(), Some(id.as_str()));
    assert_eq!(
        world
            .discord
            .requests()
            .iter()
            .filter(|r| r.method == "POST" && r.path.ends_with("/roles"))
            .count(),
        before
    );
    assert!(world
        .discord
        .member_roles(OWNER_ID)
        .contains(&role.to_owned()));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_04_and_06_missing_and_negative_time_are_rejected() {
    let world = World::start(GuildSpec::public()).await;
    assert!(command(&world, "add_or_update", "e2e_runner", "SS", None)
        .await
        .contains("Parameter 'time' is undefined for 'add_or_update'."));
    assert!(
        command(&world, "add_or_update", "e2e_runner", "SS", Some(-1))
            .await
            .contains("convert 'time' value to u64")
    );
    assert!(world.discord.role_id("*SS5:0+e2e_runner").is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SP-05: out-of-range time wraps instead of being rejected"]
async fn sp_05_out_of_range_time_is_rejected() {
    let world = World::start(GuildSpec::public()).await;
    let reply = command(&world, "add_or_update", "e2e_runner", "SS", Some(300)).await;
    assert!(reply.contains("failed"), "{reply}");
    assert!(world.discord.role_id("*SS44:0+e2e_runner").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_07_and_08_private_whitelist_is_case_insensitive() {
    let world =
        World::start(GuildSpec::public().runner_names("```\ne2e_runner:1/2/3/4/5\n```")).await;
    assert!(command(&world, "add_or_update", "other", "SS", Some(5))
        .await
        .contains("Runner with name: 'other' not found in guild."));
    assert!(
        command(&world, "add_or_update", "E2E_Runner", "SS", Some(5))
            .await
            .starts_with("Added/Updated")
    );
    assert!(world
        .discord
        .member_roles(OWNER_ID)
        .contains(&"*SS5:0+E2E_Runner".to_owned()));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_09_uuid_only_whitelist_does_not_match_ign() {
    let world = World::start(
        GuildSpec::public().runner_names("```\ne2e00000000000000000000000000001:1/2/3/4/5\n```"),
    )
    .await;
    let reply = command(&world, "add_or_update", "e2e_runner", "SS", Some(5)).await;
    assert!(
        reply.contains("Runner with name: 'e2e_runner' not found in guild."),
        "{reply}"
    );
    assert!(world.discord.role_id("*SS5:0+e2e_runner").is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_10_invalid_guild_config_blocks_setup() {
    let world = World::build(GuildSpec::public().roles(&["*Mods"]))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(&world, "add_or_update", "e2e_runner", "SS", Some(5)).await;
    assert!(reply.contains("failed to make role data"), "{reply}");
    assert!(world.discord.role_id("*SS5:0+e2e_runner").is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_13_remove_without_matching_role_fails() {
    let world = World::start(GuildSpec::public()).await;
    assert!(command(&world, "remove", "unknown", "SS", None)
        .await
        .contains("get role name for 'remove' action."));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SP-14: Eye Spy matching also removes End Enter runner roles"]
async fn sp_14_eye_spy_does_not_remove_end_enter() {
    let role = "*EE8:0+e2e_runner";
    let world = World::start(GuildSpec::public().roles(&[role]).owner_roles(&[role])).await;
    assert!(command(&world, "add_or_update", "e2e_runner", "E", Some(7))
        .await
        .starts_with("Added/Updated"));
    assert!(world
        .discord
        .member_roles(OWNER_ID)
        .contains(&role.to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn sp_15_remove_matches_runner_substring() {
    let role = "*SS5:0+bobby";
    let world = World::start(GuildSpec::public().roles(&[role]).owner_roles(&[role])).await;
    assert!(command(&world, "remove", "bob", "SS", None)
        .await
        .starts_with("Removed pings"));
    assert!(world.discord.role_id(role).is_none());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SP-16: runner role parser drops digits from the name"]
async fn sp_16_runner_with_digits_receives_pings() {
    let world = World::start(GuildSpec::public()).await;
    let loads = world.log_count(CONFIG_LOADED);
    assert!(command(&world, "add_or_update", "xQc123", "SS", Some(5))
        .await
        .starts_with("Added/Updated"));
    world.wait_for_log(CONFIG_LOADED, loads + 1).await;
    let mut pace = live(fixture("1.16.1/02-bastion.json"), "xQc123");
    pace["nickname"] = "xQc123".into();
    world.paceman.send(&pace);
    let message = world.wait_for_message("pacemanbot", 1).await;
    let id = world.discord.role_id("*SS5:0+xQc123").unwrap();
    assert!(message["mention_roles"]
        .as_array()
        .unwrap()
        .contains(&json!(id)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SP-17: all-digit runner role makes guild configuration invalid"]
async fn sp_17_all_digit_runner_keeps_config_valid() {
    assert_runner_role_config_valid("12345").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG SP-18: PB in a runner name is mistaken for a PB role"]
async fn sp_18_pb_in_runner_name_keeps_config_valid() {
    assert_runner_role_config_valid("PBfan").await;
}

async fn assert_runner_role_config_valid(ign: &str) {
    let world = World::start(GuildSpec::public()).await;
    assert!(command(&world, "add_or_update", ign, "SS", Some(5))
        .await
        .starts_with("Added/Updated"));
    let token = world.discord.run_command("validate_config", json!([]));
    let reply = world.discord.reply(&token, &|| world.report()).await;
    assert!(
        reply["content"]
            .as_str()
            .unwrap()
            .starts_with("Config validation successful!"),
        "{reply}"
    );
}
