# Privacy policy for development

DebtChaser is an offline Windows application. Real financial records must never be committed to this public repository, including database files, spreadsheets, bank exports, logs or backups. Test fixtures must be fictional. The local database is stored under the Windows user profile, outside the source checkout. There is no telemetry, cloud account, or live banking connection. The optional Sparkasse CSV-CAMT import reads a user-selected file locally, and keeps only accepted payment fingerprints and optional payment-purpose notes in the user's SQLite database. Snapshots and staged restorations remain in private Windows AppData. Backups are not encrypted; use protected local or offline storage.

Note: .gitignore does not protect files already committed. Review staged files before every push.
