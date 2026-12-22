# Architecture

JobSeeker is a local desktop app with three parts on one machine:

1. **Rust core (`src/`, crate `jobseeker-core`)** — all primary desktop logic:
   - SQLite schema, migrations marker, settings, profile, records, jobs, applications, export, backups
   - Greenhouse, Lever, and Ashby discovery clients with daily caps, deduplication, local keyword scoring, and triage
   - Native enforcement of persisted daily application caps, working hours, cooldowns, and opt-in settings
   - Server-rendered Maud views for all screens
   - Optional authenticated adapter for the Python worker (`partner.rs`), including opt-in sidecar spawn when a worker executable is available

2. **Tauri 2 desktop shell (`desktop/`)** — native window, embedded UI, IPC commands (`screen`, `change`, `import_resume`), background scheduler, activity polling, and CSP-hardened WebView. The full application shell (sidebar, pages, dialogs) is rendered by Rust Maud templates; `desktop/ui` supplies the Graphite & Amber stylesheet, self-hosted fonts, and the interaction bridge.

3. **Optional Python worker (`backend/`)** — kept only where Python is essential:
   - Matching and deterministic tailoring (fact-diff guardrail, Typst résumé PDFs, cover letters)
   - LLM routing/key handling
   - Playwright visible browser automation (form filling, Q&A resolution, CAPTCHA human handoff)
   - JobSpy aggregator lane

The desktop and worker share the same SQLite database (WAL). Data locations:
- Native database: `%LOCALAPPDATA%\JobSeekerNative\data\autojob.db` if present
- Otherwise: `%LOCALAPPDATA%\JobSeeker\data\autojob.db`
- Override with `AUTOJOB_DATA_DIR` and `AUTOJOB_DB_PATH`

## Data flow

- Desktop discovery writes jobs directly to SQLite and computes a local discovery-stage score and match reasons from profile keywords and skills.
- The worker polls/updates the same database; the desktop watches `data_version` every 3 seconds and refreshes views.
- Worker actions are proxied from the desktop over `127.0.0.1` with `AUTOJOB_PORT` + `AUTOJOB_TOKEN` (bearer auth, no redirects, localhost only). If no connection is configured, the desktop can spawn an adjacent `autojob-core` executable (or `AUTOJOB_WORKER_PATH`), read the `AUTOJOB_READY` handshake (`port`, `token`, `version`), and stop it on exit. Shared settings (mode, opt-ins, caps, working hours, cooldown, LLM models/budget) are read from the `system_settings` row by both sides; API keys stay in the worker's keyring/env.
- Attachments (résumé PDFs, screenshots) are read from inside the database directory tree only.

## Repository layout

```text
src/
  lib.rs         public API, path resolution, mutate dispatch
  settings.rs    settings defaults + validation
  store.rs       SQLite open/schema, profile, jobs, actions, export
  records.rs     profile sub-record CRUD (skills, experience, education, ...)
  discovery.rs   ATS board clients, registry, sweep, dedupe/filters
  partner.rs     optional worker adapter and artifact previews
  ui.rs          shared Maud presentation primitives (logo, icons, chips, headers)
  views.rs       Maud HTML shell and screens
  schema.sql     base SQLite schema
  assets/        embedded company registry and offline test fixture
desktop/
  src-tauri/     Tauri 2 shell
  ui/            embedded HTML scaffold, Graphite & Amber CSS, self-hosted fonts, JS bridge
backend/         optional Python worker (+ tests, fixtures, packaging)
scripts/         dev.ps1, package.ps1
```
