# DebtChaser Windows interface — implementation notes

Target: **Iced 0.14**, Rust and SQLite, offline-only.

## Screens

- **Overview:** totals for the two debt directions, cumulative repayments and collections.
- **People:** add/search people, edit their names/notes, archive settled accounts.
- **Debts:** add/search/sort debts, edit principal/date/description, record installments and notes, archive paid-up debts.
- **Transactions:** chronological payment history with search, an option to include reversed entries, and two-step correction/reversal controls.
- **Import / Export:** local .xlsx/.ods preview of historical debt/payment sheets; review, cancel or atomic one-time confirmation; CSV export of debts and transactions.
- **Sparkasse CSV-CAMT:** local bank statement preview, suggestions without auto-selection, repeated/imported fingerprint checks, suspected manual-payment and legacy-opening-balance warnings, per-row debt assignment, and separate review/commit actions.
- **Backups & recovery:** verified auto/manual SQLite snapshots, private backup history, preview-before-restore, edit lock while queued and restart-time recovery with rollback. See [backup recovery](BACKUP_RECOVERY.md).

## Safety and interaction principles

- Changing an existing payment **never overwrites the original**. The old payment is marked reversed, the new one points to its predecessor and both remain in local history.
- Corrections are atomic. Errors (e.g. attempted overpayment) roll back the reversal and replacement together.
- Every correction and reversal requires a reason. The reason is persisted alongside the reversed payment.
- An archived person/debt is automatically restored if a reversal or principal correction creates an outstanding balance again.
- Editing debt principal cannot lower it below already recorded installments.
- Financial amounts are stored as integer cents, rendered in EUR; dates are stored as ISO and entered as DD.MM.YYYY.
- Saved local records are never sent to GitHub. Public tests use only fictional data.
- Only the four ledger sheets (Debts, Payments, Owed to Me, Money Returned) are migrated. Summary/dashboard and Repayment Planner sheets are not migrated as settings.
- Previous paid amounts without individual dates become opening balances; dated sheet payments are preserved separately.
- Legacy due dates / next-payment reminders are preserved in the debt description until a dedicated scheduling model is implemented.
- Imports with missing headers, ambiguous person-to-debt assignments or inconsistent totals are refused rather than silently dropping data.
- One historical workbook migration per local database; a second import is blocked to prevent accidental duplication.
- CSV exports can contain private financial records. Save them outside any public repository.
- Sparkasse CSV preview is read-only. User approvals are validated atomically and only minimal transaction fingerprints are stored with committed repayments. See [bank import safety](BANK_IMPORT.md).

## Validation deferred to v1

The UI has not been compiled or run. Before releasing the first executable:

1. Compile on Windows and address Iced/API errors.
2. Run Rust unit tests, including correction rollback and archive restoration.
3. Exercise keyboard and pointer navigation, dark/light themes, window resizing and scrolling.
4. Verify that changing a payment does not lose its original record, reason or replacement link.
5. Validate workbook import against an offline **copy** of the legacy workbook, including cached formulas, date cell types, opening paid amounts, receivables and duplicate rejection.
6. Confirm CSV opens correctly in OnlyOffice, with correct locale and no executable-formula injection.
7. Test Sparkasse CSV V8/V2 header variants, encodings, duplicate detection, manual assignments, and two-stage confirmation with fictional statements.
8. Verify the app works offline and stores databases outside the public repo.
9. Test automatic backup rotation, consistent WAL snapshots, restored balances, rollback after interrupted restore and safe cancellation.
10. Only then produce and publish the Windows executable.
