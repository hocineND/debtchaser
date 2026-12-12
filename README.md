# DebtChaser

A native, offline, Windows-only debt and installment tracker built in **Rust**, **Iced** and **SQLite**.

> **Development status:** pre-v1. Source has **not** been compiled, executed or validated yet. The first compilation is intentionally deferred to the v1 release candidate.

## Features being implemented

- Separate **I owe** and **owed to me** debt directions, even for the same person.
- Multiple debts per person; exact amounts stored as integer euro cents.
- Partial repayments with Sparkasse, Revolut, Cash and Other methods.
- An overview with distinct payable, receivable, repaid and collected totals.
- Native desktop navigation, person management, debt entry and installment forms.
- Search, sorting, archiving, and reversible payment records.
- Full transaction history, optional display of reversed entries, and search by person/method/date/notes.
- Audited payment corrections: originals remain visible as reversed records linked to their replacements.
- Inline edit panels for people and debt details, with explicit confirmation and error handling.
- German date entry (`DD.MM.YYYY`), ISO dates in SQLite.
- Versioned database schema and debt edit history.
- Reviewed one-time migration from the seven-sheet OnlyOffice/Excel workbook (.xlsx/.ods).
- Preserves older undated payments as opening balances, without inventing transaction dates or double-counting dated repayments.
- Exports debts and payments as German-locale UTF-8 CSV with spreadsheet-formula injection protection.
- Sparkasse CSV-CAMT import preview, matching suggestions, duplicate checks, and explicit two-step approval. No online banking connection.
- Consistent SQLite snapshots (daily automatic + manual), verified restore preview, staged restart restore and rollback safeguards.

## Local data and privacy

DebtChaser does not need an account or internet access. Database files are stored in the user's Windows application data directory:

`%LOCALAPPDATA%\\DebtChaser\\debtchaser.sqlite3`

**Never upload real debts, names, bank exports, or financial databases to this public repository.** The source code and tests use fictional examples only. See [Privacy](docs/PRIVACY.md), [bank import safety](docs/BANK_IMPORT.md) and [backup/recovery](docs/BACKUP_RECOVERY.md).

## Code structure

| Path | Purpose |
| --- | --- |
| `src/ui.rs` | Native Iced interface and desktop interactions |
| `src/locale.rs` | EUR / German date presentation and validation |
| `src/ledger.rs` | Person creation, debts, installments, reversals and atomic corrections |
| `src/history.rs` | Transaction history including reversed and replaced payments |
| `src/legacy.rs` | One-time historical workbook parser, reconciliation, preview and atomic import |
| `src/export.rs` | Explicit local semicolon-delimited CSV export |
| `src/bank.rs` | Local Sparkasse CSV parser, deduplication, suggested matches and atomic approval |
| `src/recovery.rs` | WAL-safe local snapshots, rotation, pre-restore safety and guarded recovery |
| `src/catalog.rs` | Editing, archiving, filtering and sorting |
| `src/dashboard.rs` | Separated totals by debt direction |
| `src/storage.rs` | SQLite initialization and migrations |
| `migrations/` | Versioned schema and audit history |

## Roadmap

1. **Foundation:** data model, validations, safety, migrations (source written, testing pending).
2. **Desktop UI:** dashboard, people, debts and installments (initial code written, testing pending).
3. **Financial operations:** payment history, corrections and improved editing (initial code written, testing pending).
4. **Migration:** OnlyOffice/Excel preview + one-time import + CSV export + Sparkasse CSV-CAMT preview/deduplication and approval (source written, testing pending).
5. **Recovery:** automatic/manual backups, guarded restoration and rollback (source written, testing pending).
6. **v1:** compile, test, fix, package and release a Windows executable.

Development happens on `feature/foundation`. Changes are not merged or released until tested. No GitHub Actions workflow is configured at this stage.
