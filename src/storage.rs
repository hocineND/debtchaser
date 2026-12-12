use rusqlite::{Connection, OptionalExtension, Result as SqlResult};
use std::{env, fs, io, path::{Path, PathBuf}};

pub const SCHEMA_VERSION: i64 = 5;

const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/001_initial.sql")),
    (2, include_str!("../migrations/002_history.sql")),
    (3, include_str!("../migrations/003_payment_corrections.sql")),
    (4, include_str!("../migrations/004_legacy_import.sql")),
    (5, include_str!("../migrations/005_bank_import.sql")),
];

pub fn default_database_path() -> io::Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| env::var_os("APPDATA").map(PathBuf::from))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Windows AppData directory unavailable"))?;
    Ok(base.join("DebtChaser").join("debtchaser.sqlite3"))
}

pub fn open(path: &Path) -> SqlResult<Connection> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|_| rusqlite::Error::InvalidPath(parent.to_path_buf()))?;
    }
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );"
    )?;
    for &(version, sql) in MIGRATIONS {
        let installed: Option<i64> = tx.query_row(
            "SELECT version FROM schema_migrations WHERE version = ?1",
            [version], |r| r.get(0),
        ).optional()?;
        if installed.is_none() {
            tx.execute_batch(sql)?;
            tx.execute("INSERT INTO schema_migrations(version) VALUES(?1)", [version])?;
        }
    }
    tx.commit()?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn creates_database_and_schema_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let db = open(&path).unwrap();
        let count: i64 = db.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='payments'",
            [], |r| r.get(0)
        ).unwrap();
        assert_eq!(count, 1);
        let versions: i64 = db.query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0)).unwrap();
        assert_eq!(versions, SCHEMA_VERSION);
        drop(db);
        let db = open(&path).unwrap();
        let versions_again: i64 = db.query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0)).unwrap();
        assert_eq!(versions_again, SCHEMA_VERSION);
    }
}
