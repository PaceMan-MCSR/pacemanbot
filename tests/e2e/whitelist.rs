//! Whitelist commands against the runner-names channel.

use serde_json::{json, Value};

use crate::harness::{
    discord::{Fault, GuildSpec, OWNER_NAME, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    fixture, Ready, World, CONFIG_LOADED,
};

const UUID: &str = "e2e00000000000000000000000000001";

fn options(action: &str, key: &str, value: &str, times: &[(&str, u64)]) -> Value {
    let mut options = vec![
        json!({"name": "action", "type": 3, "value": action}),
        json!({"name": key, "type": 3, "value": value}),
    ];
    options.extend(
        times
            .iter()
            .map(|(name, value)| json!({"name": name, "type": 4, "value": value})),
    );
    Value::Array(options)
}

const TIMES: &[(&str, u64)] = &[
    ("first_structure", 1),
    ("second_structure", 2),
    ("blind", 3),
    ("eye_spy", 4),
    ("end_enter", 9),
];

async fn command(world: &World, name: &str, opts: Value) -> String {
    let token = world.discord.run_command(name, opts);
    world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn config(world: &World) -> String {
    world.discord.messages(RUNNER_NAMES_CHANNEL)[0]["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn add_update_remove_and_reload() {
    // WL-01, WL-02, WL-03, WL-04, WL-05.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("```\nalice:1/2/3/4/5\n```"),
    )
    .await;
    assert_eq!(
        command(
            &world,
            "whitelist",
            options("add_or_update", "ign", "e2e_runner", TIMES)
        )
        .await,
        "Updated config!"
    );
    assert_eq!(
        config(&world),
        "```\n\nalice:1/2/3/4/5\ne2e_runner:1/2/3/4/9\n```"
    );
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;

    let mut with_finish = TIMES.to_vec();
    with_finish.push(("finish", 12));
    assert_eq!(
        command(
            &world,
            "whitelist",
            options("add_or_update", "ign", "e2e_runner", &with_finish)
        )
        .await,
        "Updated config!"
    );
    assert_eq!(
        config(&world),
        "```\n\nalice:1/2/3/4/5\ne2e_runner:1/2/3/4/9/12\n```"
    );
    assert_eq!(
        command(&world, "whitelist", options("remove", "ign", "alice", &[])).await,
        "Updated config!"
    );
    assert_eq!(config(&world), "```\n\ne2e_runner:1/2/3/4/9/12\n```");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_from_empty_channel_fails() {
    // WL-07.
    let world = World::build(GuildSpec::public().channel(RUNNER_NAMES_CHANNEL))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(&world, "whitelist", options("remove", "ign", "alice", &[])).await;
    assert!(
        reply.contains("failed to remove names from in guild id: 1100000000000000100"),
        "{reply}"
    );
    assert!(world.discord.messages(RUNNER_NAMES_CHANNEL).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_runner_names_channel_fails() {
    // WL-08.
    let world = World::start(GuildSpec::public()).await;
    let reply = command(
        &world,
        "whitelist",
        options("add_or_update", "ign", "alice", TIMES),
    )
    .await;
    assert!(
        reply.contains("failed to find #pacemanbot-runner-names in guild id: 1100000000000000100"),
        "{reply}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_config_blocks_edits() {
    // WL-11.
    let world = World::build(GuildSpec::public().runner_names("```\nbad line\n```"))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(
        &world,
        "whitelist",
        options("add_or_update", "ign", "alice", TIMES),
    )
    .await;
    assert!(
        reply.contains("failed to parse line contents: 'badline'"),
        "{reply}"
    );
    assert_eq!(config(&world), "```\nbad line\n```");
}

#[tokio::test(flavor = "multi_thread")]
async fn uuid_add_reload_and_remove() {
    // WLU-01 and WLU-03.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*SS2:0"])
            .runner_names("```\nalice:1/2/3/4/5\n```"),
    )
    .await;
    assert_eq!(
        command(
            &world,
            "whitelist_uuid",
            options("add_or_update", "uuid", UUID, TIMES)
        )
        .await,
        "Updated config!"
    );
    assert_eq!(
        config(&world),
        format!("```\n\nalice:1/2/3/4/5\n{UUID}:1/2/3/4/9\n```")
    );
    world.wait_for_log(CONFIG_LOADED, 2).await;
    world.paceman.send(&fixture("1.16.1/02-bastion.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        command(
            &world,
            "whitelist_uuid",
            options("remove", "uuid", UUID, &[])
        )
        .await,
        "Updated config!"
    );
    assert_eq!(config(&world), "```\n\nalice:1/2/3/4/5\n```");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_config_patch_returns_an_error() {
    // WL-15.
    let world = World::start(GuildSpec::public().runner_names("```\nalice:1/2/3/4/5\n```")).await;
    let channel = world.discord.channel_id(RUNNER_NAMES_CHANNEL).unwrap();
    world.discord.fail(Fault::new(
        "PATCH",
        &format!("/channels/{channel}/messages/*"),
        403,
        50013,
    ));
    let reply = command(
        &world,
        "whitelist",
        options("add_or_update", "ign", "e2e_runner", TIMES),
    )
    .await;
    assert!(reply.contains("Missing Permissions"), "{reply}");
    assert_eq!(config(&world), "```\nalice:1/2/3/4/5\n```");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG WL-10: the newest message is read instead of the first config message"]
async fn later_chat_does_not_prevent_editing_the_first_config() {
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\nalice:1/2/3/4/5\n```")
            .message(RUNNER_NAMES_CHANNEL, OWNER_NAME, "chat"),
    )
    .await;
    assert_eq!(
        command(
            &world,
            "whitelist",
            options("add_or_update", "ign", "e2e_runner", TIMES)
        )
        .await,
        "Updated config!"
    );
    assert_eq!(
        config(&world),
        "```\n\nalice:1/2/3/4/5\ne2e_runner:1/2/3/4/9\n```"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG WL-12: omitted split options silently become zero"]
async fn missing_splits_are_rejected() {
    let world = World::start(GuildSpec::public().runner_names("```\nalice:1/2/3/4/5\n```")).await;
    let reply = command(
        &world,
        "whitelist",
        options("add_or_update", "ign", "e2e_runner", &[]),
    )
    .await;
    assert!(
        reply.contains("failed to get value for first structure option"),
        "{reply}"
    );
    assert_eq!(config(&world), "```\nalice:1/2/3/4/5\n```");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG WL-13: whitelist removal matches names case-sensitively"]
async fn removal_matches_names_case_insensitively() {
    let world = World::start(GuildSpec::public().runner_names("```\nAlice:1/2/3/4/5\n```")).await;
    assert_eq!(
        command(&world, "whitelist", options("remove", "ign", "alice", &[])).await,
        "Updated config!"
    );
    assert_eq!(config(&world), "```\n\n```");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG WL-14: split values above 255 wrap instead of being rejected"]
async fn oversized_split_is_rejected() {
    let world = World::start(GuildSpec::public().runner_names("```\nalice:1/2/3/4/5\n```")).await;
    let mut times = TIMES.to_vec();
    times[0].1 = 300;
    let reply = command(
        &world,
        "whitelist",
        options("add_or_update", "ign", "e2e_runner", &times),
    )
    .await;
    assert_ne!(reply, "Updated config!");
    assert_eq!(config(&world), "```\nalice:1/2/3/4/5\n```");
}
