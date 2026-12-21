# JobSeeker native desktop

The root Cargo package builds a local eframe application with bundled SQLite. Its UI, board clients, scheduling and storage are Rust. It runs without a local HTTP server. The original desktop, frontend, backend, fixtures and packaging scripts remain available.

## Build and run

Use stable Rust with the native compiler tools for your OS. On Windows, the MSVC toolchain needs Visual Studio C++ build tools and the Windows SDK. On Linux, use a graphical session with OpenGL and X11 or Wayland.

```powershell
cargo test --locked
cargo run --locked
cargo build --release --locked
```

A native Windows release build produces `target\release\jobseeker-native.exe`. The separately cross-compiled `target\jobseeker-native.exe` in this working directory is an unsigned x64 development build. Windows Application Control blocked its launch on the development machine. Use a build approved for your environment. The legacy installer still packages the original app.

## First run

1. Save your contact and work authorization details on Profile. Expand the sections to add résumé records. List fields take JSON arrays of strings. Verify bullets individually.
2. In Settings, enable the companies you want or add a provider's board token. The bundled registry contains 115 companies. Discovery sends public board requests only when you run it or enable the schedule. It does not send profile data to the boards.
3. Choose Discover jobs. Each company uses one daily slot even if its board is empty or fails. The default limit is 50 per local calendar day. Previously unvisited companies go first. Each scheduled pass can consume the entire remaining allowance. The interval controls checks while the app is open.
4. Search Jobs and shortlist a role to see it in Review. Open the HTTPS posting to apply yourself. After submitting independently, expand Record a manual application to log it locally. No Rust action submits forms.
5. Use Applications to inspect history and export CSV. Runs shows audit events. Backups and exports appear beside the database. Treat them as private.

## Data and integration

Windows defaults to `%LOCALAPPDATA%\JobSeekerNative\data\autojob.db`. Linux defaults to `$HOME/JobSeekerNative/data/autojob.db`. Set `AUTOJOB_DATA_DIR` to choose another directory or `AUTOJOB_DB_PATH` to choose the database file. Relative database paths resolve inside the data directory.

The schema follows Alembic revision `3a832ea95481` with an additional `native_visits` table. The native app writes to any database you select. To try existing data, first close the old app and point the native app at a separate SQLite backup. Avoid running both schedulers against the same data. Keep the original until you have checked the copy. The native reader accepts both JSON objects and the original encoded settings strings. The first candidate profile is used.

The integration boundary is SQLite. The app reads existing match scores, application history, answers and audit logs. Jobs enter as `discovered` or `filtered_out`. Shortlisting sets `ready_to_apply`. This build does not launch the partner's matcher, LLM, browser automation or application workers. There is no HTTP or WebSocket compatibility layer.

## Migration coverage

- Rust replaces dashboard navigation, manual onboarding and résumé editing, job discovery and filtering, review, history, basic statistics, audit browsing, backups and CSV export.
- The source list and crawler share one registry. Custom board tokens survive edits. The daily cap uses atomic reservations. Job decisions check for stale data and active applications before writing. CSV output escapes common spreadsheet formula prefixes.
- Remaining gaps include résumé file import, full legacy search and crawler parity (including semantic duplicate detection and salary filtering), live telemetry, artifact and screenshot previews, some settings, installer signing and update delivery. Existing ML and automation code is unchanged.
- The tests exercise the SQLite schema, re-opening backups, profile and résumé records, all seven screens in a headless egui context, board parsing, caps, duplicate URLs, job decisions and CSV export. They do not exercise live employers, production user data or application submission.
