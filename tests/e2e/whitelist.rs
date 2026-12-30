//! Whitelist commands. The whitelist lives in the database: the runner-names
//! channel is read once, by the import, and never again.
//! `/setup_pings_115` checks the same stored whitelist.

use std::time::Duration;

use serde_json::{json, Value};

use crate::harness::{
    discord::{GuildSpec, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    eventually, fixture, from_tracker, int_option, split_options, string_option, subcommand, Ready,
    World,
};
use crate::util::{pace, UUID};

const TIMES: &[(&str, u64)] = &[
    ("enter_nether", 1),
    ("enter_fortress", 2),
    ("blind", 3),
    ("eye_spy", 4),
    ("end_enter", 9),
];

/// `/whitelist add_or_update ign:<name>` with the splits.
fn add(name: &str, times: &[(&str, u64)]) -> Value {
    let mut options = vec![string_option("ign", name)];
    options.extend(split_options(times));
    subcommand("add_or_update", options)
}

/// `/whitelist remove ign:<name>`.
fn remove(name: &str) -> Value {
    subcommand("remove", vec![string_option("ign", name)])
}

/// Runs a command and returns the text of its reply.
async fn command(world: &World, name: &str, opts: Value) -> String {
    let token = world.discord.run_command(name, opts);
    world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The `name:splits` lines of a whitelist reply.
fn runner_lines(content: &str) -> Vec<String> {
    content
        .lines()
        .filter(|l| l.contains(':') && !l.starts_with("Whitelist"))
        .map(str::to_owned)
        .collect()
}

/// `/whitelist list`: the first message and every runner line, across the
/// follow-up messages, once `runners` lines have arrived.
async fn list(world: &World, runners: usize) -> (String, Vec<String>) {
    let token = world
        .discord
        .run_command("whitelist_115", subcommand("list", vec![]));
    let log = || world.report();
    let first = world.discord.reply(&token, &log).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    // The header is the first line; the runner block follows it in the same message.
    let header = first.lines().next().unwrap_or_default().to_owned();
    let lines = eventually(
        &format!("{runners} runner lines in /whitelist list"),
        Duration::from_secs(20),
        &log,
        || {
            let mut all = runner_lines(&first);
            for m in world.discord.followups(&token) {
                all.extend(runner_lines(m["content"].as_str().unwrap()));
            }
            let done = all.len() >= runners;
            async move { done.then_some(all) }
        },
    )
    .await;
    (header, lines)
}

/// Only the runner lines of `/whitelist list`, for brevity.
async fn runners(world: &World, count: usize) -> Vec<String> {
    list(world, count).await.1
}

/// The number of Discord requests the bot made about one channel.
fn requests_about(world: &World, channel: &str) -> usize {
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.path.contains(&format!("/channels/{channel}/")))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn add_update_remove_and_list() {
    // WL-01, WL-02, WL-03, WL-04, WL-05. The first add turns the whitelist on.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\n```"),
    )
    .await;
    assert_eq!(
        command(&world, "whitelist_115", add("e2e_runner", TIMES)).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 2).await;
    assert_eq!(header, "Whitelist is on. 2 runners.");
    assert_eq!(lines, ["alice:1/2/3/4/5", "e2e_runner:1/2/3/4/9"]);
    world
        .paceman
        .send(&from_tracker(fixture("1.15.2/02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;

    let mut with_finish = TIMES.to_vec();
    with_finish.push(("finish", 12));
    assert_eq!(
        command(&world, "whitelist_115", add("e2e_runner", &with_finish)).await,
        "Updated config!"
    );
    assert_eq!(
        runners(&world, 2).await,
        ["alice:1/2/3/4/5", "e2e_runner:1/2/3/4/9/12"]
    );
    assert_eq!(
        command(&world, "whitelist_115", remove("alice")).await,
        "Updated config!"
    );
    assert_eq!(runners(&world, 1).await, ["e2e_runner:1/2/3/4/9/12"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_from_empty_channel_fails() {
    // WL-07: the empty runner-names channel makes the guild private with no
    // runners, so there is nothing to remove.
    let world = World::build(GuildSpec::public().channel(RUNNER_NAMES_CHANNEL))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(&world, "whitelist_115", remove("alice")).await;
    assert!(
        reply.contains("failed to remove names from in guild id: 1100000000000000100"),
        "{reply}"
    );
    assert!(world.discord.messages(RUNNER_NAMES_CHANNEL).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_runner_names_channel_still_accepts_runners() {
    // WL-08, changed: the channel is no longer needed. A server without it
    // starts public, and the first add makes it private.
    let world = World::start(GuildSpec::public()).await;
    assert_eq!(
        command(&world, "whitelist_115", add("alice", TIMES)).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 1).await;
    assert_eq!(header, "Whitelist is on. 1 runners.");
    assert_eq!(lines, ["alice:1/2/3/4/9"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_config_blocks_edits() {
    // WL-11: a runner-names channel the import cannot parse fails every
    // whitelist command with the parse error; nothing is changed.
    let world = World::build(GuildSpec::public().runner_names("```\nbad line\n```"))
        .until(Ready::Connected)
        .start()
        .await;
    let reply = command(&world, "whitelist_115", add("alice", TIMES)).await;
    assert!(
        reply.contains("failed to parse line contents: 'badline'"),
        "{reply}"
    );
    assert_eq!(
        world.discord.messages(RUNNER_NAMES_CHANNEL)[0]["content"],
        "```\nbad line\n```"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn uuid_add_reload_and_remove() {
    // WLU-01 and WLU-03. /whitelist_uuid keeps its flat options.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\n```"),
    )
    .await;
    let uuid_options = |action: &str, times: &[(&str, u64)]| {
        let mut options = vec![
            json!({"name": "action", "type": 3, "value": action}),
            json!({"name": "uuid", "type": 3, "value": UUID}),
        ];
        options.extend(times.iter().map(|(name, value)| int_option(name, *value)));
        Value::Array(options)
    };
    assert_eq!(
        command(
            &world,
            "whitelist_uuid_115",
            uuid_options("add_or_update", TIMES)
        )
        .await,
        "Updated config!"
    );
    assert_eq!(
        runners(&world, 2).await,
        vec!["alice:1/2/3/4/5".to_owned(), format!("{UUID}:1/2/3/4/9")]
    );
    world
        .paceman
        .send(&from_tracker(fixture("1.15.2/02-fortress.json")));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        command(&world, "whitelist_uuid_115", uuid_options("remove", &[])).await,
        "Updated config!"
    );
    assert_eq!(runners(&world, 1).await, ["alice:1/2/3/4/5"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn later_chat_does_not_prevent_importing_the_config() {
    // WL-10, fixed: the import reads the newest config message the bot wrote,
    // not the newest message in the channel.
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\nalice:1/2/3/4/5\n```")
            .message(
                RUNNER_NAMES_CHANNEL,
                crate::harness::discord::OWNER_NAME,
                "chat",
            ),
    )
    .await;
    assert_eq!(
        command(&world, "whitelist_115", add("e2e_runner", TIMES)).await,
        "Updated config!"
    );
    assert_eq!(
        runners(&world, 2).await,
        ["alice:1/2/3/4/5", "e2e_runner:1/2/3/4/9"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_matches_names_case_insensitively() {
    // WL-13, fixed.
    let world = World::start(GuildSpec::public().runner_names("```\nAlice:1/2/3/4/5\n```")).await;
    assert_eq!(
        command(&world, "whitelist_115", remove("alice")).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 0).await;
    assert_eq!(header, "Whitelist is on. 0 runners.");
    assert!(lines.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_split_is_rejected() {
    // WL-14: still a BUG, values above 255 wrap instead of being rejected.
    let world = World::start(GuildSpec::public().runner_names("```\nalice:1/2/3/4/5\n```")).await;
    let mut times = TIMES.to_vec();
    times[0].1 = 300;
    let reply = command(&world, "whitelist_115", add("e2e_runner", &times)).await;
    assert_ne!(reply, "Updated config!");
    assert_eq!(runners(&world, 1).await, ["alice:1/2/3/4/5"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_off_empty_and_sorted_runners() {
    // WL-16: the header states the mode; runners are sorted case-insensitively
    // and keep the case they were typed in; the finish is shown when stored.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    let (header, lines) = list(&world, 0).await;
    assert_eq!(header, "Whitelist is off. 0 runners.");
    assert!(lines.is_empty());

    assert_eq!(
        command(&world, "whitelist_115", add("bob", TIMES)).await,
        "Updated config!"
    );
    let mut finished = TIMES.to_vec();
    finished.push(("finish", 12));
    assert_eq!(
        command(&world, "whitelist_115", add("Zed", &finished)).await,
        "Updated config!"
    );
    assert_eq!(
        command(&world, "whitelist_115", add("Alice", TIMES)).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 3).await;
    assert_eq!(header, "Whitelist is on. 3 runners.");
    assert_eq!(
        lines,
        ["Alice:1/2/3/4/9", "bob:1/2/3/4/9", "Zed:1/2/3/4/9/12",]
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn enable_and_disable_switch_modes_and_keep_runners() {
    // WL-17. Discord shows the switch; paces follow it.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\n```"),
    )
    .await;
    let reply = command(&world, "whitelist_115", subcommand("disable", vec![])).await;
    assert_eq!(
        reply,
        "Whitelist is off. Paces of every live runner are sent."
    );
    let (header, lines) = list(&world, 1).await;
    assert_eq!(header, "Whitelist is off. 1 runners.");
    assert_eq!(lines, ["alice:1/2/3/4/5"]);
    world.paceman.send(&crate::harness::live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "unlisted_runner",
    ));
    world.wait_for_message(PACE_CHANNEL, 1).await;

    let reply = command(&world, "whitelist_115", subcommand("enable", vec![])).await;
    assert_eq!(
        reply,
        "Whitelist is on. Only whitelisted runners get pings in this server."
    );
    let (header, lines) = list(&world, 1).await;
    assert_eq!(header, "Whitelist is on. 1 runners.");
    assert_eq!(lines, ["alice:1/2/3/4/5"]);
    world.paceman.send(&crate::harness::live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "unlisted_runner",
    ));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert_eq!(world.discord.messages(PACE_CHANNEL).len(), 1);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_the_last_runner_keeps_the_server_private() {
    // WL-18: an empty whitelist that is on pings nobody, so the server never
    // turns public by accident.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    assert_eq!(
        command(&world, "whitelist_115", add("alice", TIMES)).await,
        "Updated config!"
    );
    assert_eq!(
        command(&world, "whitelist_115", remove("alice")).await,
        "Updated config!"
    );
    let (header, _) = list(&world, 0).await;
    assert_eq!(header, "Whitelist is on. 0 runners.");
    world.paceman.send(&crate::harness::live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "e2e_runner",
    ));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_arrives_complete_in_several_messages() {
    // WL-19: 120 runners are more than 2000 characters. Every runner is stored
    // and listed, in messages of at most 2000 characters, never splitting a line.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    // A burst: all the adds are in flight before any reply is read.
    let tokens: Vec<String> = (0..120)
        .map(|i| {
            world
                .discord
                .run_command("whitelist_115", add(&format!("runner{i:03}"), TIMES))
        })
        .collect();
    for token in &tokens {
        assert_eq!(
            world.discord.reply(token, &|| world.report()).await["content"],
            "Updated config!"
        );
    }
    let (header, lines) = list(&world, 120).await;
    assert_eq!(header, "Whitelist is on. 120 runners.");
    let expected: Vec<String> = (0..120)
        .map(|i| format!("runner{i:03}:1/2/3/4/9"))
        .collect();
    assert_eq!(lines, expected);
    let token = world
        .discord
        .run_command("whitelist_115", subcommand("list", vec![]));
    world.discord.reply(&token, &|| world.report()).await;
    for message in world.discord.followups(&token) {
        assert!(message["content"].as_str().unwrap().len() <= 2000);
    }
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn later_edits_of_the_runner_names_channel_change_nothing() {
    // WL-20: after the one-time import the old channel is never read again:
    // posting, editing, renaming or deleting its messages leaves the
    // whitelist alone, and the bot sends no request for the channel.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\nalice:1/2/3/4/5\n```"),
    )
    .await;
    let channel = world.discord.channel_id(RUNNER_NAMES_CHANNEL).unwrap();
    let before = requests_about(&world, &channel);

    let config = world.discord.messages(RUNNER_NAMES_CHANNEL)[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    world.discord.post_message(
        crate::harness::discord::OWNER_ID,
        RUNNER_NAMES_CHANNEL,
        "carol:1/1/1/1/1",
    );
    world
        .discord
        .edit_message(RUNNER_NAMES_CHANNEL, &config, "```\nbob:1/1/1/1/1\n```");
    world
        .discord
        .rename_channel(RUNNER_NAMES_CHANNEL, "renamed-names");
    world.discord.delete_channel("renamed-names");

    world.paceman.send(&crate::harness::live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        "unlisted_runner",
    ));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert_eq!(runners(&world, 1).await, ["alice:1/2/3/4/5"]);
    assert_eq!(requests_about(&world, &channel), before);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_pings_only_accepts_listed_runners_in_a_private_guild() {
    // G07 and G08: /setup_pings_115 checks the stored whitelist, ignoring case.
    let world = World::start(GuildSpec::public().roles(&["*115F1:0", "*115FPB"])).await;
    assert_eq!(
        command(&world, "whitelist_115", add("Charlie", TIMES)).await,
        "Updated config!"
    );
    let pings = |ign: &str| {
        crate::util::options(&[
            ("action", json!("add_or_update")),
            ("ign", json!(ign)),
            ("split", json!("F")),
            ("time", json!(2)),
        ])
    };
    let reply = crate::util::command(&world, "setup_pings_115", pings("x")).await;
    assert_eq!(
        reply,
        crate::util::command_error(
            "failed to setup pings: Runner with name: 'x' not found in guild."
        ),
        "G07"
    );
    assert_eq!(
        command(&world, "whitelist_115", add("alpha", TIMES)).await,
        "Updated config!"
    );
    let reply = crate::util::command(&world, "setup_pings_115", pings("ALPHA")).await;
    assert_eq!(
        reply,
        "Added/Updated pings for runner with ign: 'ALPHA' for split: 'Enter Fortress' with time: '2m'",
        "G08"
    );
    assert!(
        crate::util::pace_roles(&world).contains(&"*115F2:0+ALPHA".to_owned()),
        "G08"
    );
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn uuid_runner_with_pb_splits_pings_the_pb_role() {
    // H11 and M09: a runner listed by uuid with PB 10 gets the same pace
    // and pings the PB role as well as the generic role.
    let world = World::build(GuildSpec::public().roles(&["*115F1:0", "*115FPB"]))
        .until(Ready::Connected)
        .start()
        .await;
    assert_eq!(
        command(
            &world,
            "whitelist_uuid_115",
            subcommand_options(
                "add_or_update",
                UUID,
                &[
                    ("enter_nether", 10),
                    ("enter_fortress", 10),
                    ("blind", 10),
                    ("eye_spy", 10),
                    ("end_enter", 10),
                ]
            )
        )
        .await,
        "Updated config!"
    );
    world.paceman.send(&pace("02-fortress.json"));
    let message = crate::util::next_pace(&world, 1, "M09").await;
    assert_eq!(
        crate::util::pinged(&message),
        crate::util::role_ids(&world, &["*115F1:0", "*115FPB"]),
        "M09"
    );
    world.assert_discord_contract();
}

/// Flat options of `/whitelist_uuid_115`: the action, the uuid and the splits.
fn subcommand_options(action: &str, uuid: &str, times: &[(&str, u64)]) -> Value {
    let mut options = vec![string_option("action", action), string_option("uuid", uuid)];
    options.extend(times.iter().map(|(name, value)| int_option(name, *value)));
    Value::Array(options)
}
