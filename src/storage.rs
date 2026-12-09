use rusqlite::{Connection, Result as SqlResult};
use std::{env, fs, io, path::{Path, PathBuf}};

const MIGRATION: &str = include_str!("../migrations/001_initial.sql");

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
    tx.execute_batch(MIGRATION)?;
    tx.commit()?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn creates_database_and_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db = open(&dir.path().join("test.sqlite3")).unwrap();
        let count: i64 = db.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='payments'", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 1);
    }
}
