//! /pace_channel and /lb_channel: a server chooses the channels the bot uses,
//! the database keeps the choice, and Discord changes to those channels are
//! followed or ignored as the design says.

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::harness::{
    db::{self, wait_for_db},
    discord::{GuildSpec, LEADERBOARD_CHANNEL, OWNER_ID, OWNER_NAME, PACE_CHANNEL},
    fixture, from_tracker, live, subcommand, Ready, World,
};

const UPDATED: &str = "Updated leaderboard";
const RUNNER: &str = "e2e_runner";

/// A completion by `RUNNER` at `igt` ms.
fn completion(igt: u64) -> Value {
    let mut finish = from_tracker(fixture("1.15.2/06-completion.json"));
    let last = finish["eventList"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    last["igt"] = json!(igt);
    last["rta"] = json!(igt);
    finish
}

/// The owner runs `/<name> set` (or another subcommand) in `channel`; returns the reply.
async fn run_in(world: &World, channel: &str, name: &str, sub: &str) -> String {
    let token = world
        .discord
        .run_command_as(OWNER_ID, channel, name, subcommand(sub, vec![]));
    world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn snowflake(id: &str) -> i64 {
    id.parse::<u64>().unwrap() as i64
}

/// One column of the guild's row, or None when it is NULL.
fn column(conn: &Connection, guild: &str, name: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        &format!("SELECT {name} FROM guilds WHERE guild_id = ?1"),
        params![snowflake(guild)],
        |r| r.get(0),
    )
}

/// Discord GET requests for the messages of one channel.
fn gets_of(world: &World, channel: &str) -> usize {
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == "GET" && r.path == format!("/api/v10/channels/{channel}/messages"))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn pace_channel_set_moves_paces_and_survives_a_restart() {
    // CH-01: any text channel can get the paces; running the command again
    // moves them; a restart keeps the choice.
    let mut world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .channel("bastion-feed"),
    )
    .await;
    let db = world.bot.db_path();
    let guild = world.discord.guild_id().to_owned();
    let feed = world.discord.channel_id("bastion-feed").unwrap();
    assert_eq!(
        run_in(&world, "bastion-feed", "pace_channel_115", "set").await,
        format!("Paces will be sent in <#{feed}>.")
    );
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        RUNNER,
    ));
    world.wait_for_message("bastion-feed", 1).await;
    assert!(world.discord.messages(PACE_CHANNEL).is_empty());

    let home = world.discord.channel_id(PACE_CHANNEL).unwrap();
    assert_eq!(
        run_in(&world, PACE_CHANNEL, "pace_channel_115", "set").await,
        format!("Paces will be sent in <#{home}>.")
    );
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        RUNNER,
    ));
    world.wait_for_message(PACE_CHANNEL, 1).await;
    assert_eq!(world.discord.messages("bastion-feed").len(), 1);

    world.stop_and_save().await;
    world.start_bot().await;
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        RUNNER,
    ));
    world.wait_for_message(PACE_CHANNEL, 2).await;
    let stored = wait_for_db(&world, &db, "the pace channel row", |c| {
        Ok(column(c, &guild, "pace_channel")?.filter(|id| *id == snowflake(&home)))
    })
    .await;
    assert_eq!(stored, snowflake(&home));
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guild_without_the_old_names_posts_nothing_until_pace_channel_is_set() {
    // CH-02: no #other-versions and no runner-names: nothing is posted, the
    // validation says what to run, and /pace_channel_115 set starts the paces.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .without_pace_channel()
            .channel("general"),
    )
    .guild(GuildSpec::public().roles(&["*115F2:0"]))
    .until(Ready::Connected)
    .start()
    .await;
    world.wait_for_log(crate::harness::CONFIG_LOADED, 2).await;
    assert_eq!(
        world
            .discord
            .reply(
                &world
                    .discord
                    .run_command_as(OWNER_ID, "general", "validate_config_115", json!([])),
                &|| world.report()
            )
            .await["content"],
        "Error: no pace channel is set. Run /pace_channel_115 set in the channel that should get paces."
    );
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        RUNNER,
    ));
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert!(world.discord.messages("general").is_empty());

    assert_eq!(
        run_in(&world, "general", "pace_channel_115", "set").await,
        format!(
            "Paces will be sent in <#{}>.",
            world.discord.channel_id("general").unwrap()
        )
    );
    let token = world
        .discord
        .run_command_as(OWNER_ID, "general", "validate_config_115", json!([]));
    let reply = world.discord.reply(&token, &|| world.report()).await;
    assert!(reply["content"]
        .as_str()
        .unwrap()
        .starts_with("Config validation successful! Bot will send paces in <#"));
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        RUNNER,
    ));
    world.wait_for_message("general", 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thread_is_refused_for_pace_channel() {
    // CH-03: a thread cannot hold the paces; the setting stays as it was.
    let mut world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    let db = world.bot.db_path();
    let guild = world.discord.guild_id().to_owned();
    let home = snowflake(&world.discord.channel_id(PACE_CHANNEL).unwrap());
    world.discord.create_thread(PACE_CHANNEL, "a-thread");
    let reply = run_in(&world, "a-thread", "pace_channel_115", "set").await;
    assert!(!reply.starts_with("Paces will be sent in"), "{reply}");
    world.stop_and_save().await;
    let stored = db::read(&db, |c| column(c, &guild, "pace_channel")).unwrap();
    assert_eq!(stored, Some(home));
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_pace_or_leaderboard_channel_clears_its_setting() {
    // CH-04: the database forgets a deleted channel; nothing else changes.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .channel(LEADERBOARD_CHANNEL),
    )
    .until(Ready::Connected)
    .start()
    .await;
    let db = world.bot.db_path();
    let guild = world.discord.guild_id().to_owned();
    wait_for_db(&world, &db, "the leaderboard channel to be stored", |c| {
        Ok(column(c, &guild, "lb_channel")?.map(|_| ()))
    })
    .await;

    world.discord.delete_channel(PACE_CHANNEL);
    wait_for_db(&world, &db, "the pace channel to be cleared", |c| {
        Ok(column(c, &guild, "pace_channel")?.is_none().then_some(()))
    })
    .await;
    world.discord.delete_channel(LEADERBOARD_CHANNEL);
    wait_for_db(&world, &db, "the leaderboard channel to be cleared", |c| {
        let cleared = column(c, &guild, "lb_channel")?.is_none()
            && column(c, &guild, "lb_message")?.is_none()
            && column(c, &guild, "lb_legacy")? == Some(0);
        Ok(cleared.then_some(()))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_deleted_while_stopped_is_cleared_at_the_next_start() {
    let mut world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    let db = world.bot.db_path();
    let guild = world.discord.guild_id().to_owned();
    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.discord.delete_channel(PACE_CHANNEL);
    world.start_bot().await;
    wait_for_db(&world, &db, "the pace channel to be cleared", |c| {
        Ok(column(c, &guild, "pace_channel")?.is_none().then_some(()))
    })
    .await;
    world.wait_for_log("no longer exists.", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_configured_channel_changes_nothing() {
    // CH-05: the settings are ids; a new name keeps the channel in use.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .channel(LEADERBOARD_CHANNEL),
    )
    .until(Ready::Connected)
    .start()
    .await;
    let db = world.bot.db_path();
    let guild = world.discord.guild_id().to_owned();
    let home = snowflake(&world.discord.channel_id(PACE_CHANNEL).unwrap());
    wait_for_db(&world, &db, "the config to be stored", |c| {
        Ok(column(c, &guild, "lb_channel")?.map(|_| ()))
    })
    .await;
    world.discord.rename_channel(PACE_CHANNEL, "renamed-pace");
    world
        .discord
        .rename_channel(LEADERBOARD_CHANNEL, "renamed-board");
    assert_eq!(
        db::read(&db, |c| column(c, &guild, "pace_channel")).unwrap(),
        Some(home)
    );
    world.paceman.send(&live(
        from_tracker(fixture("1.15.2/02-fortress.json")),
        RUNNER,
    ));
    world.wait_for_message("renamed-pace", 1).await;
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_leaderboard_is_created_in_a_busy_channel_and_then_edited() {
    // CH-06: /lb_channel_115 set in a channel with chat: the next finish posts a
    // new board, the one after edits it, and the bot never reads the channel.
    // A board is kept by whitelist servers only, so the runner is listed.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\ne2e_runner:1/1/1/1/1\n```")
            .channel("board")
            .message("board", OWNER_NAME, "chat before the board"),
    )
    .start()
    .await;
    assert_eq!(
        run_in(&world, "board", "lb_channel_115", "set").await,
        format!(
            "The leaderboard is shown in <#{}>.",
            world.discord.channel_id("board").unwrap()
        )
    );
    world.paceman.send(&completion(500_000));
    world.wait_for_log(UPDATED, 1).await;
    let board = world.discord.messages("board");
    assert_eq!(board.len(), 2);
    assert_eq!(board[1]["author"]["id"], crate::harness::discord::BOT_ID);
    let id = board[1]["id"].clone();

    world.paceman.send(&completion(480_000));
    world.wait_for_log(UPDATED, 2).await;
    let board = world.discord.messages("board");
    assert_eq!(board.len(), 2);
    assert_eq!(board[1]["id"], id);
    assert!(board[1]["content"].as_str().unwrap().contains("`8:00`"));
    let channel = world.discord.channel_id("board").unwrap();
    assert_eq!(gets_of(&world, &channel), 0);

    // Unset: finishes stop touching the board.
    assert_eq!(
        run_in(&world, "board", "lb_channel_115", "unset").await,
        "This server has no leaderboard channel now."
    );
    world.paceman.send(&completion(470_000));
    world.wait_for_message(PACE_CHANNEL, 3).await;
    assert_eq!(world.log_count(UPDATED), 2);
    assert_eq!(world.discord.messages("board").len(), 2);
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_board_survives_a_restart_and_moving_the_channel() {
    // CH-07: the message id is stored; a restart edits it; a new channel gets
    // a new board and the old one stays as it was.
    // A board is kept by whitelist servers only, so the runner is listed.
    let mut world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names("```\ne2e_runner:1/1/1/1/1\n```")
            .channel("board")
            .channel("board-two"),
    )
    .start()
    .await;
    run_in(&world, "board", "lb_channel_115", "set").await;
    world.paceman.send(&completion(500_000));
    world.wait_for_log(UPDATED, 1).await;
    let first = world.discord.messages("board")[0]["id"].clone();

    world.stop_and_save().await;
    world.start_bot().await;
    world.paceman.send(&completion(490_000));
    world.wait_for_log(UPDATED, 2).await;
    assert_eq!(world.discord.messages("board").len(), 1);
    assert_eq!(world.discord.messages("board")[0]["id"], first);
    let before_move = world.discord.messages("board")[0]["content"].clone();

    assert_eq!(
        run_in(&world, "board-two", "lb_channel_115", "set").await,
        format!(
            "The leaderboard is shown in <#{}>.",
            world.discord.channel_id("board-two").unwrap()
        )
    );
    world.paceman.send(&completion(480_000));
    world.wait_for_log(UPDATED, 3).await;
    assert_eq!(world.discord.messages("board-two").len(), 1);
    // The old board keeps its last text.
    assert_eq!(world.discord.messages("board")[0]["content"], before_move);
    world.assert_discord_contract();
}
