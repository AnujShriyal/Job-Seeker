# JobSeeker

JobSeeker is a local desktop application built with Rust and Tauri 2. Discover jobs, maintain your résumé, shortlist roles, review activity, and record submissions in SQLite. The desktop works independently of the optional matching and application worker.

## Run the desktop

Install stable Rust and the native Tauri build prerequisites. On Windows use the MSVC toolchain, Visual Studio C++ build tools, the Windows SDK and WebView2. Linux builds need WebKitGTK 4.1 and GTK development libraries.

From the repository root run

```sh
cargo run --locked -p jobseeker
```

The application embeds its UI. No development server, Node packages or Python interpreter are required for this command. On Windows you can also run `scripts/dev.ps1`.

## Verify and package

```sh
cargo test --locked -p jobseeker-core
cargo test --locked --workspace
cargo build --locked --release -p jobseeker
```

For a Windows NSIS installer, install the Tauri 2 CLI with `cargo install tauri-cli --version "^2" --locked` and run `scripts/package.ps1`. See [Desktop setup and migration](docs/NATIVE.md) before switching databases or connecting a worker.

## Repository map

| Path | Purpose |
| --- | --- |
| `src/` | Rust business logic, views, discovery, storage and optional worker adapter |
| `desktop/src-tauri/` | Tauri 2 application, commands, event delivery and packaging |
| `desktop/ui/` | Embedded HTML, CSS and WebView event bridge |
| `backend/fixtures/` | Existing company registry and test fixtures embedded at build time |
| `backend/` | Partner-owned Python services and legacy API |
| `frontend/` | Earlier Next.js client, kept for compatibility and reference |
| `core/` | Frozen reference models |

The root Cargo workspace and lockfile cover both Rust crates. The old eframe executable and stub sidecar have been retired. Earlier design and release documents describe the v0.1 architecture unless marked otherwise.
