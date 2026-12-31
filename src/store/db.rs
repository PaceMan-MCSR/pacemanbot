use std::{collections::HashMap, error::Error, fs, path::Path, time::Duration};

use rusqlite::{params, Connection, Transaction};

use crate::{cache::PlayerCacheEntry, store::GuildRecord};

pub const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE guilds (
    guild_id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    pace_channel INTEGER,
    private INTEGER NOT NULL DEFAULT 0,
    lb_channel INTEGER,
    lb_message INTEGER,
    lb_legacy INTEGER NOT NULL DEFAULT 0,
    whitelist_migrated INTEGER NOT NULL DEFAULT 0,
    lb_migrated INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE players (
    guild_id INTEGER NOT NULL REFERENCES guilds(guild_id) ON DELETE CASCADE,
    runner TEXT NOT NULL,
    name TEXT NOT NULL,
    first_structure INTEGER NOT NULL,
    second_structure INTEGER NOT NULL,
    blind INTEGER NOT NULL,
    eye_spy INTEGER NOT NULL,
    end_enter INTEGER NOT NULL,
    finish INTEGER,
    PRIMARY KEY (guild_id, runner)
);
CREATE TABLE leaderboard (
    guild_id INTEGER NOT NULL REFERENCES guilds(guild_id) ON DELETE CASCADE,
    runner TEXT NOT NULL,
    time_ms INTEGER NOT NULL,
    PRIMARY KEY (guild_id, runner)
);
";

/// Opens a database file for the bot. A file that is not a database fails at the
/// first pragma, before anything is written. Only an empty file gets the schema.
pub fn open_connection(path: &Path) -> Result<Connection, Box<dyn Error>> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.pragma_update(None, "foreign_keys", true)?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        0 => {
            let tx = conn.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        SCHEMA_VERSION => {}
        newer if newer > SCHEMA_VERSION => {
            return Err(format!(
                "schema version {} is newer than this bot supports ({})",
                newer, SCHEMA_VERSION
            )
            .into())
        }
        other => return Err(format!("unknown schema version {}", other).into()),
    }
    Ok(conn)
}

/// Reads every guild with its players and leaderboard, in one transaction.
pub fn load_all(conn: &mut Connection) -> Result<Vec<GuildRecord>, Box<dyn Error>> {
    let tx = conn.transaction()?;
    let mut guilds: HashMap<u64, GuildRecord> = HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT guild_id, name, pace_channel, private, lb_channel, lb_message, lb_legacy, whitelist_migrated, lb_migrated FROM guilds",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(GuildRecord {
                guild_id: row.get::<_, i64>(0)? as u64,
                name: row.get(1)?,
                pace_channel: row.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                private: row.get::<_, i64>(3)? != 0,
                lb_channel: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                lb_message: row.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                lb_legacy: row.get::<_, i64>(6)? != 0,
                whitelist_migrated: row.get::<_, i64>(7)? != 0,
                lb_migrated: row.get::<_, i64>(8)? != 0,
                players: HashMap::new(),
                leaderboard: HashMap::new(),
            })
        })?;
        for row in rows {
            let record = row?;
            guilds.insert(record.guild_id, record);
        }
    }
    {
        let mut stmt = tx.prepare(
            "SELECT guild_id, runner, name, first_structure, second_structure, blind, eye_spy, end_enter, finish FROM players",
        )?;
        let rows = stmt.query_map([], |row| {
            let runner: String = row.get(1)?;
            let player = PlayerCacheEntry {
                name: row.get(2)?,
                first_structure: row.get::<_, i64>(3)? as u8,
                second_structure: row.get::<_, i64>(4)? as u8,
                blind: row.get::<_, i64>(5)? as u8,
                eye_spy: row.get::<_, i64>(6)? as u8,
                end_enter: row.get::<_, i64>(7)? as u8,
                finish: row.get::<_, Option<i64>>(8)?.map(|v| v as u8),
            };
            Ok((row.get::<_, i64>(0)? as u64, runner, player))
        })?;
        for row in rows {
            let (guild_id, runner, player) = row?;
            if let Some(guild) = guilds.get_mut(&guild_id) {
                guild.players.insert(runner, player);
            }
        }
    }
    {
        let mut stmt = tx.prepare("SELECT guild_id, runner, time_ms FROM leaderboard")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)? as u64,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)? as u64,
            ))
        })?;
        for row in rows {
            let (guild_id, runner, time_ms) = row?;
            if let Some(guild) = guilds.get_mut(&guild_id) {
                guild.leaderboard.insert(runner, time_ms);
            }
        }
    }
    tx.commit()?;
    Ok(guilds.into_values().collect())
}

/// Replaces one guild's stored state in a single transaction. `None` deletes the guild
/// and, through ON DELETE CASCADE, its players and leaderboard.
pub fn write_guild(
    conn: &mut Connection,
    guild_id: u64,
    record: Option<&GuildRecord>,
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    match record {
        None => {
            tx.execute("DELETE FROM guilds WHERE guild_id = ?1", [guild_id as i64])?;
        }
        Some(record) => write_record(&tx, record)?,
    }
    tx.commit()
}

fn write_record(tx: &Transaction, record: &GuildRecord) -> rusqlite::Result<()> {
    let guild_id = record.guild_id as i64;
    tx.execute(
        "INSERT INTO guilds (guild_id, name, pace_channel, private, lb_channel, lb_message, lb_legacy, whitelist_migrated, lb_migrated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(guild_id) DO UPDATE SET
            name = excluded.name, pace_channel = excluded.pace_channel,
            private = excluded.private, lb_channel = excluded.lb_channel,
            lb_message = excluded.lb_message, lb_legacy = excluded.lb_legacy,
            whitelist_migrated = excluded.whitelist_migrated, lb_migrated = excluded.lb_migrated",
        params![
            guild_id,
            record.name,
            record.pace_channel.map(|c| c as i64),
            record.private as i64,
            record.lb_channel.map(|c| c as i64),
            record.lb_message.map(|m| m as i64),
            record.lb_legacy as i64,
            record.whitelist_migrated as i64,
            record.lb_migrated as i64,
        ],
    )?;
    tx.execute("DELETE FROM players WHERE guild_id = ?1", [guild_id])?;
    tx.execute("DELETE FROM leaderboard WHERE guild_id = ?1", [guild_id])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO players (guild_id, runner, name, first_structure, second_structure, blind, eye_spy, end_enter, finish)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (runner, p) in &record.players {
            stmt.execute(params![
                guild_id,
                runner,
                p.name,
                p.first_structure as i64,
                p.second_structure as i64,
                p.blind as i64,
                p.eye_spy as i64,
                p.end_enter as i64,
                p.finish.map(|f| f as i64),
            ])?;
        }
    }
    let mut stmt =
        tx.prepare("INSERT INTO leaderboard (guild_id, runner, time_ms) VALUES (?1, ?2, ?3)")?;
    for (runner, time_ms) in &record.leaderboard {
        stmt.execute(params![guild_id, runner, *time_ms as i64])?;
    }
    Ok(())
}

/// Writes every record to a database that is being created.
pub fn write_all(conn: &mut Connection, records: &[GuildRecord]) -> rusqlite::Result<()> {
    for record in records {
        write_guild(conn, record.guild_id, Some(record))?;
    }
    Ok(())
}
