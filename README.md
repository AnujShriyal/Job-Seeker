# JobSeeker

JobSeeker is a local desktop application built with **Rust + Tauri 2**. Discover jobs, maintain your résumé, shortlist roles, review activity, and record applications in SQLite. The Rust desktop is self-contained; an optional Python worker adds matching, résumé tailoring, and visible browser automation when you need it.

## Requirements

- Stable Rust (MSVC toolchain on Windows, plus Visual Studio C++ build tools, Windows SDK, and WebView2)
- Linux builds need WebKitGTK 4.1 and GTK development libraries
- Optional worker: Python 3.12+ and `uv`

## Run the desktop

```sh
cargo run --locked -p jobseeker
```

The application embeds its Graphite & Amber UI (`desktop/ui`, with screens rendered from Rust Maud templates). No development server, Node packages, or Python interpreter are required for the desktop alone. On Windows you can also run `scripts/dev.ps1`.

## Verify and package

```sh
cargo test --locked --workspace
cargo build --locked --release -p jobseeker
```

For a Windows NSIS installer, install the Tauri 2 CLI (`cargo install tauri-cli --version "^2" --locked`) and run `scripts/package.ps1`. See [desktop guide](docs/NATIVE.md) for data locations, database migration, and worker setup.

## Repository map

| Path | Purpose |
| --- | --- |
| `src/` | Rust core library `jobseeker-core`: SQLite storage, profile/records, discovery, views, worker adapter |
| `desktop/src-tauri/` | Tauri 2 shell: commands, scheduler, events, packaging |
| `desktop/ui/` | Embedded HTML, CSS, and WebView bridge |
| `backend/` | Optional Python worker for essential services: matching, tailoring, LLM calls, and Playwright browser automation |
| `docs/` | Desktop architecture and native setup notes |
| `scripts/` | `dev.ps1` and `package.ps1` |

## Optional Python worker

The desktop works standalone for discovery, profile management, shortlisting, manual application tracking, CSV export, and backups. To enable matching/tailoring and assisted form filling, run the worker against the same SQLite database and set `AUTOJOB_PORT` and `AUTOJOB_TOKEN` in the desktop environment. See [backend/README.md](backend/README.md) and [docs/NATIVE.md](docs/NATIVE.md).

## Architecture

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the system overview.
