#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use jobseeker_core::{self as core, Form};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use tauri::{Emitter, Manager, State};

enum Task {
    Discover,
    Reconfigure,
}
struct Desktop {
    db: PathBuf,
    tx: mpsc::Sender<Task>,
    busy: Arc<AtomicBool>,
}

impl Desktop {
    fn start(app: tauri::AppHandle, db: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let busy = Arc::new(AtomicBool::new(false));
        let state = Self {
            db: db.clone(),
            tx,
            busy: busy.clone(),
        };
        let monitor_path = db.clone();
        let updates = app.clone();
        let scheduler = state.tx.clone();
        let mut paused = core::worker_crawls();
        std::thread::spawn(move || {
            let mut worker = String::new();
            if let Ok(mut changed) = core::activity_monitor(&monitor_path) {
                loop {
                    std::thread::sleep(Duration::from_secs(3));
                    if paused != core::worker_crawls() {
                        paused = core::worker_crawls();
                        let _ = scheduler.send(Task::Reconfigure);
                    }
                    let next = core::worker_status();
                    if next != worker {
                        worker = next;
                        let _ = updates.emit("worker-status", (&worker, core::worker_enabled()));
                    }
                    if changed().unwrap_or(false) {
                        let _ = updates.emit("activity-changed", ());
                    }
                }
            }
        });

        std::thread::spawn(move || {
            let mut initial = true;
            loop {
                let (automatic, mins) = core::schedule(&db).unwrap_or_else(|err| {
                    let _ = app.emit("discovery-finished", format!("Schedule unavailable: {err}"));
                    (false, 5)
                });
                let wait = if automatic && initial {
                    Duration::ZERO
                } else {
                    Duration::from_secs(mins * 60)
                };
                initial = false;
                match rx.recv_timeout(wait) {
                    Ok(Task::Reconfigure) => {
                        initial = true;
                        continue;
                    }
                    Ok(Task::Discover) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if !automatic || busy.swap(true, Ordering::AcqRel) {
                            continue;
                        }
                    }
                }
                let handle = &app;
                let _ = handle.emit("discovery-started", ());
                let result =
                    core::discover(&db).unwrap_or_else(|e| format!("Discovery failed: {e:#}"));
                busy.store(false, Ordering::Release);
                let _ = handle.emit("discovery-finished", result);
            }
        });
        state
    }
}

async fn blocking(
    f: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))
}
#[tauri::command]
async fn screen(state: State<'_, Desktop>, page: String, params: Form) -> Result<String, String> {
    let path = state.db.clone();
    blocking(move || core::render(&path, &page, &params)).await
}
#[tauri::command]
async fn change(state: State<'_, Desktop>, action: String, fields: Form) -> Result<String, String> {
    if action == "discover" {
        if state.busy.swap(true, Ordering::AcqRel) {
            return Err("Discovery already running".into());
        }
        state.tx.send(Task::Discover).map_err(|e| e.to_string())?;
        return Ok("Checking company boards…".into());
    }
    let path = state.db.clone();
    let reconfigure = action == "settings";
    let result = blocking(move || core::mutate(&path, &action, &fields)).await?;
    if reconfigure {
        let _ = state.tx.send(Task::Reconfigure);
    }
    Ok(result)
}
#[tauri::command]
async fn import_resume(encoded: String) -> Result<String, String> {
    blocking(move || core::import_draft(&encoded)).await
}
fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let db = core::database_path()?;
            let data_dir = db
                .parent()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let resource_dir = app.path().resource_dir().ok();
            core::start_worker(&data_dir, resource_dir.as_deref());
            app.manage(Desktop::start(app.handle().clone(), db));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![screen, change, import_resume])
        .build(tauri::generate_context!())
        .expect("Could not start JobSeeker");
    app.run(|_app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            core::stop_worker();
        }
    });
}
