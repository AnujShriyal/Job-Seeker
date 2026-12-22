//! Optional adapter for a separately managed worker sharing this database.
use crate::{val, Form};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use rusqlite::Connection;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    time::Duration,
};

static CONNECTION: OnceLock<Mutex<Option<(u16, String)>>> = OnceLock::new();
static CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();

fn connection_cell() -> &'static Mutex<Option<(u16, String)>> {
    CONNECTION.get_or_init(|| Mutex::new(None))
}

fn child_cell() -> &'static Mutex<Option<Child>> {
    CHILD.get_or_init(|| Mutex::new(None))
}

pub fn set_connection(port: u16, token: String) {
    if let Ok(mut guard) = connection_cell().lock() {
        *guard = Some((port, token));
    }
}

fn connection() -> Option<(u16, String)> {
    if let Ok(guard) = connection_cell().lock() {
        if let Some(value) = guard.as_ref() {
            return Some(value.clone());
        }
    }
    let port = std::env::var("AUTOJOB_PORT").ok()?.parse::<u16>().ok()?;
    let token = std::env::var("AUTOJOB_TOKEN").ok()?;
    (port > 0 && !token.trim().is_empty()).then_some((port, token))
}

fn worker_executable(resource_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AUTOJOB_WORKER_PATH").map(PathBuf::from) {
        if path.is_file() {
            return Some(path);
        }
    }
    let name = if cfg!(windows) {
        "autojob-core.exe"
    } else {
        "autojob-core"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(name));
        }
    }
    if let Some(dir) = resource_dir {
        candidates.push(dir.join(name));
        candidates.push(dir.join("bin").join(name));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Start an optional sidecar worker when `AUTOJOB_WORKER_PATH` or an adjacent
/// `autojob-core` executable is present. The handshake is read on a background
/// thread so startup stays non-blocking; standalone desktop mode is unaffected.
pub fn start_sidecar(data_dir: &Path, resource_dir: Option<&Path>) {
    if connection().is_some() {
        return;
    }
    if std::env::var("AUTOJOB_DISABLE_WORKER")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
    {
        return;
    }
    let Some(executable) = worker_executable(resource_dir) else {
        return;
    };
    let mut command = Command::new(&executable);
    command
        .arg("--data-dir")
        .arg(data_dir)
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg("0")
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .arg("--log-level")
        .arg("info")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = command.spawn() else {
        return;
    };
    let stdout = child.stdout.take();
    if let Ok(mut guard) = child_cell().lock() {
        *guard = Some(child);
    }
    if let Some(stdout) = stdout {
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Some(payload) = line.strip_prefix("AUTOJOB_READY ") else {
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(payload) else {
                    continue;
                };
                let Some(port) = value["port"].as_u64() else {
                    continue;
                };
                let Some(token) = value["token"].as_str() else {
                    continue;
                };
                if (1..=u16::MAX as u64).contains(&port) && !token.trim().is_empty() {
                    set_connection(port as u16, token.to_string());
                    break;
                }
            }
        });
    }
}

pub fn shutdown_sidecar() {
    if let Ok(mut guard) = child_cell().lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    if let Ok(mut guard) = connection_cell().lock() {
        *guard = None;
    }
}
pub fn enabled() -> bool {
    connection().is_some()
}
pub fn request(db: &Connection, f: &Form) -> Result<String> {
    let (port, token) = connection().context("Application worker is offline")?;
    let id = val(f, "id");
    let op = val(f, "op");
    let endpoint = match op {
        "launch" | "close" | "status" => format!("browser/{op}"),
        "tailor" | "start" | "abort" | "approve" => {
            uuid::Uuid::parse_str(id)?;
            match op {
                "start" => {
                    ensure!(db.prepare("SELECT 1 FROM jobs WHERE id=? AND status='ready_to_apply' AND NOT EXISTS (SELECT 1 FROM applications WHERE job_id=jobs.id AND status NOT IN ('FAILED','CANCELLED','ABORTED','DISCARDED'))")?.exists([id])?,"Job already active or unavailable");
                    format!("applications/start/{id}")
                }
                "tailor" => {
                    ensure!(db.prepare("SELECT 1 FROM jobs WHERE id=? AND status NOT IN ('applied','applying','tailoring')")?.exists([id])?,"Job unavailable");
                    format!("matcher/tailor/{id}")
                }
                _ => {
                    ensure!(
                        db.prepare(
                            "SELECT 1 FROM applications WHERE id=? AND status='PAUSED_FOR_REVIEW'"
                        )?
                        .exists([id])?,
                        "Review is no longer pending"
                    );
                    format!("applications/{op}/{id}")
                }
            }
        }
        _ => bail!("Unknown worker action"),
    };
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(90))
        .build()?;
    let url = format!("http://127.0.0.1:{port}/api/v1/{endpoint}");
    let response = if op == "status" {
        client.get(url)
    } else {
        client.post(url)
    }
    .bearer_auth(token)
    .send()?;
    ensure!(
        response.status().is_success(),
        "Worker returned HTTP {}",
        response.status()
    );
    let data: serde_json::Value = serde_json::from_reader(response.take(512 * 1024))?;
    Ok(if let Some(running) = data["running"].as_bool() {
        if running {
            "Browser running"
        } else {
            "Browser stopped"
        }
    } else {
        data["status"]
            .as_str()
            .unwrap_or("Worker request completed")
    }
    .into())
}

pub fn artifact(db: &Connection, path: &Path, f: &Form) -> Result<String> {
    let kind = val(f, "kind");
    let sql=match kind{
 "screenshot"=>"SELECT screenshot_path FROM applications WHERE id=?",
 "resume"=>"SELECT resume_pdf_path FROM tailored_resumes WHERE job_id=? ORDER BY created_at DESC LIMIT 1",
 "letter"=>"SELECT cover_letter_pdf_path FROM tailored_resumes WHERE job_id=? ORDER BY created_at DESC LIMIT 1",
 _=>bail!("Unknown attachment")
 };
    let file: String = db.query_row(sql, [val(f, "id")], |r| r.get(0))?;
    let root = path
        .parent()
        .context("Missing data directory")?
        .canonicalize()?;
    let file = root.join(file).canonicalize()?;
    ensure!(
        file.starts_with(&root) && file.is_file() && file.metadata()?.len() <= 16 * 1024 * 1024,
        "Attachment unavailable or outside the data directory"
    );
    let bytes = std::fs::read(file)?;
    if kind == "screenshot" {
        ensure!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "Expected PNG screenshot"
        );
        return Ok(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
    }
    ensure!(bytes.starts_with(b"%PDF-"), "Expected PDF document");
    Ok(pdf_extract::extract_text_from_mem(&bytes)?)
}
