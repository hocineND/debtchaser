# DebtChaser Windows interface — implementation notes

Target: **Iced 0.14**, Rust and SQLite, offline-only.

## Screens

- **Overview:** totals for the two debt directions, cumulative repayments and collections.
- **People:** add/search people, edit their names/notes, archive settled accounts.
- **Debts:** add/search/sort debts, edit principal/date/description, record installments and notes, archive paid-up debts.
- **Transactions:** chronological payment history with search, an option to include reversed entries, and two-step correction/reversal controls.

## Safety and interaction principles

- Changing an existing payment **never overwrites the original**. The old payment is marked reversed, the new one points to its predecessor and both remain in local history.
- Corrections are atomic. Errors (e.g. attempted overpayment) roll back the reversal and replacement together.
- Every correction and reversal requires a reason. The reason is persisted alongside the reversed payment.
- An archived person/debt is automatically restored if a reversal or principal correction creates an outstanding balance again.
- Editing debt principal cannot lower it below already recorded installments.
- Financial amounts are stored as integer cents, rendered in EUR; dates are stored as ISO and entered as DD.MM.YYYY.
- Saved local records are never sent to GitHub. Public tests use only fictional data.

## Validation deferred to v1

The UI has not been compiled or run. Before releasing the first executable:

1. Compile on Windows and address Iced/API errors.
2. Run Rust unit tests, including correction rollback and archive restoration.
3. Exercise keyboard and pointer navigation, dark/light themes, window resizing and scrolling.
4. Verify that changing a payment does not lose its original record, reason or replacement link.
5. Verify the app works offline and stores databases outside the public repo.
6. Only then produce and publish the Windows executable.
