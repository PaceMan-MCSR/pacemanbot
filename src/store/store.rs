use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fs,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::Connection;
use tokio::runtime::Handle;

use crate::{
    log::Log,
    store::{
        db::{load_all, open_connection, write_all, write_guild},
        GuildRecord,
    },
};

const RETRY_DELAY: Duration = Duration::from_secs(5);
const FINAL_ATTEMPTS: usize = 3;

struct Queue {
    records: HashMap<u64, GuildRecord>,
    dirty: HashSet<u64>,
    closed: bool,
}

/// The database behind the guild cache. Writes happen on one dedicated thread; callers only
/// update the in-memory mirror and mark the guild dirty.
pub struct Store {
    path: PathBuf,
    log: Arc<Log>,
    // The writer thread enters this so that Log::error (which spawns) works off-runtime.
    runtime: Option<Handle>,
    retry_delay: Duration,
    db: Mutex<Connection>,
    queue: Mutex<Queue>,
    wake: Condvar,
    writer: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Store {
    /// Opens the database and loads every stored guild. Fails if the file is not usable;
    /// the caller then stops the bot without touching it.
    pub fn open(path: PathBuf, log: Arc<Log>) -> Result<Arc<Self>, Box<dyn Error>> {
        Self::open_with(path, log, RETRY_DELAY)
    }

    pub(crate) fn open_with(
        path: PathBuf,
        log: Arc<Log>,
        retry_delay: Duration,
    ) -> Result<Arc<Self>, Box<dyn Error>> {
        // Log lines and the restore instructions name the file, so it is absolute from here on.
        let path = std::env::current_dir()
            .map(|dir| dir.join(&path))
            .unwrap_or(path);
        let loaded = open_connection(&path).and_then(|mut conn| {
            let records = load_all(&mut conn)?;
            Ok((conn, records))
        });
        // Nothing is printed here: the caller reports the failure once.
        let (conn, records) = loaded?;
        log.info(&format!(
            "Restored {} guilds from the database: {}",
            records.len(),
            path.display()
        ));
        let store = Arc::new(Store {
            path,
            log,
            runtime: Handle::try_current().ok(),
            retry_delay,
            db: Mutex::new(conn),
            queue: Mutex::new(Queue {
                records: records.into_iter().map(|r| (r.guild_id, r)).collect(),
                dirty: HashSet::new(),
                closed: false,
            }),
            wake: Condvar::new(),
            writer: Mutex::new(None),
        });
        let writer_store = store.clone();
        let handle = std::thread::Builder::new()
            .name("database-writer".to_string())
            .spawn(move || writer_store.run_writer())?;
        *lock(&store.writer) = Some(handle);
        Ok(store)
    }

    /// Every stored guild, as the mirror currently holds it.
    pub fn snapshot(&self) -> Vec<GuildRecord> {
        lock(&self.queue).records.values().cloned().collect()
    }

    /// Queues the latest state of a guild. During close() the final save picks it up.
    pub fn set(&self, record: GuildRecord) {
        let guild_id = record.guild_id;
        self.change(|queue| {
            queue.records.insert(guild_id, record);
            queue.dirty.insert(guild_id);
        });
    }

    /// Queues the deletion of a guild. During close() the final save picks it up.
    pub fn remove(&self, guild_id: u64) {
        self.change(|queue| {
            queue.records.remove(&guild_id);
            queue.dirty.insert(guild_id);
        });
    }

    fn change(&self, apply: impl FnOnce(&mut Queue)) {
        apply(&mut lock(&self.queue));
        self.wake.notify_one();
    }

    fn run_writer(&self) {
        let _runtime = self.runtime.as_ref().map(Handle::enter);
        let mut failing = false;
        let mut retry_at: Option<Instant> = None;
        loop {
            {
                let mut queue = lock(&self.queue);
                loop {
                    if queue.closed {
                        return;
                    }
                    let now = Instant::now();
                    let ready_at = retry_at.unwrap_or(now);
                    queue = if queue.dirty.is_empty() {
                        self.wake
                            .wait(queue)
                            .unwrap_or_else(PoisonError::into_inner)
                    } else if now >= ready_at {
                        break;
                    } else {
                        self.wake
                            .wait_timeout(queue, ready_at - now)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0
                    };
                }
            }
            match self.flush() {
                Ok(()) => {
                    failing = false;
                    retry_at = None;
                }
                Err(err) => {
                    if !failing {
                        self.log
                            .error(&format!("Database write failed, will retry: {}", err));
                        failing = true;
                    }
                    retry_at = Some(Instant::now() + self.retry_delay);
                }
            }
        }
    }

    /// Writes dirty guilds one transaction each. The db lock is taken per guild, so close()
    /// can take over between guilds. A failed guild goes back into the dirty set.
    fn flush(&self) -> rusqlite::Result<()> {
        loop {
            let mut conn = lock(&self.db);
            let (guild_id, record) = {
                let mut queue = lock(&self.queue);
                let Some(&guild_id) = queue.dirty.iter().next() else {
                    return Ok(());
                };
                queue.dirty.remove(&guild_id);
                (guild_id, queue.records.get(&guild_id).cloned())
            };
            if let Err(err) = write_guild(&mut conn, guild_id, record.as_ref()) {
                lock(&self.queue).dirty.insert(guild_id);
                return Err(err);
            }
        }
    }

    /// Stops the writer, saves what is pending and, if the database cannot take it, writes a
    /// recovery file. Calling it again saves only what changed since.
    pub fn close(&self) {
        // Held until the end: a second caller returns only once the save is finished.
        let mut writer = lock(&self.writer);
        let first = {
            let mut queue = lock(&self.queue);
            let first = !queue.closed;
            queue.closed = true;
            first
        };
        self.wake.notify_all();
        if let Some(handle) = writer.take() {
            let _ = handle.join();
        }
        if !first && lock(&self.queue).dirty.is_empty() {
            return;
        }
        let mut result = Ok(());
        for _ in 0..FINAL_ATTEMPTS {
            result = self.flush();
            if result.is_ok() {
                break;
            }
        }
        if result.is_err() {
            match self.dump() {
                Ok(target) => {
                    lock(&self.queue).dirty.clear();
                    self.log.error(&format!(
                        "Database could not be updated. Cache saved to {}. Copy it over {} to restore it.",
                        target.display(),
                        self.path.display()
                    ));
                }
                Err(dump_err) => self.log.error(&format!(
                    "Database could not be updated and the cache dump failed: {}",
                    dump_err
                )),
            }
        } else {
            self.log.info("Database is up to date.");
        }
    }

    /// Writes all records to a new file next to the database, then renames it to a free
    /// `{db}.recovery-{unix}.db`. The database itself is never touched.
    fn dump(&self) -> Result<PathBuf, Box<dyn Error>> {
        let records = self.snapshot();
        let temp = PathBuf::from(format!("{}.recovery.tmp", self.path.display()));
        let _ = fs::remove_file(&temp);
        let written = open_connection(&temp).and_then(|mut conn| {
            write_all(&mut conn, &records)?;
            Ok(())
        });
        if let Err(err) = written {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
        let mut unix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let target = loop {
            let candidate = PathBuf::from(format!("{}.recovery-{}.db", self.path.display(), unix));
            if !candidate.exists() {
                break candidate;
            }
            unix += 1;
        };
        fs::rename(&temp, &target)?;
        Ok(target)
    }
}
