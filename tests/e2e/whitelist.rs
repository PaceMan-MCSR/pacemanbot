//! /whitelist_17 and /whitelist_uuid_17: the stored whitelist of a private guild,
//! and the paces it lets through. The runner-names message is read once, by the import.

use std::time::Duration;

use serde_json::{json, Value};

use crate::{
    common::*,
    harness::{
        discord::{GuildSpec, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
        eventually, fixture, int_option, Ready, World,
    },
};

const UPDATED: &str = "Updated config!";

fn whitelist(action: &str, ign: &str, splits: &[(&str, i64)]) -> Value {
    let mut options = vec![opt("action", action), opt("ign", ign)];
    options.extend(splits.iter().map(|(name, v)| opt(name, *v)));
    Value::Array(options)
}

/// The runners as `/whitelist_17 action:list` shows them, in the config message's shape.
async fn config(world: &World) -> String {
    let token = world
        .discord
        .run_command("whitelist_17", json!([opt("action", "list")]));
    let reply = world.discord.reply(&token, &|| world.report()).await;
    let lines: Vec<String> = reply["content"]
        .as_str()
        .unwrap()
        .lines()
        .filter(|l| l.contains(':'))
        .map(str::to_owned)
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    written(&refs)
}

/// The config message as the bot writes it: one `name:t/e[/f]` per line,
/// sorted case-insensitively.
fn written(lines: &[&str]) -> String {
    let body: String = lines.iter().map(|l| format!("\n{l}")).collect();
    format!("```\n{body}\n```")
}

#[tokio::test(flavor = "multi_thread")]
async fn whitelist_edits_show_in_the_list_and_the_next_pace_follows_them() {
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17TPB"])
            .runner_names("```\nc_runner:5/5\n```"),
    )
    .await;

    // P5: b_runner is not listed yet, so the guild skips their pace.
    world
        .paceman
        .send(&pace(TOWER, ms(8, 30), "b_runner", None));
    world
        .wait_for_log(
            "Skipping guild because player name: b_runner is not in the runners channel for guild name: PaceMan E2E",
            1,
        )
        .await;
    flush_feed(&world).await;
    assert_posts(&world, 0, "P5");

    // K1: the change is stored at once.
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "b_runner",
            &[("tower_start", 9), ("end_enter", 12)],
        ),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world).await,
        written(&["b_runner:9/12", "c_runner:5/5"]),
        "K1"
    );

    // C6 and K2: b_runner's 8:30 tower start is under their new 9 minute PB.
    world
        .paceman
        .send(&pace(TOWER, ms(8, 30), "b_runner", None));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17TPB"]), "K2");
    assert!(
        ping["content"]
            .as_str()
            .unwrap()
            .starts_with("⚪ 8:30 - Tower Start bˍrunner\n"),
        "K2: {ping}"
    );

    // K3: a finish limit is a third number.
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "A_runner",
            &[("tower_start", 9), ("end_enter", 12), ("finish", 15)],
        ),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world).await,
        written(&["A_runner:9/12/15", "b_runner:9/12", "c_runner:5/5"]),
        "K3"
    );

    // K4: removing drops the line.
    command_expect(
        &world,
        "whitelist_17",
        whitelist("remove", "c_runner", &[]),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world).await,
        written(&["A_runner:9/12/15", "b_runner:9/12"]),
        "K4"
    );

    // K5: removing a runner who is not listed changes nothing.
    command_expect(
        &world,
        "whitelist_17",
        whitelist("remove", "nobody", &[]),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world).await,
        written(&["A_runner:9/12/15", "b_runner:9/12"]),
        "K5"
    );

    // K9: a negative time is refused and the message is left alone.
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "d_runner",
            &[("tower_start", -1), ("end_enter", 12)],
        ),
        &format!("{COMMAND_FAILED}failed to parse u8 for tower start option."),
    )
    .await;
    assert_eq!(
        config(&world).await,
        written(&["A_runner:9/12/15", "b_runner:9/12"]),
        "K9"
    );

    // K14: a runner listed by uuid is posted whatever their nickname.
    let uuid = "e2e00000000000000000000000000003";
    command_expect(
        &world,
        "whitelist_uuid_17",
        json!([
            opt("action", "add_or_update"),
            opt("uuid", uuid),
            opt("tower_start", 10),
            opt("end_enter", 10)
        ]),
        UPDATED,
    )
    .await;
    assert_eq!(
        config(&world).await,
        written(&[
            "A_runner:9/12/15",
            "b_runner:9/12",
            &format!("{uuid}:10/10")
        ]),
        "K14"
    );
    let mut by_uuid = pace(TOWER, ms(0, 10), "renamed", None);
    by_uuid["user"]["uuid"] = json!(uuid);
    world.paceman.send(&by_uuid);
    let ping = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert_eq!(pinged(&ping), ids(&world, &["*17TPB"]), "K14");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG? K6 (unconfirmed intent): /whitelist_17 matches names case-sensitively, unlike the config"]
async fn whitelist_matches_names_in_any_case() {
    let world = World::start(GuildSpec::public().runner_names("```\nRunner:10/10\n```")).await;
    command_expect(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "runner",
            &[("tower_start", 9), ("end_enter", 9)],
        ),
        UPDATED,
    )
    .await;
    let content = config(&world).await;
    let lines: Vec<&str> = content
        .lines()
        .filter(|l| l.to_lowercase().starts_with("runner:"))
        .collect();
    assert_eq!(lines.len(), 1, "add replaces Runner: {content:?}");
    assert!(lines[0].ends_with(":9/9"), "{content:?}");
    command_expect(
        &world,
        "whitelist_17",
        whitelist("remove", "RUNNER", &[]),
        UPDATED,
    )
    .await;
    assert_eq!(config(&world).await, written(&[]), "remove matches runner");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG K7: /whitelist_17 add without split times writes 0/0 instead of failing"]
async fn whitelist_add_requires_split_times() {
    let world = World::start(GuildSpec::public().runner_names("```\nrunner:10/10\n```")).await;
    let reply = command(
        &world,
        "whitelist_17",
        whitelist("add_or_update", "other", &[]),
    )
    .await;
    assert_eq!(
        reply,
        format!("{COMMAND_FAILED}failed to get value for first structure option.")
    );
    assert_eq!(config(&world).await, "```\nrunner:10/10\n```");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "BUG K8: /whitelist_17 split times over 255 wrap (300 becomes 44) instead of being refused"]
async fn whitelist_refuses_times_over_255() {
    let world = World::start(GuildSpec::public().runner_names("```\nrunner:10/10\n```")).await;
    let reply = command(
        &world,
        "whitelist_17",
        whitelist(
            "add_or_update",
            "other",
            &[("tower_start", 300), ("end_enter", 10)],
        ),
    )
    .await;
    assert!(
        reply.starts_with(COMMAND_FAILED),
        "an error reply: {reply:?}"
    );
    assert_eq!(config(&world).await, "```\nrunner:10/10\n```");
    world.assert_discord_contract();
}

const UUID: &str = "e2e00000000000000000000000000001";

const TIMES17: &[(&str, u64)] = &[("tower_start", 1), ("end_enter", 9)];

/// `/whitelist_17 action:add_or_update ign:<name>` with the splits.
fn add(name: &str, times: &[(&str, u64)]) -> Value {
    let mut options = vec![opt("action", "add_or_update"), opt("ign", name)];
    options.extend(times.iter().map(|(n, v)| opt(n, *v)));
    Value::Array(options)
}

/// `/whitelist_17 action:remove ign:<name>`.
fn remove(name: &str) -> Value {
    Value::Array(vec![opt("action", "remove"), opt("ign", name)])
}

/// `/whitelist_17 action:<name>` with no other option.
fn action(name: &str) -> Value {
    Value::Array(vec![opt("action", name)])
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

/// `/whitelist_17 action:list`: the first message and every runner line, across the
/// follow-up messages, once `runners` lines have arrived.
async fn list(world: &World, runners: usize) -> (String, Vec<String>) {
    let token = world.discord.run_command("whitelist_17", action("list"));
    let log = || world.report();
    let first = world.discord.reply(&token, &log).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    // The header is the first line; the runner block follows it in the same message.
    let header = first.lines().next().unwrap_or_default().to_owned();
    let lines = eventually(
        &format!("{runners} runner lines in /whitelist_17 list"),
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

/// Only the runner lines of `/whitelist_17 action:list`, for brevity.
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
            .roles(&["*17T2:0"])
            .runner_names("```\nalice:1/5\n```"),
    )
    .await;
    assert_eq!(
        command(&world, "whitelist_17", add("e2e_runner", TIMES17)).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 2).await;
    assert_eq!(header, "Whitelist is on. 2 runners.");
    assert_eq!(lines, ["alice:1/5", "e2e_runner:1/9"]);
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;

    let mut with_finish = TIMES17.to_vec();
    with_finish.push(("finish", 12));
    assert_eq!(
        command(&world, "whitelist_17", add("e2e_runner", &with_finish)).await,
        "Updated config!"
    );
    assert_eq!(runners(&world, 2).await, ["alice:1/5", "e2e_runner:1/9/12"]);
    assert_eq!(
        command(&world, "whitelist_17", remove("alice")).await,
        "Updated config!"
    );
    assert_eq!(runners(&world, 1).await, ["e2e_runner:1/9/12"]);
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
    let reply = command(&world, "whitelist_17", remove("alice")).await;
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
        command(&world, "whitelist_17", add("alice", TIMES17)).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 1).await;
    assert_eq!(header, "Whitelist is on. 1 runners.");
    assert_eq!(lines, ["alice:1/9"]);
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
    let reply = command(&world, "whitelist_17", add("alice", TIMES17)).await;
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
    // WLU-01 and WLU-03. /whitelist_uuid_17 keeps its flat options.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("```\nalice:1/5\n```"),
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
            "whitelist_uuid_17",
            uuid_options("add_or_update", TIMES17)
        )
        .await,
        "Updated config!"
    );
    assert_eq!(
        runners(&world, 2).await,
        vec!["alice:1/5".to_owned(), format!("{UUID}:1/9")]
    );
    world.paceman.send(&fixture("1.7.10/01-tower_start.json"));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(
        command(&world, "whitelist_uuid_17", uuid_options("remove", &[])).await,
        "Updated config!"
    );
    assert_eq!(runners(&world, 1).await, ["alice:1/5"]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn later_chat_does_not_prevent_importing_the_config() {
    // WL-10, fixed: the import reads the newest config message the bot wrote,
    // not the newest message in the channel.
    let world = World::start(
        GuildSpec::public()
            .runner_names("```\nalice:1/5\n```")
            .message(
                RUNNER_NAMES_CHANNEL,
                crate::harness::discord::OWNER_NAME,
                "chat",
            ),
    )
    .await;
    assert_eq!(
        command(&world, "whitelist_17", add("e2e_runner", TIMES17)).await,
        "Updated config!"
    );
    assert_eq!(runners(&world, 2).await, ["alice:1/5", "e2e_runner:1/9"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_matches_names_case_insensitively() {
    // WL-13, fixed.
    let world = World::start(GuildSpec::public().runner_names("```\nAlice:1/5\n```")).await;
    assert_eq!(
        command(&world, "whitelist_17", remove("alice")).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 0).await;
    assert_eq!(header, "Whitelist is on. 0 runners.");
    assert!(lines.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_split_is_rejected() {
    // WL-14: still a BUG, values above 255 wrap instead of being rejected.
    let world = World::start(GuildSpec::public().runner_names("```\nalice:1/5\n```")).await;
    let mut times = TIMES17.to_vec();
    times[0].1 = 300;
    let reply = command(&world, "whitelist_17", add("e2e_runner", &times)).await;
    assert_ne!(reply, "Updated config!");
    assert_eq!(runners(&world, 1).await, ["alice:1/5"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_off_empty_and_sorted_runners() {
    // WL-16: the header states the mode; runners are sorted case-insensitively
    // and keep the case they were typed in; the finish is shown when stored.
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    let (header, lines) = list(&world, 0).await;
    assert_eq!(header, "Whitelist is off. 0 runners.");
    assert!(lines.is_empty());

    assert_eq!(
        command(&world, "whitelist_17", add("bob", TIMES17)).await,
        "Updated config!"
    );
    let mut finished = TIMES17.to_vec();
    finished.push(("finish", 12));
    assert_eq!(
        command(&world, "whitelist_17", add("Zed", &finished)).await,
        "Updated config!"
    );
    assert_eq!(
        command(&world, "whitelist_17", add("Alice", TIMES17)).await,
        "Updated config!"
    );
    let (header, lines) = list(&world, 3).await;
    assert_eq!(header, "Whitelist is on. 3 runners.");
    assert_eq!(lines, ["Alice:1/9", "bob:1/9", "Zed:1/9/12",]);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn enable_and_disable_switch_modes_and_keep_runners() {
    // WL-17. Discord shows the switch; paces follow it.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*17T2:0"])
            .runner_names("```\nalice:1/5\n```"),
    )
    .await;
    let reply = command(&world, "whitelist_17", action("disable")).await;
    assert_eq!(
        reply,
        "Whitelist is off. Paces of every live runner are sent."
    );
    let (header, lines) = list(&world, 1).await;
    assert_eq!(header, "Whitelist is off. 1 runners.");
    assert_eq!(lines, ["alice:1/5"]);
    world.paceman.send(&crate::harness::live(
        fixture("1.7.10/01-tower_start.json"),
        "unlisted_runner",
    ));
    world.wait_for_message(PACE_CHANNEL, 1).await;

    let reply = command(&world, "whitelist_17", action("enable")).await;
    assert_eq!(
        reply,
        "Whitelist is on. Only whitelisted runners get pings in this server."
    );
    let (header, lines) = list(&world, 1).await;
    assert_eq!(header, "Whitelist is on. 1 runners.");
    assert_eq!(lines, ["alice:1/5"]);
    world.paceman.send(&crate::harness::live(
        fixture("1.7.10/01-tower_start.json"),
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
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    assert_eq!(
        command(&world, "whitelist_17", add("alice", TIMES17)).await,
        "Updated config!"
    );
    assert_eq!(
        command(&world, "whitelist_17", remove("alice")).await,
        "Updated config!"
    );
    let (header, _) = list(&world, 0).await;
    assert_eq!(header, "Whitelist is on. 0 runners.");
    world.paceman.send(&crate::harness::live(
        fixture("1.7.10/01-tower_start.json"),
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
    let world = World::start(GuildSpec::public().roles(&["*17T2:0"])).await;
    // A burst: all the adds are in flight before any reply is read.
    let tokens: Vec<String> = (0..120)
        .map(|i| {
            world
                .discord
                .run_command("whitelist_17", add(&format!("runner{i:03}"), TIMES17))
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
    let expected: Vec<String> = (0..120).map(|i| format!("runner{i:03}:1/9")).collect();
    assert_eq!(lines, expected);
    let token = world.discord.run_command("whitelist_17", action("list"));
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
            .roles(&["*17T2:0"])
            .runner_names("```\nalice:1/5\n```"),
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
        "carol:1/1",
    );
    world
        .discord
        .edit_message(RUNNER_NAMES_CHANNEL, &config, "```\nbob:1/1\n```");
    world
        .discord
        .rename_channel(RUNNER_NAMES_CHANNEL, "renamed-names");
    world.discord.delete_channel("renamed-names");

    world.paceman.send(&crate::harness::live(
        fixture("1.7.10/01-tower_start.json"),
        "unlisted_runner",
    ));
    world.wait_for_log("is not in the runners channel", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());
    assert_eq!(runners(&world, 1).await, ["alice:1/5"]);
    assert_eq!(requests_about(&world, &channel), before);
    world.assert_discord_contract();
}
