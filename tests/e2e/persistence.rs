//! The SQLite store behind the guild cache: what it holds, what survives
//! signals, restarts and a broken or locked file, and how it follows Discord.
//! Tests read the file read-only through [`db`], waiting for content.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::harness::{
    db::{self, wait_for_db},
    discord::{Fault, GuildSpec, LEADERBOARD_CHANNEL, PACE_CHANNEL, RUNNER_NAMES_CHANNEL},
    fixture, from_tracker, live, split_options, string_option, subcommand, Ready, World,
    CONFIG_LOADED,
};

const RESTORED: &str = "Restored 1 guilds from the database";
const UP_TO_DATE: &str = "Database is up to date.";
const WRITE_RETRY: &str = "Database write failed, will retry";
const DUMPED: &str = "Database could not be updated. Cache saved to";
const UPDATED: &str = "Updated leaderboard";
const RUNNER: &str = "e2e_runner";
const WHITELIST: &str = "```\ne2e_runner:10/10/10/10/10\n```";
const TIMES: &[(&str, u64)] = &[
    ("enter_nether", 1),
    ("enter_fortress", 2),
    ("blind", 3),
    ("eye_spy", 4),
    ("end_enter", 9),
];

#[derive(Debug, PartialEq)]
struct GuildRow {
    name: String,
    pace_channel: Option<i64>,
    private: i64,
    lb_channel: Option<i64>,
}

/// Snowflakes are stored as INTEGER: the u64 bit pattern as i64.
fn snowflake(id: &str) -> i64 {
    id.parse::<u64>().unwrap() as i64
}

fn guild_key(world: &World) -> i64 {
    snowflake(world.discord.guild_id())
}

/// Whether the ping of a pace names the role with this id.
fn pings(message: &Value, role: &str) -> bool {
    message["mention_roles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r.as_str() == Some(role))
}

fn guild_row(conn: &Connection, guild: i64) -> rusqlite::Result<Option<GuildRow>> {
    let mut stmt = conn.prepare(
        "SELECT name, pace_channel, private, lb_channel FROM guilds WHERE guild_id = ?1",
    )?;
    let mut rows = stmt.query_map(params![guild], |r| {
        Ok(GuildRow {
            name: r.get(0)?,
            pace_channel: r.get(1)?,
            private: r.get(2)?,
            lb_channel: r.get(3)?,
        })
    })?;
    rows.next().transpose()
}

fn guild_count(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT COUNT(*) FROM guilds", [], |r| r.get(0))
}

/// Rows of `table` that belong to `guild`.
fn count(conn: &Connection, table: &str, guild: i64) -> rusqlite::Result<i64> {
    conn.query_row(
        &format!("SELECT COUNT(*) FROM {table} WHERE guild_id = ?1"),
        params![guild],
        |r| r.get(0),
    )
}

fn tables(conn: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// The numbers of a whitelist row: the five splits, then the finish.
fn player(
    conn: &Connection,
    guild: i64,
    runner: &str,
) -> rusqlite::Result<Option<Vec<Option<i64>>>> {
    let mut stmt = conn.prepare(
        "SELECT enter_nether, enter_fortress, blind, eye_spy, end_enter, finish \
         FROM players WHERE guild_id = ?1 AND runner = ?2",
    )?;
    let mut rows = stmt.query_map(params![guild, runner], |r| {
        (0..6)
            .map(|i| r.get::<_, Option<i64>>(i))
            .collect::<rusqlite::Result<Vec<_>>>()
    })?;
    rows.next().transpose()
}

/// (runner as written on the board, time in ms) of the guild's board.
fn board(conn: &Connection, guild: i64) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut stmt = conn
        .prepare("SELECT runner, time_ms FROM leaderboard WHERE guild_id = ?1 ORDER BY runner")?;
    let rows = stmt.query_map(params![guild], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// Recovery files of the database at `db`: `<db>.recovery-<seconds>.db`.
fn recovery_files(db: &Path) -> Vec<PathBuf> {
    let prefix = format!("{}.recovery-", db.file_name().unwrap().to_str().unwrap());
    let mut files: Vec<PathBuf> = fs::read_dir(db.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_str().unwrap();
            name.starts_with(&prefix) && name.ends_with(".db")
        })
        .collect();
    files.sort();
    files
}

/// A directory for files outside the bot's own directory, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("pacemanbot-persist-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `/whitelist add_or_update` for `RUNNER` with the given splits.
fn add(name: &str, times: &[(&str, u64)]) -> Value {
    let mut options = vec![string_option("ign", name)];
    options.extend(split_options(times));
    subcommand("add_or_update", options)
}

fn remove(name: &str) -> Value {
    subcommand("remove", vec![string_option("ign", name)])
}

async fn command(world: &World, name: &str, opts: Value) -> String {
    let token = world.discord.run_command(name, opts);
    world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Whitelist lines of `/whitelist list` (`name:splits`).
async fn listed(world: &World) -> Vec<String> {
    let token = world
        .discord
        .run_command("whitelist_115", subcommand("list", vec![]));
    let content = world.discord.reply(&token, &|| world.report()).await["content"]
        .as_str()
        .unwrap()
        .to_owned();
    content
        .lines()
        .filter(|l| l.contains(':'))
        .map(str::to_owned)
        .collect()
}

/// A completion by `RUNNER` at `igt` ms, as the finishes tests build it.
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

fn live_bastion() -> Value {
    live(from_tracker(fixture("1.15.2/02-fortress.json")), RUNNER)
}

/// Discord requests the bot made about one channel's messages with a method.
fn requests_to_messages(world: &World, method: &str, channel: &str) -> usize {
    world
        .discord
        .requests()
        .iter()
        .filter(|r| r.method == method && r.path == format!("/api/v10/channels/{channel}/messages"))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_config_of_a_guild_is_stored() {
    // DB-01: the guild row, the whitelist and the board; no table for roles.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0", "*115FPB", "*115B4:3+runner"])
            .runner_names("```\nalice:1/2/3/4/5\n```")
            .channel(LEADERBOARD_CHANNEL),
    )
    .await;
    let db = world.bot.db_path();
    let guild = guild_key(&world);
    wait_for_db(&world, &db, "the config to be stored", |c| {
        Ok(player(c, guild, "alice")?.is_some().then_some(()))
    })
    .await;
    let expected = GuildRow {
        name: "PaceMan E2E".into(),
        pace_channel: Some(snowflake(&world.discord.channel_id(PACE_CHANNEL).unwrap())),
        private: 1,
        lb_channel: Some(snowflake(
            &world.discord.channel_id(LEADERBOARD_CHANNEL).unwrap(),
        )),
    };
    let (stored, names, alice) = db::read(&db, |c| {
        Ok((guild_row(c, guild)?, tables(c)?, player(c, guild, "alice")?))
    })
    .unwrap();
    assert_eq!(stored, Some(expected));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(names, ["guilds", "leaderboard", "players"]);
    assert_eq!(
        alice,
        Some(vec![Some(1), Some(2), Some(3), Some(4), Some(5), None])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn whitelist_commands_change_the_player_rows() {
    // DB-02: add_or_update and remove; the finish stays NULL when omitted.
    let world = World::start(GuildSpec::public().runner_names("```\nalice:1/2/3/4/5\n```")).await;
    let db = world.bot.db_path();
    let guild = guild_key(&world);
    wait_for_db(&world, &db, "alice to be stored", |c| {
        Ok(player(c, guild, "alice")?.map(|_| ()))
    })
    .await;

    assert_eq!(
        command(&world, "whitelist_115", add(RUNNER, TIMES)).await,
        "Updated config!"
    );
    let added = vec![Some(1), Some(2), Some(3), Some(4), Some(9), None];
    wait_for_db(&world, &db, "e2e_runner to be stored", |c| {
        Ok((player(c, guild, RUNNER)? == Some(added.clone())).then_some(()))
    })
    .await;

    let mut with_finish = TIMES.to_vec();
    with_finish.push(("finish", 12));
    assert_eq!(
        command(&world, "whitelist_115", add(RUNNER, &with_finish)).await,
        "Updated config!"
    );
    wait_for_db(&world, &db, "the finish to be stored", |c| {
        let finished = player(c, guild, RUNNER)?.map(|row| row[5]) == Some(Some(12));
        Ok(finished.then_some(()))
    })
    .await;

    assert_eq!(
        command(&world, "whitelist_115", remove("alice")).await,
        "Updated config!"
    );
    wait_for_db(&world, &db, "alice to be removed", |c| {
        Ok(player(c, guild, "alice")?.is_none().then_some(()))
    })
    .await;
    assert!(db::read(&db, |c| player(c, guild, RUNNER))
        .unwrap()
        .is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_guild_deletes_its_rows_from_every_table() {
    // DB-04: the second guild's rows stay.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST)
            .channel(LEADERBOARD_CHANNEL),
    )
    .guild(
        GuildSpec::public()
            .roles(&["*115F4:0"])
            .runner_names(WHITELIST),
    )
    .start()
    .await;
    let db = world.bot.db_path();
    let gone = guild_key(&world);
    let kept = snowflake(world.discord.guild(1).guild_id());
    world.paceman.send(&completion(500_000));
    world.wait_for_log(UPDATED, 1).await;
    wait_for_db(&world, &db, "the board and whitelist of the guild", |c| {
        let stored = board(c, gone)?.len() == 1 && player(c, gone, RUNNER)?.is_some();
        Ok(stored.then_some(()))
    })
    .await;

    world.discord.remove_guild(false);
    wait_for_db(
        &world,
        &db,
        "the removed guild to leave the database",
        |c| Ok(guild_row(c, gone)?.is_none().then_some(())),
    )
    .await;
    let rows = db::read(&db, |c| {
        ["guilds", "players", "leaderboard"]
            .iter()
            .map(|t| count(c, t, gone))
            .collect::<rusqlite::Result<Vec<_>>>()
    })
    .unwrap();
    assert_eq!(rows, [0, 0, 0]);
    assert_eq!(db::read(&db, |c| count(c, "players", kept)).unwrap(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finish_survives_a_config_reload() {
    // DB-05: the board row is written by the finish and kept by a reload.
    let world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST)
            .channel(LEADERBOARD_CHANNEL),
    )
    .await;
    let db = world.bot.db_path();
    let guild = guild_key(&world);
    let loaded = world.log_count(CONFIG_LOADED);
    world.paceman.send(&completion(500_000));
    world.wait_for_log(UPDATED, 1).await;
    wait_for_db(&world, &db, "the leaderboard row", |c| {
        Ok((board(c, guild)?.len() == 1).then_some(()))
    })
    .await;

    world.discord.create_role("*115F3:0");
    world.wait_for_log(CONFIG_LOADED, loaded + 1).await;
    assert_eq!(
        command(&world, "whitelist_115", add("marker", TIMES)).await,
        "Updated config!"
    );
    wait_for_db(&world, &db, "the marker to be stored", |c| {
        Ok(player(c, guild, "marker")?.is_some().then_some(()))
    })
    .await;
    let kept = db::read(&db, |c| board(c, guild)).unwrap();
    let times: Vec<i64> = kept.iter().map(|(_, ms)| *ms).collect();
    assert_eq!(times, [500_000]);
}

/// A whitelist change made just before a signal must reach the file.
async fn a_change_survives_the_signal(signal: &str) {
    let mut world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    assert_eq!(
        command(&world, "whitelist_115", add(RUNNER, TIMES)).await,
        "Updated config!"
    );
    let status = world.stop_bot(signal).await;
    assert_eq!(status.code(), Some(0), "{status:?}\n{}", world.report());
    world.wait_for_log(UP_TO_DATE, 1).await;
    let db = world.bot.db_path();
    let stored = db::read(&db, |c| player(c, guild_key(&world), RUNNER)).unwrap();
    assert_eq!(
        stored,
        Some(vec![Some(1), Some(2), Some(3), Some(4), Some(9), None])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sigterm_saves_the_last_change() {
    // DB-06.
    a_change_survives_the_signal("TERM").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sigint_saves_the_last_change() {
    // DB-06.
    a_change_survives_the_signal("INT").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sighup_saves_the_last_change() {
    // DB-06.
    a_change_survives_the_signal("HUP").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_of_whitelist_commands_is_all_stored_before_exit() {
    // DB-07: forty adds in flight at once, none waited for before the next.
    let mut world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    let tokens: Vec<String> = (0..40)
        .map(|i| {
            world
                .discord
                .run_command("whitelist_115", add(&format!("runner{i:02}"), TIMES))
        })
        .collect();
    for token in &tokens {
        assert_eq!(
            world.discord.reply(token, &|| world.report()).await["content"],
            "Updated config!"
        );
    }
    assert_eq!(listed(&world).await.len(), 40);
    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.wait_for_log(UP_TO_DATE, 1).await;
    let db = world.bot.db_path();
    let stored = db::read(&db, |c| count(c, "players", guild_key(&world))).unwrap();
    assert_eq!(stored, 40);
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_with_an_unreadable_runner_names_channel_keeps_the_import() {
    // DB-08: after the import the old channel is never read, so a fault on it
    // changes nothing: the restored guild keeps its runners and pings them.
    let mut world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST),
    )
    .await;
    let channel = world.discord.channel_id(RUNNER_NAMES_CHANNEL).unwrap();
    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.discord.fail(Fault::new(
        "GET",
        &format!("/channels/{channel}/messages"),
        500,
        0,
    ));
    let gets = requests_to_messages(&world, "GET", &channel);

    let restored = world.log_count(RESTORED);
    world.start_bot().await;
    world.wait_for_log(RESTORED, restored + 1).await;
    assert_eq!(requests_to_messages(&world, "GET", &channel), gets);

    world
        .paceman
        .send(&from_tracker(fixture("1.15.2/02-fortress.json")));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(pings(&ping, &role_id(&world, "*115F2:0")), "{ping}");
    world.assert_discord_contract();
}

fn role_id(world: &World, name: &str) -> String {
    world.discord.role_id(name).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guild_absent_while_stopped_keeps_its_rows() {
    // DB-09, changed: READY is not used to prune, so a guild that Discord
    // stopped listing while the bot was off keeps its rows.
    let mut world = World::build(GuildSpec::public().roles(&["*115F2:0"]))
        .guild(GuildSpec::public().roles(&["*115F2:0"]))
        .start()
        .await;
    let db = world.bot.db_path();
    let gone = guild_key(&world);
    wait_for_db(&world, &db, "both guilds to be stored", |c| {
        Ok((guild_count(c)? == 2).then_some(()))
    })
    .await;

    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.wait_for_log(UP_TO_DATE, 1).await;
    world.discord.remove_guild(false);
    world.start_bot().await;
    world.paceman.send(&live_bastion());
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert_eq!(db::read(&db, guild_count).unwrap(), 2);
    assert!(db::read(&db, |c| guild_row(c, gone)).unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outage_keeps_the_rows_and_a_removal_deletes_them() {
    // DB-16: an outage (GUILD_DELETE with unavailable) keeps the guild's rows;
    // a real removal deletes them.
    let world = World::build(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST),
    )
    .guild(GuildSpec::public().roles(&["*115F2:0"]))
    .start()
    .await;
    let db = world.bot.db_path();
    let gone = guild_key(&world);
    wait_for_db(&world, &db, "the guild to be stored", |c| {
        Ok(player(c, gone, RUNNER)?.map(|_| ()))
    })
    .await;

    world.discord.remove_guild(true);
    world.paceman.send(&live_bastion());
    world.wait_for_log("in guild name: PaceMan E2E 2.", 1).await;
    assert_eq!(db::read(&db, |c| count(c, "players", gone)).unwrap(), 1);
    assert!(db::read(&db, |c| guild_row(c, gone)).unwrap().is_some());

    world.discord.remove_guild(false);
    wait_for_db(&world, &db, "the removed guild to be deleted", |c| {
        Ok(guild_row(c, gone)?.is_none().then_some(()))
    })
    .await;
    assert_eq!(db::read(&db, |c| count(c, "players", gone)).unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_public_guild_stores_no_players_for_its_live_runners() {
    // DB-10: the default split of a live runner in a public guild is not config.
    let mut world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    world.paceman.send(&live_bastion());
    world.wait_for_message(PACE_CHANNEL, 1).await;

    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.wait_for_log(UP_TO_DATE, 1).await;
    let db = world.bot.db_path();
    let guild = guild_key(&world);
    let (guilds, players, private) = db::read(&db, |c| {
        Ok((
            guild_count(c)?,
            count(c, "players", guild)?,
            guild_row(c, guild)?.map(|g| g.private),
        ))
    })
    .unwrap();
    assert_eq!(guilds, 1);
    assert_eq!(players, 0);
    assert_eq!(private, Some(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_database_keeps_paces_and_restores_from_the_dump() {
    // DB-11: paces flow while the file is locked; the dump holds the last
    // whitelist change, and copying it over the file restores it.
    let mut world = World::start(
        GuildSpec::public()
            .roles(&["*115F2:0"])
            .runner_names(WHITELIST),
    )
    .await;
    let db = world.bot.db_path();
    let guild = guild_key(&world);
    wait_for_db(&world, &db, "the guild to be stored", |c| {
        Ok(player(c, guild, RUNNER)?.map(|_| ()))
    })
    .await;

    let lock = db::hold_exclusive(&db);
    assert_eq!(
        command(&world, "whitelist_115", add("carol", TIMES)).await,
        "Updated config!"
    );
    world
        .paceman
        .send(&from_tracker(fixture("1.15.2/02-fortress.json")));
    let ping = world.wait_for_message(PACE_CHANNEL, 1).await;
    assert!(pings(&ping, &role_id(&world, "*115F2:0")), "{ping}");

    let status = world.stop_bot("TERM").await;
    assert_eq!(status.code(), Some(0), "{}", world.report());
    world.wait_for_log(DUMPED, 1).await;
    let dumps = recovery_files(&db);
    assert_eq!(dumps.len(), 1, "{dumps:?}");
    assert!(world.bot.log().contains(&dumps[0].display().to_string()));
    let (carol, runner) = db::read(&dumps[0], |c| {
        Ok((player(c, guild, "carol")?, player(c, guild, RUNNER)?))
    })
    .unwrap();
    assert!(carol.is_some() && runner.is_some());

    db::release(lock);
    fs::copy(&dumps[0], &db).unwrap();
    let restored = world.log_count(RESTORED);
    world.start_bot().await;
    world.wait_for_log(RESTORED, restored + 1).await;
    assert_eq!(listed(&world).await.len(), 2);

    world
        .paceman
        .send(&from_tracker(fixture("1.15.2/02-fortress.json")));
    let second = world.wait_for_message(PACE_CHANNEL, 2).await;
    assert!(pings(&second, &role_id(&world, "*115F2:0")), "{second}");
    world.assert_discord_contract();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_locked_for_a_while_is_written_once_released() {
    // DB-12: the write retries on its own; no further Discord event is needed.
    let world = World::start(GuildSpec::public().roles(&["*115F2:0"])).await;
    let db = world.bot.db_path();
    let guild = guild_key(&world);
    wait_for_db(&world, &db, "the guild to be stored", |c| {
        Ok(guild_row(c, guild)?.map(|_| ()))
    })
    .await;

    let lock = db::hold_exclusive(&db);
    assert_eq!(
        command(&world, "whitelist_115", add("dave", TIMES)).await,
        "Updated config!"
    );
    world.wait_for_log(WRITE_RETRY, 1).await;
    db::release(lock);
    wait_for_db(
        &world,
        &db,
        "the runner to be written after the lock",
        |c| Ok(player(c, guild, "dave")?.map(|_| ())),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_database_file_stops_the_bot_untouched() {
    // DB-13, changed: an unreadable file stops the bot before it talks to
    // Discord; the file is left byte-identical and no recovery file appears.
    let scratch = Scratch::new("garbage");
    let db = scratch.file("pacemanbot-1.15.db");
    let garbage = vec![b'x'; 4096];
    fs::write(&db, &garbage).unwrap();
    let mut world = World::build(GuildSpec::public().roles(&["*115F2:0"]))
        .env("BOT_DB_PATH", Some(db.to_str().unwrap()))
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(20)).await;
    assert!(!status.success(), "{status:?}");
    world
        .wait_for_log(&format!("Database unavailable: {}:", db.display()), 1)
        .await;
    assert_eq!(fs::read(&db).unwrap(), garbage);
    assert!(recovery_files(&db).is_empty());
    assert!(world.discord.requests().is_empty(), "{}", world.report());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_closes_the_database_cleanly() {
    // DB-14: a bad token exits non-zero, leaves no journal and a valid file.
    let scratch = Scratch::new("startup");
    let db = scratch.file("pacemanbot-1.15.db");
    let mut world = World::build(GuildSpec::public())
        .env("BOT_DB_PATH", Some(db.to_str().unwrap()))
        .env("BOT_TOKEN", Some("wrong.token.value"))
        .until(Ready::Spawned)
        .start()
        .await;
    let status = world.bot.wait_exit(Duration::from_secs(20)).await;
    assert!(!status.success(), "{status:?}");
    world
        .discord
        .expect_violations(&["missing or wrong `Authorization: Bot <token>` header"]);
    assert!(!scratch.file("pacemanbot-1.15.db-journal").exists());
    let (version, check) = db::read(&db, |c| {
        let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let check: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        Ok((version, check))
    })
    .unwrap();
    assert_eq!((version, check.as_str()), (1, "ok"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_in_a_missing_directory_is_created() {
    // DB-15: BOT_DB_PATH may name directories that do not exist yet.
    let scratch = Scratch::new("nested");
    let db = scratch.file("state/deeper/pacemanbot-1.15.db");
    let world = World::build(GuildSpec::public().roles(&["*115F2:0"]))
        .env("BOT_DB_PATH", Some(db.to_str().unwrap()))
        .start()
        .await;
    world
        .wait_for_log(
            &format!("Restored 0 guilds from the database: {}", db.display()),
            1,
        )
        .await;
    wait_for_db(&world, &db, "the guild to be stored", |c| {
        Ok(guild_row(c, guild_key(&world))?.map(|_| ()))
    })
    .await;
    assert!(db.exists());
}
