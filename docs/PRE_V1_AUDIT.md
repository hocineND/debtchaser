# DebtChaser — source-only pre-v1 audit

This is a **static review**, not a compiler or runtime verification. No Rust
compilation, unit tests, GitHub Actions runs or Windows GUI tests were triggered
for this audit.

## Target

- Windows-only, native Rust/Iced (0.14), SQLite, EUR integer cents.
- No telemetry, online bank access, background synchronization or Electron.
- Public GitHub source; no private personal names, balances or bank exports.
- Version remains 0.1.0 until the explicitly authorized first v1 build.

## Improvements committed in this batch

- The ledger rejects newly recorded installments against archived debts
  or archived people; fictional regression tests were added.
- The backup verifier requires the complete SQLite schema migration sequence,
  not just the highest reported migration number.
- Sorting debt records by date places entries with unknown legacy dates last
  in both ascending and descending order; a fictional regression test was added.
- The debts UI shows visible ascending/descending direction beside the chosen
  sort and supports dismissal of status/error messages.
- The private-file ignore rules now cover SQLite3 WAL and shared-memory sidecar
  files, logs and generated Windows release output.
- A manual-only Windows build and draft release workflow was added to the
  development branch. It cannot run on push; it requires main, package version
  1.0.0, and a committed Cargo.lock.
- A standalone Windows build script runs with Cargo/Rust and **does not require Git**.

## Pre-v1 risks requiring actual tests

1. **Compiler/API compatibility.** The current UI and import/recovery code
   has not been type-checked or executed. Tests are code, not test results.
   Confirm Iced, Calamine, rusqlite and Rust toolchain compatibility in the
   first Windows compilation.
2. **SQLite fault recovery.** Verify restore behavior with WAL journal
   sidecars, second instances, abrupt shutdown, interrupted renames and
   locked/read-only disks, not only clean success scenarios.
3. **Financial import equivalence.** Compare all debt, receivable, opening
   balance and dated payment totals against a PRIVATE copy of the user's old
   OnlyOffice/Excel workbook. Formula caches can be stale.
4. **Sparkasse export variance.** Validate recognized headers and
   encodings against fictional fixtures with real format structure.
   Duplicate fingerprints are hints, not universal bank transaction IDs.
5. **UI responsiveness/accessibility.** CSV and SQLite operations currently
   execute synchronously in event handlers. Test window responsiveness,
   keyboard interaction, focus and small-screen layouts.
6. **Scale.** Some lists currently materialize all matching rows rather than
   using a virtualized table. Test 1,000 / 10,000 rows before claiming
   large-data performance.
7. **Distribution.** v1 is a portable unsigned Windows EXE, not an installer,
   Windows Explorer extension, code-signed package or in-app updater.
8. **Supply chain.** Generate and review Cargo.lock on the first *local*
   v1 build, then commit it before starting the manual Actions workflow.
   Review the source and artifact contents before public release.

## Planned release gate

- First compile via scripts/build-v1.cmd on a Windows machine, after changing
  the package version to 1.0.0.
- Correct all compile and test failures.
- Verify with private data offline and fictional fixtures in public tests.
- Merge validated code to main, with the reviewed Cargo.lock.
- Only then run the workflow_dispatch Windows v1 workflow, first with draft
  creation disabled. Release remains a user-approved action.

See V1_RELEASE.md and BACKUP_RECOVERY.md for the procedures.
