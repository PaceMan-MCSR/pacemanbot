//! Role-ping boundaries and eligibility through the feed and Discord mocks.

use serde_json::Value;

use crate::harness::{discord::GuildSpec, fixture, live, World};

fn pace(igt: u64, nickname: &str) -> Value {
    let mut value = live(fixture("1.16.1/02-bastion.json"), nickname);
    value["eventList"][2]["igt"] = igt.into();
    value["nickname"] = nickname.into();
    value
}

fn assert_roles(world: &World, message: &Value, names: &[&str]) {
    let mut actual: Vec<_> = message["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    let mut expected: Vec<_> = names
        .iter()
        .map(|name| world.discord.role_id(name).unwrap())
        .collect();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_02_time_boundary() {
    let world = World::start(GuildSpec::public().roles(&["*SS1:0"])).await;
    world.paceman.send(&pace(60_000, "e2e_runner"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.paceman.send(&pace(59_999, "e2e_runner"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    assert_roles(&world, &message, &["*SS1:0"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_03_thirty_second_boundary() {
    let world = World::start(GuildSpec::public().roles(&["*SS1:3"])).await;
    world.paceman.send(&pace(90_000, "e2e_runner"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.paceman.send(&pace(89_999, "e2e_runner"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    assert_roles(&world, &message, &["*SS1:3"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_04_no_matching_roles() {
    let world = World::start(GuildSpec::public().roles(&["*SS0:0"])).await;
    world.paceman.send(&pace(20_001, "e2e_runner"));
    world
        .wait_for_log(
            "Skipping split: 'Enter Bastion' because there are no roles to ping",
            1,
        )
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_05_and_06_private_pb_boundary() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SSPB"])
            .runner_names("e2e_runner:1/1/1/1/1"),
    )
    .await;
    world.paceman.send(&pace(65_000, "e2e_runner"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.paceman.send(&pace(20_001, "e2e_runner"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    assert_roles(&world, &message, &["*SSPB"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_07_public_pb_never_pings() {
    let world = World::start(GuildSpec::public().roles(&["*SSPB"])).await;
    world.paceman.send(&pace(20_001, "e2e_runner"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_08_zero_pb_never_pings() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SSPB"])
            .runner_names("e2e_runner:1/0/1/1/1"),
    )
    .await;
    world.paceman.send(&pace(20_001, "e2e_runner"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_09_and_10_runner_role_name_and_time() {
    let world = World::start(GuildSpec::public().roles(&["*SS1:0+Runner_Name"])).await;
    world.paceman.send(&pace(20_001, "other"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    world.paceman.send(&pace(60_000, "runner_name"));
    world
        .wait_for_log("because there are no roles to ping", 2)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.paceman.send(&pace(59_999, "runner_name"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    assert_roles(&world, &message, &["*SS1:0+Runner_Name"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG PING-09: runner role parser truncates names containing digits"]
async fn ping_09_runner_name_with_digits() {
    let world = World::start(GuildSpec::public().roles(&["*SS2:0+E2E_Runner"])).await;
    world.paceman.send(&pace(20_001, "e2e_runner"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    assert_roles(&world, &message, &["*SS2:0+E2E_Runner"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_11_content_and_mention_order() {
    let world = World::start(GuildSpec::public().roles(&["*SS1:0", "*SS2:0"])).await;
    world.paceman.send(&pace(20_001, "e2e_runner"));
    let message = world.wait_for_message("pacemanbot", 1).await;
    assert_roles(&world, &message, &["*SS1:0", "*SS2:0"]);
    let content = message["content"].as_str().unwrap();
    let mentions = content
        .strip_prefix("🔴 0:20 - Enter Bastion e2eˍrunner\n-# ")
        .unwrap();
    let ids: Vec<_> = mentions
        .split(' ')
        .map(|m| m.strip_prefix("<@&").unwrap().strip_suffix('>').unwrap())
        .collect();
    let recorded: Vec<_> = message["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    assert_eq!(ids, recorded);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG PING-12: split minutes wrap at 256 and incorrectly ping time roles"]
async fn ping_12_long_split_does_not_wrap() {
    let world = World::start(GuildSpec::public().roles(&["*SS1:0"])).await;
    world.paceman.send(&pace(15_360_000, "e2e_runner"));
    world
        .wait_for_log("because there are no roles to ping", 1)
        .await;
    assert!(world.discord.messages("pacemanbot").is_empty());
    world.assert_discord_contract();
}
