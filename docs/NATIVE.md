# Tauri 2 desktop guide

## Architecture

The `jobseeker` binary hosts one local WebView. Its Rust commands render escaped Maud HTML for the entire application shell, sidebar, screens, and dialogs; mutate SQLite state; and extract text from user-selected files. A small JavaScript bridge handles forms, keyboard shortcuts, dialogs, navigation, theme and sidebar state, command palette filtering, job detail tabs, onboarding steps, and Tauri events. The WebView has no generic filesystem or shell commands. Rust owns the board clients and optional worker connection. See [ARCHITECTURE.md](ARCHITECTURE.md).

The default Cargo feature embeds `desktop/ui`. Rebuild after changing those files. `desktop/ui/index.html` and `boot.js` provide the minimal scaffold and pre-paint theme/sidebar bootstrap; `app.css` holds the shared screen styles with self-hosted `fonts/` (Instrument Serif, Manrope, JetBrains Mono), and `bridge.js` wires interactions to the Rust IPC commands. There is no inline script or style, so the CSP stays strict. Run `cargo run --locked -p jobseeker` from the repository root. Use `cargo fmt --all -- --check` and `cargo test --workspace --locked` to check the workspace.

## Upgrading and choosing data

Close the old app and back up your data before migration. Windows uses `%LOCALAPPDATA%` as the base directory. Other systems use `$HOME` if `LOCALAPPDATA` is unset.

- The desktop selects `JobSeekerNative/data/autojob.db` if the previous Rust app created it. Otherwise it uses `JobSeeker/data/autojob.db`, the original Windows desktop location.
- If both exist, the native database takes precedence. The application leaves the other database alone. It never merges records between databases.
- `AUTOJOB_DATA_DIR` selects a directory, and `AUTOJOB_DB_PATH` selects a filename within it or an absolute database path. Settings shows the active path.
- A fresh database uses the schema in `src/schema.sql`. Existing databases must contain the schema revision marker (`alembic_version` row `3a832ea95481`). Opening the database enables foreign keys and WAL and adds the native discovery ledger if missing.
- Settings creates SQLite backups beside the database. These contain personal information. Back up external résumé PDFs and screenshots separately. To restore, close the application and point `AUTOJOB_DB_PATH` at a working copy of the backup.

To test without your existing data, open a new PowerShell session at the root and run:

```powershell
$env:AUTOJOB_DATA_DIR = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
$env:AUTOJOB_DB_PATH = "autojob.db"
cargo run --locked -p jobseeker
```

## Everyday use

1. Complete the first seven Profile fields. Choose a text-based PDF or UTF-8 TXT file up to 5 MB. Review suggested contact details, links, summary and skill keywords. Existing values are unchecked by default. When there is no summary heading, you can opt to copy the full text. Only saving the profile changes SQLite. Scanned images require OCR elsewhere. Skill keywords affect local matching and do not create proficiency records. Add education, skills, projects, jobs, bullets, certifications, and answers in their own sections. List fields take JSON string arrays.
2. Review the bundled companies in Settings. Enter a company and its provider-specific token to add or update a board. The registry combines overrides with the bundled companies.
3. Select **Discover jobs** to check Greenhouse, Lever, and Ashby. Scheduling is off initially. Sweep interval and daily company limit are editable in Settings (default 5 minutes, 50 companies, including failed or empty requests). A sweep may use the full allowance. Each company gets one slot per local calendar day and previously unchecked boards go first. Discovered jobs are filtered against your exclude titles and scored locally in Rust from profile summary, skills, target roles, and remote preference, with match reasons stored on each job. Saving your profile or changing a skill refreshes local scores and filters while preserving manual decisions and worker results.
4. Filter Jobs by title, company, location, stage, board, score, or remote status. Shortlisting moves a role to Review. After applying yourself, use **Record manual application**. That action writes a history entry and enforces the same overall, ATS, and LinkedIn daily caps as the worker.
5. Applications shows history, answers, audit timelines, and available PNG screenshots. Review shows pending approvals. Runs shows audit events with pagination, and its detail view shows the full timeline. Settings edits submission mode, autonomous opt-in, the LinkedIn lane opt-in (with the typed acknowledgment), daily caps, working hours, company cooldown, LLM provider/model/monthly budget, and company boards. The app checks SQLite for committed changes every three seconds. Discovery also emits native start and finish events. CSV export writes beside the database. Timestamps use UTC in storage. Displayed times, CSV timestamps, daily limits and discovery days use the computer’s local time.
6. Use Ctrl+K or Cmd+K for quick actions. The app starts in light mode. Switch themes in the sidebar or Settings. Click the wordmark to collapse the sidebar. Use the dashboard calendar to set the end of the discovery chart and click the month to return to today. Theme and sidebar choices are stored locally. Onboarding is available from the empty dashboard and guides you through résumé import, contact details, links and preferences.

## Optional Python worker

The desktop can connect to the optional Python worker (`backend/`) for weighted matching, tailoring, browser automation, and assisted submission, and use it automatically when an executable is available:

- Place `autojob-core.exe` (or `autojob-core` on Unix) beside the desktop executable or in the app resource directory, or set `AUTOJOB_WORKER_PATH` to its path. At startup the desktop spawns it with `--data-dir`, `--host 127.0.0.1`, `--port 0`, and `--parent-pid`, then reads the `AUTOJOB_READY` handshake line in the background. The child is stopped when the desktop exits. Set `AUTOJOB_DISABLE_WORKER=1` to disable auto-spawn.
- Alternatively, run the worker yourself against the same SQLite file and set `AUTOJOB_PORT` and `AUTOJOB_TOKEN` in the desktop process environment. Keep the secret out of source control. The desktop owns discovery by default. To schedule discovery in a standalone worker, set `AUTOJOB_WORKER_DISCOVERY=1` in that worker’s environment. The desktop pauses discovery while checking an external worker at startup and whenever it reports an active crawler. Desktop-launched workers always start with their crawler disabled.

Rust sends authenticated requests to fixed endpoints on `127.0.0.1`. It does not send the token to the WebView. The Runs screen exposes browser status, launch, and close controls. Settings reports connection failures and retries. Use a worker from this revision that advertises explicit submission modes. **Fill and pause for review** requests assisted mode even when autonomous mode is enabled. **Allow autonomous submission** can send an application without further review. It requires explicit opt-in, autonomous settings, a score of at least 95 and a non-LinkedIn job. Worker checks can still require review. Approval and abort are available for paused runs. Approval can submit a real application. Both sides read the persisted settings row: submission mode, autonomous/LinkedIn opt-ins, daily caps, working hours, company cooldown, and LLM provider, fast/strong models, and monthly budget. The worker enforces these gates before submission and records estimated spend against the budget. Enter provider API keys through the worker's OS keyring endpoint; keys are never stored in SQLite or rendered into the WebView.

The desktop displays persisted activity and reads attachments within the database directory tree. PDF previews show extracted text. Transient worker WebSocket frames and external attachment paths are not displayed.

## Windows distribution

Use `scripts/package.ps1 -NoBundle` for a release executable or `scripts/package.ps1` for an NSIS installer with the Cargo Tauri 2 CLI installed. The workspace output is under `target/release`. The installer configuration uses WebView2 and has no bundled Python service or frontend build step; to enable the optional worker you can still place a packaged `autojob-core` next to the installed executable or package it as an extra resource. Signing and updates require separate release configuration.

An x64 GNU cross-build needs the matching `WebView2Loader.dll` next to `jobseeker.exe`. Keep the two files together and use an approved Windows environment.
