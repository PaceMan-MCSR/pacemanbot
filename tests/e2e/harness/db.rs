//! Reads the bot's SQLite file from tests. The bot writes it on its own
//! threads, so a test waits for content with [`wait_for_db`] or reads once
//! the bot has exited.

use std::{path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags};

use super::{eventually, World};

/// Opens the file read-only.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(Duration::from_secs(1))?;
    Ok(conn)
}

/// Runs `f` on a read-only connection to the file at `path`.
pub fn read<T>(
    path: &Path,
    f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    f(&open(path)?)
}

/// Waits until `check` returns `Some` for the file at `path`. A file that
/// cannot be opened or queried yet, or a check that errors, counts as not yet.
pub async fn wait_for_db<T>(
    world: &World,
    path: &Path,
    what: &str,
    check: impl Fn(&Connection) -> rusqlite::Result<Option<T>>,
) -> T {
    let log = || world.report();
    eventually(what, Duration::from_secs(30), &log, || {
        let found = open(path).and_then(|conn| check(&conn)).ok().flatten();
        async move { found }
    })
    .await
}

/// Takes the write lock of the file, as another process writing it would.
/// Release it with [`release`].
pub fn hold_exclusive(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
    conn
}

/// Ends the lock taken by [`hold_exclusive`].
pub fn release(conn: Connection) {
    conn.execute_batch("ROLLBACK").unwrap();
}
