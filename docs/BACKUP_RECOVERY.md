# DebtChaser — offline backups and guarded restoration

**Status:** source committed only. Windows compilation and running the tests are deliberately postponed until v1.

## Where the files live

- Active SQLite: %LOCALAPPDATA%\DebtChaser\debtchaser.sqlite3
- Private snapshots: %LOCALAPPDATA%\DebtChaser\backups
- Temporary staged restore: %LOCALAPPDATA%\DebtChaser\restore-staged.sqlite3
- Restart marker: %LOCALAPPDATA%\DebtChaser\restore-pending.flag

All of these paths are local to the Windows profile, not the public source checkout.
The backups are **ordinary, unencrypted SQLite files**. Windows disk encryption
and OS account security are separate concerns. Never upload real backup files or
bank records to the public repository.

## Backups

- A nonempty database is snapshot at first saved change or startup and then, at most
  once per 24 hours when the app is opened or a change is saved.
- Up to **10 rotating automatic** snapshots (auto-*.sqlite3) are retained.
- Backup now and Save a backup as... create explicit copies that are never rotated.
- Every legacy workbook or Sparkasse batch import creates a safety snapshot
  *before* financial records are changed. If that snapshot fails, the import aborts.
- A snapshot before restoring another database is also kept independently,
  even when the user confirms the restoration.
- Snapshot creation uses SQLite VACUUM INTO, not a file copy of an open WAL
  database, and checks file integrity, FK constraints, known schema version and
  aggregate balances before publishing the finished backup.
- Backup creation never overwrites an existing destination.

Automatic backups are not continuous synchronization: changes since the newest
completed snapshot might be absent if the machine fails. Make a manual backup
before significant changes, or after a long editing session. Backups stored on the
same disk do not protect against disk loss; copy verified backups privately to a
separate trusted storage device.

## Restoring

1. Choose Backups & recovery, then Choose a database backup.
2. DebtChaser opens the selected database read-only and checks its contents.
   It refuses damaged, incompatible and unsupported-schema files.
3. Review the counts of people, debts and payments. They may be *older* than
   your active database. No restore is automatic.
4. Choose Schedule restore and lock editing.
5. The app creates a separate **pre-restore safety backup**, stages a validated
   SQLite snapshot in AppData, and writes a pending marker.
6. While a restore is queued, financial editing is blocked. You can cancel
   the queued restore without affecting current records.
7. Close DebtChaser and reopen it. The startup path checks and finishes the
   pending swap before opening SQLite for normal use.
8. The original database is retained as a rollback snapshot. If the swap
   fails or appears incomplete, startup attempts to put the original database
   back before enabling regular operation.

**No files from a real user are committed to GitHub.**
Only fictional unit test data and implementation source live in this repository.

## Safety limits and v1 validation

- Version 1 accepts backups with the current DebtChaser schema version only.
- An independently running second instance of DebtChaser or an SQLite editor
  must be closed before startup restoration; otherwise database files may be
  locked or SQLite sidecars may still be active.
- Validation and SQLite snapshots are synchronous in this source-only milestone;
  test UI responsiveness with large databases before declaring the Windows
  build stable.
- Rollback snapshots on the same disk are a safety net, not a substitute for
  offline backups.
- Source tests cover: exact balances, corrupted backups, double backup paths,
  cancelling a staged restoration, interrupted rename recovery, and missing
  staged files.
- At the **v1 build**, additionally test WAL mode, file locks, read-only media,
  power-loss fault scenarios, disk-full conditions, backup rotation, migration
  compatibility and Windows Defender/antivirus interaction on the target PC.

Reference: https://www.sqlite.org/lang_vacuum.html and https://www.sqlite.org/backup.html.
