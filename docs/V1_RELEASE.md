# DebtChaser v1.0.0 — release checklist (Windows only)

**Status:** PREPARATION ONLY. No compilation or tests have run. The public development branch is feature/foundation; the main branch is not yet a tested release.

## Build policy

- All source-writing milestones before v1 are deliberately **uncompiled**.
- There is **no workflow on push or pull request**. The Windows workflow listens only for the manual workflow_dispatch event.
- GitHub displays the manual Run workflow button only once the workflow file is present on the **default branch** (main).
- GitHub Actions consumes runner minutes when manually started; use the local script first if you prefer no Actions minutes.
- The v1 workflow refuses to build unless Cargo.toml declares package version 1.0.0 **and** Cargo.lock is committed.
- No automatic release is published. A draft can be created only by explicitly opting in to create_draft_release.
- The first distribution is a **portable Windows x64 EXE inside a ZIP**, not an installer or self-updater. No code-signing certificate has been configured.

## Local first compile (Windows PC, when ready for v1)

1. Keep a **private copy** of your financial database and imported statements on a separate trusted drive. None of these files should be in the public GitHub checkout.
2. In your local checkout of the intended release branch, explicitly set the package version in Cargo.toml to 1.0.0.
3. Double-click scripts\build-v1.cmd. The BAT requires Rust/Cargo on PATH but **does not require Git**, and stops when the version is not 1.0.0.
4. It runs release-mode fictional tests, builds the EXE, and creates:
   - dist\DebtChaser.exe
   - dist\DebtChaser-v1.0.0-windows-x64.zip
   - dist\SHA256SUMS.txt
5. The first Cargo run generates Cargo.lock. **Review and commit Cargo.lock** to the public source checkout (it contains dependency versions, not financial records). If Git is unavailable, you may upload the file through GitHub's web interface.
6. Install nothing yet: first run the EXE on a copy or clean Windows profile using only fictional test records. Inspect crashes, database creation, import validation and window behavior.
7. Test a fully populated **private copy** of the legacy workbook *locally only*. Confirm amounts and payment history, including undated opening balances. Use fictional CSV-CAMT specimens for public regression tests; never commit a real statement.
8. Test the backup and restore workflow under Windows, including an interrupted restore, corrupt backup, read-only media, WAL sidecars and a second app instance.
9. Verify desktop scaling, keyboard use, small windows, dark mode and accessibility. Confirm no secrets/real data in Git, release ZIP or Action logs.
10. Fix any issues, rerun the local script, then merge the proven release code into main.

## Optional manual GitHub Actions build

After the workflow is on main and the manifest version **and** lockfile are committed:

1. Go to GitHub Actions → **DebtChaser Windows v1 (manual)**.
2. Select **Run workflow**, branch **main**.
3. Keep **create_draft_release = false** for the first check. The workflow tests, builds and stores a ZIP artifact for 14 days.
4. Review the result and test the downloaded EXE locally.
5. Only after validation, run again with **create_draft_release = true** to create a **draft** GitHub Release v1.0.0. Manually review the draft, its download contents and release notes before making it public.

The workflow does not use any third-party secrets or a bank connection. The standard GitHub token is scoped to the repository; release upload occurs only in the explicit draft-release step.

## Stop conditions / known open work

- **Compilation is unverified.** API mismatches, borrow-checker errors, dependency/toolchain issues, formatting and startup failures remain possible.
- Import support is based on the historical workbook structure, not a fully executed integration test.
- Sparkasse CSV-CAMT formats vary; representative local fixture verification is required.
- The new recovery mechanism is safety-critical and needs Windows integration and fault-injection tests before handling real financial records.
- There is no digital signature, MSIX, auto-update process or installer in v1.
- The single large Iced UI module should be modularized after the first functional verification, prioritizing correctness over speculative pre-v1 refactoring.
- No performance claim is made for large datasets until actual measurements exist.

## References

- GitHub manual workflow docs: https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow
- SQLite VACUUM INTO: https://www.sqlite.org/lang_vacuum.html
- Iced 0.14 API: https://docs.rs/iced/0.14.0/iced/
