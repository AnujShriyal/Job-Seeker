# Tauri 2 desktop guide

## Architecture

The `jobseeker` binary hosts one local WebView. Its Rust commands render escaped Maud HTML for the entire application shell, sidebar, screens, and dialogs; mutate SQLite state; and extract text from user-selected files. A small JavaScript bridge handles forms, keyboard shortcuts, dialogs, navigation, theme and sidebar state, command palette filtering, job detail tabs, onboarding steps, and Tauri events. The WebView has no generic filesystem or shell commands. Rust owns the board clients and optional worker connection. See [ARCHITECTURE.md](ARCHITECTURE.md).

The default Cargo feature embeds `desktop/ui`. Rebuild after changing those files. `desktop/ui/index.html` and `boot.js` provide the minimal scaffold and pre-paint theme/sidebar bootstrap; `app.css` holds the Graphite & Amber design system with self-hosted `fonts/` (Instrument Serif, Manrope, JetBrains Mono), and `bridge.js` wires interactions to the Rust IPC commands. There is no inline script or style, so the CSP stays strict. Run `cargo run --locked -p jobseeker` from the repository root. Use `cargo fmt --all -- --check` and `cargo test --workspace --locked` to check the workspace.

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

1. Complete the first seven Profile fields. You can extract text from a text-based PDF or UTF-8 file up to 5 MB into the editable summary. Review it before saving. There is no OCR or automatic verification. Add education, skills, projects, jobs, bullets, certifications, and answers in their own sections. List fields take JSON string arrays.
2. Review the bundled companies in Settings. Enter a company and its provider-specific token to add or update a board. The registry combines overrides with the bundled companies.
3. Select **Discover jobs** to check Greenhouse, Lever, and Ashby. Scheduling is off initially. The default daily limit is 50 companies, including failed or empty requests. A sweep may use the full allowance. Each company gets one slot per local calendar day and previously unchecked boards go first.
4. Filter Jobs by title, company, location, stage, board, score, or remote status. Shortlisting moves a role to Review. After applying yourself, use **Record manual application**. That action only writes a history entry.
5. Applications shows history, answers, audit timelines, and available PNG screenshots. Review shows pending approvals. Runs shows audit events. The app checks SQLite for committed changes every three seconds. Discovery also emits native start and finish events. CSV export writes beside the database.
6. Use Ctrl+K or Cmd+K for quick actions. The Graphite & Amber theme offers dark and warm light palettes, and you can collapse the sidebar to icons only. Theme and sidebar choices are stored locally. Onboarding is available from the empty dashboard and guides you through the profile, boards, discovery, and first review steps.

## Optional Python worker

The desktop does not spawn a worker by default. Matching, tailoring, browser automation, and assisted submission live in the optional Python worker (`backend/`). To enable it, run the worker against the same SQLite file and set `AUTOJOB_PORT` and `AUTOJOB_TOKEN` in the desktop process environment. Keep the secret out of source control. Configure only one discovery scheduler.

Rust sends authenticated requests to fixed endpoints on `127.0.0.1`. It does not send the token to the WebView. The Runs screen exposes browser status, launch, and close controls. Jobs can request tailoring and assisted form filling. Approval and abort are available for paused runs. Approval can submit a real application. The worker controls the actual result, application limits, and automation behavior. Existing model and opt-in settings are preserved. Manage provider keys and model configuration through the worker.

The desktop displays persisted activity and reads attachments within the database directory tree. PDF previews show extracted text. Transient worker WebSocket frames and external attachment paths are not displayed.

## Windows distribution

Use `scripts/package.ps1 -NoBundle` for a release executable or `scripts/package.ps1` for an NSIS installer with the Cargo Tauri 2 CLI installed. The workspace output is under `target/release`. The installer configuration uses WebView2 and has no bundled Python service or frontend build step. Signing and updates require separate release configuration.

An x64 GNU cross-build needs the matching `WebView2Loader.dll` next to `jobseeker.exe`. Keep the two files together and use an approved Windows environment.
