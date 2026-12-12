//! JobSeeker — Tauri 2 desktop shell.
//!
//! Boot sequence per DESKTOP_PACKAGING_SPEC.md §3.1:
//!   1. splash window is visible immediately (tauri.conf.json),
//!   2. spawn the bundled sidecar (`autojob-core.exe`, stub fallback in D0),
//!   3. read the one-line `AUTOJOB_READY {json}` stdout handshake (20 s timeout),
//!   4. show the main window (loads the Next.js export), close the splash,
//!   5. the frontend fetches port+token via the `get_bootstrap` IPC command.
//!
//! Still tracked in docs/STATUS.md: async spawn with a retry screen,
//! supervision/restart, single-instance guard, locked CSP (D26).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;
use tauri::Manager;

/// How long the shell waits for the sidecar's `AUTOJOB_READY` line.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
struct Bootstrap {
    port: u16,
    token: String,
    pid: u32,
    version: String,
}

struct SidecarState {
    bootstrap: Mutex<Option<Bootstrap>>,
}

/// The spawned sidecar process, kept in a global so the RunEvent::Exit hook
/// can kill it (no orphaned backends — DESKTOP_PACKAGING_SPEC.md §3.3).
static SIDECAR_CHILD: Mutex<Option<Child>> = Mutex::new(None);

#[tauri::command]
fn get_bootstrap(state: tauri::State<SidecarState>) -> Result<Bootstrap, String> {
    state
        .bootstrap
        .lock()
        .expect("sidecar state poisoned")
        .clone()
        .ok_or_else(|| "sidecar not ready".to_string())
}

fn kill_sidecar() {
    if let Ok(mut guard) = SIDECAR_CHILD.lock() {
        if let Some(child) = guard.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        *guard = None;
    }
}

/// Writable per-user data directory. The installer lives under Program Files,
/// so the sidecar must never fall back to a `./data` directory next to the exe.
fn app_data_dir() -> std::path::PathBuf {
    if let Ok(base) = std::env::var("LOCALAPPDATA") {
        let dir = std::path::PathBuf::from(base).join("JobSeeker").join("data");
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    std::path::PathBuf::from("./data")
}

/// Resolve the sidecar binary: `JOBSEEKER_SIDECAR_PATH` env override first,
/// then the bundled sidecar (resource folder or next to the shell binary),
/// and finally the Week-0 stub built alongside this app.
fn sidecar_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("JOBSEEKER_SIDECAR_PATH") {
        let path = std::path::PathBuf::from(p);
        if path.exists() {
            return Some(path);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let (real, stub) = if cfg!(windows) {
        ("autojob-core.exe", "autojob-core-stub.exe")
    } else {
        ("autojob-core", "autojob-core-stub")
    };
    let candidates = [
        dir.join(real),
        dir.join("autojob-core").join(real),
        dir.join("resources").join("autojob-core").join(real),
        dir.join("resources").join("autojob-core").join("autojob-core").join(real),
        dir.join(stub),
    ];
    candidates.into_iter().find(|path| path.exists())
}

/// Spawn the sidecar and read the `AUTOJOB_READY {json}` handshake line.
fn spawn_sidecar() -> Result<Bootstrap, String> {
    let path = sidecar_path().ok_or("sidecar binary not found (build the workspace: cargo build)")?;
    let data_dir = app_data_dir();
    let mut child = Command::new(&path)
        .arg("--port")
        .arg("0")
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn {}: {e}", path.display()))?;

    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("sidecar stdout unavailable".to_string());
        }
    };

    // Read the handshake off the UI thread with a hard timeout so a wedged
    // sidecar can never leave the app stuck on the splash screen.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let read = reader.read_line(&mut line).map(|_| line);
        let _ = tx.send(read);
    });

    let line = match rx.recv_timeout(HANDSHAKE_TIMEOUT) {
        Ok(Ok(line)) => line,
        Ok(Err(e)) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("sidecar handshake read failed: {e}"));
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "sidecar handshake timed out after {}s",
                HANDSHAKE_TIMEOUT.as_secs()
            ));
        }
    };

    let payload = match line.trim().strip_prefix("AUTOJOB_READY ") {
        Some(payload) => payload,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("unexpected sidecar handshake: {line:.80}"));
        }
    };
    let bootstrap: Bootstrap = match serde_json::from_str(payload) {
        Ok(bootstrap) => bootstrap,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("handshake JSON invalid: {e}"));
        }
    };

    *SIDECAR_CHILD.lock().expect("sidecar child poisoned") = Some(child);
    Ok(bootstrap)
}

fn main() {
    let sidecar = spawn_sidecar();
    let boot_value = sidecar.clone().ok();

    let app = tauri::Builder::default()
        .manage(SidecarState {
            bootstrap: Mutex::new(boot_value),
        })
        .setup(move |app| {
            if sidecar.is_err() {
                eprintln!(
                    "[jobseeker] sidecar failed: {:?} — showing main window anyway (retry screen still pending)",
                    sidecar.as_ref().err()
                );
            }
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.show();
                let _ = main.set_focus();
            }
            if let Some(splash) = app.get_webview_window("splash") {
                let _ = splash.close();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_bootstrap])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|_app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            kill_sidecar();
        }
    });
}
