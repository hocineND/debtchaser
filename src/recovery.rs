//! Offline SQLite snapshots and restart-based restoration.
//! Never copy a live WAL database file: VACUUM INTO captures a consistent,
//! standalone snapshot. A pending restore is applied only before opening SQLite.
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use rusqlite::{Connection, OpenFlags};

use crate::storage::SCHEMA_VERSION;

const AUTO_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const AUTO_KEEP: usize = 10;
const MAX_BACKUP_SIZE: u64 = 512 * 1024 * 1024;
const STAGED: &str = "restore-staged.sqlite3";
const PENDING: &str = "restore-pending.flag";
const ORIGINAL: &str = "restore-previous.sqlite3";

#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub path: PathBuf,
    pub name: String,
    pub size_bytes: u64,
    pub modified: SystemTime,
}
#[derive(Debug, Clone)]
pub struct BackupSummary {
    pub people: i64,
    pub debts: i64,
    pub payments: i64,
    pub schema_version: i64,
}
fn problem(e: impl std::fmt::Display) -> String { e.to_string() }
fn stamp() -> String {
    let n = SystemTime::now().duration_since(UNIX_EPOCH)
        .unwrap_or_default().as_nanos();
    format!("{n:020}")
}
fn app_dir(database: &Path) -> Result<&Path, String> {
    database.parent().ok_or_else(|| "No application data directory".into())
}
fn backup_folder(database: &Path) -> Result<PathBuf, String> {
    Ok(app_dir(database)?.join("backups"))
}
fn sibling(database: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(app_dir(database)?.join(name))
}
fn sidecar(database: &Path, suffix: &str) -> PathBuf {
    let mut name = database.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}
fn ensure_no_sidecars(database: &Path) -> Result<(), String> {
    for suffix in ["-wal", "-shm", "-journal"] {
        if sidecar(database, suffix).exists() {
            return Err("Another SQLite connection or journal file is still present. Close other DebtChaser windows, then restart.".into());
        }
    }
    Ok(())
}
/// Thoroughly validate an untrusted database without migrating or editing it.
pub fn inspect(path: &Path) -> Result<BackupSummary, String> {
    let meta = fs::metadata(path).map_err(problem)?;
    if !meta.is_file() || meta.len() < 100 || meta.len() > MAX_BACKUP_SIZE {
        return Err("Invalid or oversized SQLite backup file".into());
    }
    let mut file = File::open(path).map_err(problem)?;
    let mut magic = [0u8; 16];
    file.read_exact(&mut magic).map_err(problem)?;
    if &magic != b"SQLite format 3\0" {
        return Err("Selected file is not a SQLite database".into());
    }
    drop(file);
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(problem)?;
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(problem)?;
    if integrity != "ok" {
        return Err("Database integrity check failed".into());
    }
    let mut foreign_keys = db.prepare("PRAGMA foreign_key_check").map_err(problem)?;
    if foreign_keys.exists([]).map_err(problem)? {
        return Err("Database contains broken foreign-key references".into());
    }
    drop(foreign_keys);
    let version: Option<i64> = db.query_row(
        "SELECT max(version) FROM schema_migrations", [], |r| r.get(0),
    ).map_err(|_| "Not a DebtChaser backup (migration history missing)".to_owned())?;
    if version != Some(SCHEMA_VERSION) {
        return Err(format!("Unsupported backup schema {:?}; expected version {SCHEMA_VERSION}", version));
    }
    let installed: i64 = db.query_row(
        "SELECT count(*) FROM schema_migrations
         WHERE version BETWEEN 1 AND ?1",
        [SCHEMA_VERSION], |r| r.get(0),
    ).map_err(problem)?;
    if installed != SCHEMA_VERSION {
        return Err("Backup migration history is incomplete".into());
    }
    for table in ["people", "debts", "payments", "debt_balances",
                  "debt_history", "legacy_workbook_import", "imported_bank_payments"] {
        let found: i64 = db.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name=?1 AND type IN ('table','view')",
            [table], |r| r.get(0),
        ).map_err(problem)?;
        if found != 1 { return Err(format!("Backup is missing {table}")); }
    }
    let bad_balances: i64 = db.query_row(
        "SELECT count(*) FROM debt_balances
         WHERE principal_cents<=0 OR paid_cents<0 OR paid_cents>principal_cents
            OR remaining_cents<0 OR remaining_cents+paid_cents!=principal_cents",
        [], |r| r.get(0),
    ).map_err(problem)?;
    if bad_balances != 0 { return Err("Backup contains inconsistent debt balances".into()); }
    let count = |table: &str| -> Result<i64, String> {
        db.query_row(
            &format!("SELECT count(*) FROM {table}"), [], |r| r.get(0),
        ).map_err(problem)
    };
    Ok(BackupSummary {
        people: count("people")?,
        debts: count("debts")?,
        payments: count("payments")?,
        schema_version: SCHEMA_VERSION,
    })
}
/// Consistent SQLite snapshot including committed WAL changes; destination
/// must not exist. Keep temporary file in the same folder for atomic rename.
fn snapshot(db: &Connection, target: &Path) -> Result<BackupSummary, String> {
    if target.exists() { return Err("Destination exists; no backup was overwritten".into()); }
    let parent = target.parent().ok_or("Backup destination has no parent directory")?;
    fs::create_dir_all(parent).map_err(problem)?;
    let file = target.file_name().and_then(|n| n.to_str())
        .ok_or("Backup filename is not valid Unicode")?;
    let partial = target.with_file_name(format!(".{file}-{}-{}.partial",
        std::process::id(), stamp()));
    if partial.exists() { return Err("Temporary backup file already exists".into()); }
    let result = (|| {
        let path = partial.to_str().ok_or("Backup path is not valid Unicode")?;
        db.execute("VACUUM main INTO ?1", [path]).map_err(problem)?;
        let summary = inspect(&partial)?;
        fs::rename(&partial, target).map_err(problem)?;
        Ok(summary)
    })();
    if result.is_err() { let _ = fs::remove_file(&partial); }
    result
}
pub fn manual_backup(db: &Connection, target: &Path) -> Result<BackupSummary, String> {
    if target.extension().and_then(|x| x.to_str())
        .map(|x| x.eq_ignore_ascii_case("sqlite3")) != Some(true) {
        return Err("Choose a filename ending in .sqlite3".into());
    }
    snapshot(db, target)
}
pub fn list_backups(database: &Path) -> Result<Vec<BackupInfo>, String> {
    let folder = backup_folder(database)?;
    if !folder.exists() { return Ok(Vec::new()); }
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(problem)? {
        let entry = entry.map_err(problem)?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".sqlite3") || !(
            name.starts_with("auto-") || name.starts_with("pre-restore-")
            || name.starts_with("rollback-") || name.starts_with("manual-")) { continue; }
        let meta = entry.metadata().map_err(problem)?;
        if meta.is_file() {
            files.push(BackupInfo {
                path: entry.path(),
                name,
                size_bytes: meta.len(),
                modified: meta.modified().unwrap_or(UNIX_EPOCH),
            });
        }
    }
    files.sort_by(|a,b| b.name.cmp(&a.name));
    Ok(files)
}
fn rotate_automatic(database: &Path) -> Result<(), String> {
    let mut auto: Vec<_> = list_backups(database)?.into_iter()
        .filter(|item| item.name.starts_with("auto-")).collect();
    auto.sort_by(|a,b| b.name.cmp(&a.name));
    for excess in auto.into_iter().skip(AUTO_KEEP) {
        fs::remove_file(excess.path).map_err(problem)?;
    }
    Ok(())
}
/// Automatic snapshots are created on startup/after saved changes at most once
/// per 24 h. An empty newly-created database does not produce a useless backup.
pub fn auto_backup(db: &Connection, database: &Path) -> Result<Option<PathBuf>, String> {
    let any: i64 = db.query_row(
        "SELECT (SELECT count(*) FROM people) + (SELECT count(*) FROM debts)",
        [], |r| r.get(0),
    ).map_err(problem)?;
    if any == 0 { return Ok(None); }
    if list_backups(database)?.iter().any(|entry| {
        entry.name.starts_with("auto-") &&
            entry.modified.elapsed().is_ok_and(|age| age < AUTO_INTERVAL)
    }) {
        return Ok(None);
    }
    let path = backup_folder(database)?.join(format!("auto-{}.sqlite3", stamp()));
    snapshot(db, &path)?;
    rotate_automatic(database)?;
    Ok(Some(path))
}
/// Create an explicit snapshot under the app's private backup directory.
/// These user-requested snapshots are never removed by automatic rotation.
pub fn backup_now(db: &Connection, database: &Path) -> Result<PathBuf, String> {
    let path = backup_folder(database)?.join(format!("manual-{}.sqlite3", stamp()));
    snapshot(db, &path)?;
    Ok(path)
}
/// Save a *separate* snapshot before any replacement is scheduled. Pre-restore
/// backups are deliberately not rotated automatically.
fn pre_restore_backup(db: &Connection, database: &Path) -> Result<PathBuf, String> {
    let path = backup_folder(database)?.join(format!("pre-restore-{}.sqlite3", stamp()));
    snapshot(db, &path)?;
    Ok(path)
}
fn checkpoint_and_close(database: &Path) -> Result<(), String> {
    if !database.exists() { return Err("Current database is missing; restore cancelled".into()); }
    let db = Connection::open(database).map_err(problem)?;
    let (busy, _log, _done): (i64,i64,i64) = db.query_row(
        "PRAGMA wal_checkpoint(TRUNCATE)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).map_err(problem)?;
    if busy != 0 { return Err("Database is busy; close other application windows".into()); }
    drop(db);
    ensure_no_sidecars(database)
}
/// Validates the selected backup, takes a pre-restore snapshot, and stages an
/// immutable standalone copy. The running SQLite connection stays untouched.
/// Returns the safety backup path; restoration happens only on the next launch.
pub fn stage_restore(
    db: &Connection,
    database: &Path,
    candidate: &Path,
) -> Result<(BackupSummary, PathBuf), String> {
    if sibling(database, PENDING)?.exists()
        || sibling(database, STAGED)?.exists()
        || sibling(database, ORIGINAL)?.exists() {
        return Err("A previous restore is still pending. Restart and resolve it first.".into());
    }
    let canonical_candidate = fs::canonicalize(candidate).map_err(problem)?;
    let canonical_current = fs::canonicalize(database).map_err(problem)?;
    if canonical_candidate == canonical_current {
        return Err("Cannot restore from the active database itself".into());
    }
    let summary = inspect(candidate)?;
    let safety = pre_restore_backup(db, database)?;
    let stage = sibling(database, STAGED)?;
    // VACUUM from the read-only backup to normalize any journaling.
    let source = Connection::open_with_flags(candidate, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(problem)?;
    if let Err(e) = snapshot(&source, &stage) {
        let _ = fs::remove_file(&stage);
        return Err(format!("Restore not queued: {e}; safety backup retained at {}", safety.display()));
    }
    drop(source);
    if inspect(&stage).is_err() {
        let _ = fs::remove_file(&stage);
        return Err("Staged database failed validation. Current records are untouched.".into());
    }
    let marker = sibling(database, PENDING)?;
    let pending = fs::OpenOptions::new().write(true).create_new(true)
        .open(&marker).map_err(problem);
    match pending {
        Ok(mut file) => {
            if let Err(e) = file.write_all(b"DebtChaser restore staged: restart required\n")
                .and_then(|_|file.sync_all()) {
                let _ = fs::remove_file(marker);
                let _ = fs::remove_file(stage);
                return Err(format!("Restore marker could not be saved: {e}"));
            }
            Ok((summary,safety))
        }
        Err(e) => {
            let _ = fs::remove_file(stage);
            Err(format!("Restore marker could not be created: {e}"))
        }
    }
}
/// A staged restore is a pending destructive change. UI must block edits
/// until the app restarts or the staging is cancelled explicitly.
pub fn is_restore_pending(database: &Path) -> bool {
    sibling(database, PENDING).is_ok_and(|path| path.exists())
}
pub fn cancel_pending(database: &Path) -> Result<(), String> {
    let marker = sibling(database, PENDING)?;
    let staged = sibling(database, STAGED)?;
    let previous = sibling(database, ORIGINAL)?;
    if previous.exists() {
        return Err("A restore was interrupted during file replacement; restart to recover first".into());
    }
    if staged.exists() { fs::remove_file(staged).map_err(problem)?; }
    if marker.exists() { fs::remove_file(marker).map_err(problem)?; }
    Ok(())
}
/// Safe restart-time swap. Never open the target database in the application
/// until any pending restore has finished or the previous file is recovered.
pub fn apply_pending(database: &Path) -> Result<bool, String> {
    let marker = sibling(database, PENDING)?;
    let staged = sibling(database, STAGED)?;
    let previous = sibling(database, ORIGINAL)?;
    if !marker.exists() {
        if previous.exists() && !database.exists() {
            fs::rename(&previous, database).map_err(problem)?;
            return Err("Recovered previous database after an interrupted restore".into());
        }
        if previous.exists() && database.exists() {
            // Previous launch completed the swap but could have failed before
            // archiving the rollback copy. Never block future restores forever.
            if let Err(e) = inspect(database) {
                let rejected = sibling(database, &format!("restore-invalid-{}.sqlite3", stamp()))?;
                fs::rename(database, rejected).map_err(problem)?;
                fs::rename(&previous, database).map_err(problem)?;
                return Err(format!("Current database failed validation; recovered prior data: {e}"));
            }
            preserve_previous(database, &previous)?;
        }
        return Ok(false);
    }
    if previous.exists() && !database.exists() {
        // Crash after moving the live DB but before installing the staged one.
        fs::rename(&previous, database).map_err(problem)?;
        let _ = fs::remove_file(&marker);
        let _ = fs::remove_file(&staged);
        return Err("Interrupted restore rolled back to your original data".into());
    }
    if !staged.exists() && database.exists() && previous.exists() {
        // Crash after promoting the stage but before clearing the marker.
        if inspect(database).is_err() {
            fs::remove_file(database).map_err(problem)?;
            fs::rename(&previous,database).map_err(problem)?;
            let _ = fs::remove_file(marker);
            return Err("Unverified restore rolled back to the original database".into());
        }
        fs::remove_file(marker).map_err(problem)?;
        preserve_previous(database, &previous)?;
        return Ok(true);
    }
    if previous.exists() {
        return Err("Restore recovery files are inconsistent. No files have been overwritten.".into());
    }
    if !staged.exists() {
        let _ = fs::remove_file(marker);
        return Err("Staged restore file is missing; active records left untouched".into());
    }
    inspect(&staged)?;
    checkpoint_and_close(database)?;
    fs::rename(database, &previous).map_err(problem)?;
    if let Err(e) = fs::rename(&staged, database) {
        let rollback = fs::rename(&previous, database);
        if rollback.is_ok() {
            let _ = fs::remove_file(&marker);
            return Err(format!("Restore failed; original data restored: {e}"));
        }
        return Err(format!("Restore failed, and original database remains at {}: {e}",previous.display()));
    }
    if let Err(e) = inspect(database) {
        // Don't erase an invalid candidate before giving the previous file
        // a chance to take its original path again.
        let rejected = sibling(database, &format!("restore-invalid-{}.sqlite3", stamp()))?;
        fs::rename(database, rejected).map_err(problem)?;
        fs::rename(&previous,database).map_err(problem)?;
        let _ = fs::remove_file(marker);
        return Err(format!("Restored backup failed validation, original data recovered: {e}"));
    }
    fs::remove_file(marker).map_err(problem)?;
    preserve_previous(database, &previous)?;
    Ok(true)
}
fn preserve_previous(database: &Path, previous: &Path) -> Result<(), String> {
    if previous.exists() {
        fs::create_dir_all(backup_folder(database)?).map_err(problem)?;
        let target = backup_folder(database)?.join(format!("rollback-{}.sqlite3",stamp()));
        fs::rename(previous,target).map_err(problem)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{create_person,create_debt,record_payment,Direction,Method};
    #[test]
    fn backup_and_restore_preserve_exact_balances() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("debtchaser.sqlite3");
        let mut db = crate::storage::open(&db_path).unwrap();
        let person = create_person(&db,"Fictional Contact").unwrap();
        let debt = create_debt(&db,person,Direction::IOwe,12_345,"2026-01-03","").unwrap();
        record_payment(&mut db,debt,2_345,"2026-01-04",Method::Cash,"").unwrap();
        let snapshot_path = dir.path().join("saved.sqlite3");
        let summary = manual_backup(&db,&snapshot_path).unwrap();
        assert_eq!((summary.people,summary.debts,summary.payments),(1,1,1));
        assert!(manual_backup(&db,&snapshot_path).is_err());
        let second = create_debt(&db,person,Direction::OwedToMe,7_000,"2026-01-05","").unwrap();
        assert!(second>0);
        let (_,safety)=stage_restore(&db,&db_path,&snapshot_path).unwrap();
        assert!(safety.exists());
        drop(db);
        assert!(apply_pending(&db_path).unwrap());
        let recovered = crate::storage::open(&db_path).unwrap();
        let count:i64=recovered.query_row("SELECT count(*) FROM debts",[],|r|r.get(0)).unwrap();
        assert_eq!(count,1);
        let remaining:i64=recovered.query_row(
            "SELECT remaining_cents FROM debt_balances WHERE id=?1",[debt],|r|r.get(0)
        ).unwrap();
        assert_eq!(remaining,10_000);
        assert!(list_backups(&db_path).unwrap().len()>=2);
    }
    #[test]
    fn incomplete_migration_history_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("debtchaser.sqlite3");
        let db = crate::storage::open(&db_path).unwrap();
        db.execute("DELETE FROM schema_migrations WHERE version = 2", []).unwrap();
        drop(db);
        assert!(inspect(&db_path).is_err());
    }

    #[test]
    fn corrupt_restore_candidate_does_not_change_live_data() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("debtchaser.sqlite3");
        let db=crate::storage::open(&path).unwrap();
        let person=create_person(&db,"Example").unwrap();
        let bad=dir.path().join("bad.sqlite3");
        fs::write(&bad,b"not a database").unwrap();
        assert!(stage_restore(&db,&path,&bad).is_err());
        assert_eq!(db.query_row("SELECT count(*) FROM people",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(person,1);
    }
    #[test]
    fn cancelling_a_queued_restore_keeps_the_active_database() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("debtchaser.sqlite3");
        let db = crate::storage::open(&db_path).unwrap();
        let person = create_person(&db,"Fictional Person").unwrap();
        let save = dir.path().join("snapshot.sqlite3");
        manual_backup(&db,&save).unwrap();
        let original = create_debt(&db,person,Direction::IOwe,10_000,"2026-01-03","").unwrap();
        assert_eq!(original,1);
        stage_restore(&db,&db_path,&save).unwrap();
        assert!(is_restore_pending(&db_path));
        cancel_pending(&db_path).unwrap();
        assert!(!is_restore_pending(&db_path));
        drop(db);
        assert!(!apply_pending(&db_path).unwrap());
        let reopened = crate::storage::open(&db_path).unwrap();
        let count: i64 = reopened.query_row(
            "SELECT count(*) FROM debts",[],|r|r.get(0)
        ).unwrap();
        assert_eq!(count,1);
    }
    #[test]
    fn interruption_between_file_renames_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("debtchaser.sqlite3");
        let db = crate::storage::open(&db_path).unwrap();
        create_person(&db,"Fictional Example").unwrap();
        let path = dir.path().join("saved.sqlite3");
        manual_backup(&db,&path).unwrap();
        stage_restore(&db,&db_path,&path).unwrap();
        drop(db);
        // Model a crash after the original is moved out, before the stage
        // is installed. On next launch no empty database may be created.
        fs::rename(&db_path,dir.path().join(ORIGINAL)).unwrap();
        assert!(apply_pending(&db_path).is_err());
        assert!(db_path.exists());
        assert!(!is_restore_pending(&db_path));
        let reopened = crate::storage::open(&db_path).unwrap();
        let count: i64 = reopened.query_row(
            "SELECT count(*) FROM people",[],|r|r.get(0)
        ).unwrap();
        assert_eq!(count,1);
    }
    #[test]
    fn invalid_file_and_missing_staged_restore_do_not_destroy_data() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("debtchaser.sqlite3");
        let db=crate::storage::open(&path).unwrap();
        create_person(&db,"Test Person").unwrap();
        let bad=dir.path().join("invalid.sqlite3");
        fs::write(&bad,b"not sqlite").unwrap();
        assert!(inspect(&bad).is_err());
        let copy=dir.path().join("saved.sqlite3");
        manual_backup(&db,&copy).unwrap();
        stage_restore(&db,&path,&copy).unwrap();
        drop(db);
        fs::remove_file(dir.path().join(STAGED)).unwrap();
        assert!(apply_pending(&path).is_err());
        assert!(!is_restore_pending(&path));
        let reopened=crate::storage::open(&path).unwrap();
        assert_eq!(reopened.query_row("SELECT count(*) FROM people",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    #[test]
    fn a_daily_backup_is_not_created_for_empty_data() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("debtchaser.sqlite3");
        let db=crate::storage::open(&path).unwrap();
        assert!(auto_backup(&db,&path).unwrap().is_none());
        create_person(&db,"Fictional Person").unwrap();
        assert!(auto_backup(&db,&path).unwrap().is_some());
        assert!(auto_backup(&db,&path).unwrap().is_none());
    }
}
