use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::Connection;

use crate::{
    cache::PlayerCacheEntry,
    log::{Log, LogLevel},
    store::{
        db::{load_all, open_connection},
        GuildRecord, Store,
    },
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "pacemanbot-store-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn db(&self) -> PathBuf {
        self.0.join("bot.db")
    }

    fn files_starting_with(&self, prefix: &str) -> Vec<PathBuf> {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(prefix)
            })
            .collect()
    }

    fn file_count(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_log() -> Arc<Log> {
    Arc::new(Log {
        log_level: LogLevel::Error,
        webhook_url: String::new(),
        webhook_name: String::new(),
        bot_token: String::new(),
    })
}

fn sample(guild_id: u64) -> GuildRecord {
    let mut players = HashMap::new();
    players.insert(
        "steve".to_string(),
        PlayerCacheEntry {
            name: "Steve".to_string(),
            first_structure: 5,
            second_structure: 10,
            blind: 15,
            eye_spy: 20,
            end_enter: 25,
            finish: Some(40),
        },
    );
    players.insert(
        "00000000-0000-0000-0000-000000000001".to_string(),
        PlayerCacheEntry {
            name: "00000000-0000-0000-0000-000000000001".to_string(),
            ..PlayerCacheEntry::default()
        },
    );
    let mut leaderboard = HashMap::new();
    leaderboard.insert("Steve".to_string(), 2_345_678);
    GuildRecord {
        guild_id,
        name: format!("Guild {}", guild_id),
        pace_channel: Some(111),
        private: true,
        lb_channel: Some(222),
        lb_message: Some(333),
        lb_legacy: false,
        whitelist_migrated: true,
        lb_migrated: true,
        players,
        leaderboard,
    }
}

fn read_all(path: &Path) -> Vec<GuildRecord> {
    let mut conn = open_connection(path).unwrap();
    let mut records = load_all(&mut conn).unwrap();
    records.sort_by_key(|record| record.guild_id);
    records
}

fn count_rows(path: &Path, table: &str, guild_id: u64) -> i64 {
    let conn = Connection::open(path).unwrap();
    conn.query_row(
        &format!("SELECT COUNT(*) FROM {} WHERE guild_id = ?1", table),
        [guild_id as i64],
        |row| row.get(0),
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn round_trip_keeps_every_field() {
    let dir = TempDir::new("round-trip");
    let store = Store::open(dir.db(), test_log()).unwrap();
    let record = sample(1);
    store.set(record.clone());
    store.close();
    assert_eq!(read_all(&dir.db()), vec![record]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_removes_players_and_leaderboard() {
    let dir = TempDir::new("cascade");
    let store = Store::open(dir.db(), test_log()).unwrap();
    store.set(sample(1));
    store.set(sample(2));
    store.close();

    let store = Store::open(dir.db(), test_log()).unwrap();
    store.remove(1);
    store.close();

    assert_eq!(read_all(&dir.db()), vec![sample(2)]);
    assert_eq!(count_rows(&dir.db(), "players", 1), 0);
    assert_eq!(count_rows(&dir.db(), "leaderboard", 1), 0);
    assert_eq!(count_rows(&dir.db(), "players", 2), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn latest_write_wins() {
    let dir = TempDir::new("latest");
    let store = Store::open(dir.db(), test_log()).unwrap();
    let mut first = sample(1);
    first.name = "first".to_string();
    store.set(first);
    let mut second = sample(1);
    second.name = "second".to_string();
    second.players.clear();
    store.set(second);
    let mut last = sample(1);
    last.name = "last".to_string();
    last.leaderboard.clear();
    store.set(last.clone());
    assert_eq!(store.snapshot(), vec![last.clone()]);
    store.close();
    assert_eq!(read_all(&dir.db()), vec![last]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retries_after_the_lock_is_released() {
    let dir = TempDir::new("retry");
    let store = Store::open_with(dir.db(), test_log(), Duration::from_millis(20)).unwrap();
    let locker = Connection::open(dir.db()).unwrap();
    locker.execute_batch("BEGIN EXCLUSIVE").unwrap();

    let record = sample(1);
    store.set(record.clone());
    // The first attempt waits out the 2 s busy timeout and fails.
    std::thread::sleep(Duration::from_millis(2500));
    locker.execute_batch("COMMIT").unwrap();
    drop(locker);

    let deadline = Instant::now() + Duration::from_secs(10);
    while read_all(&dir.db()) != vec![record.clone()] {
        assert!(Instant::now() < deadline, "the write was not retried");
        std::thread::sleep(Duration::from_millis(50));
    }
    store.close();
    assert_eq!(read_all(&dir.db()), vec![record]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_with_locked_database_writes_a_recovery_file() {
    let dir = TempDir::new("recovery");
    let store = Store::open(dir.db(), test_log()).unwrap();
    let locker = Connection::open(dir.db()).unwrap();
    locker.execute_batch("BEGIN EXCLUSIVE").unwrap();

    let record = sample(1);
    store.set(record.clone());
    store.close();
    drop(locker);

    let recovery = dir.files_starting_with("bot.db.recovery-");
    assert_eq!(recovery.len(), 1, "expected one recovery file");
    assert_eq!(read_all(&recovery[0]), vec![record]);
    assert_eq!(read_all(&dir.db()), vec![]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_after_close_is_saved_by_the_next_close() {
    let dir = TempDir::new("closed");
    let store = Store::open(dir.db(), test_log()).unwrap();
    store.set(sample(1));
    store.close();
    store.set(sample(2));
    store.remove(1);
    store.close();
    assert_eq!(store.snapshot(), vec![sample(2)]);
    assert_eq!(read_all(&dir.db()), vec![sample(2)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn garbage_file_fails_open_and_stays_identical() {
    let dir = TempDir::new("garbage");
    let garbage = b"this is not a sqlite database, it is plain text\n".repeat(20);
    fs::write(dir.db(), &garbage).unwrap();

    assert!(Store::open(dir.db(), test_log()).is_err());
    assert_eq!(fs::read(dir.db()).unwrap(), garbage);
    assert_eq!(dir.file_count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn newer_schema_is_refused_and_untouched() {
    let dir = TempDir::new("newer");
    {
        let conn = open_connection(&dir.db()).unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
    }
    let before = fs::read(dir.db()).unwrap();

    assert!(Store::open(dir.db(), test_log()).is_err());
    assert_eq!(fs::read(dir.db()).unwrap(), before);
    assert_eq!(dir.file_count(), 1);
}
