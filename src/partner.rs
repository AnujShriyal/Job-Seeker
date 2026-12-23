//! A worker is online only after its authenticated health check succeeds.
use crate::{val, Form};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use rusqlite::Connection;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Mutex},
    time::Duration,
};
type Credentials = (u16, String);
static WORKER_CRAWLS: AtomicBool = AtomicBool::new(false);
pub fn worker_crawls() -> bool {
    WORKER_CRAWLS.load(Ordering::Acquire)
}
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static STATE: Mutex<(Option<Credentials>, String)> = Mutex::new((None, String::new()));

fn report(credentials: Option<Credentials>, message: impl Into<String>) {
    *STATE.lock().unwrap() = (credentials, message.into());
}
pub fn status() -> String {
    STATE.lock().unwrap().1.clone()
}
fn connection() -> Option<Credentials> {
    STATE.lock().unwrap().0.clone()
}
pub fn enabled() -> bool {
    STATE.lock().unwrap().0.is_some()
}

fn client(seconds: u64) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(seconds))
        .build()?)
}
fn health(credentials: &Credentials) -> Result<()> {
    let response = client(4)?
        .get(format!("http://127.0.0.1:{}/api/v1/health", credentials.0))
        .bearer_auth(&credentials.1)
        .send()
        .context("Worker unavailable. Check that the service is running")?;
    ensure!(
        response.status().is_success(),
        "Worker health check returned HTTP {}. Check the port and token",
        response.status()
    );
    let body: Value =
        serde_json::from_reader(response.take(65536)).context("Invalid worker health response")?;
    ensure!(
        body["db"] == true && body["status"] == "ok",
        "Worker database unavailable"
    );
    WORKER_CRAWLS.store(body["scheduler"]["crawl"] == "running", Ordering::Release);
    ensure!(
        body["explicit_submission_mode"] == true,
        "Worker is outdated. Upgrade it to support explicit review modes"
    );

    Ok(())
}
fn handshake(line: &str) -> Result<Credentials> {
    let body: Value = serde_json::from_str(line).context("Malformed worker handshake")?;
    let port = body["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n != 0)
        .context("Invalid worker port")?;
    let token = body["token"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("Missing worker token")?;
    Ok((port, token.to_string()))
}
fn monitor(credentials: Credentials, managed: bool) {
    loop {
        let ready = health(&credentials);
        if managed {
            let mut guard = CHILD.lock().unwrap();
            let Some(child) = guard.as_mut() else { return };
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(exit)) => {
                    *guard = None;
                    report(
                        None,
                        format!("Worker stopped ({exit}). Restart JobSeeker to reconnect."),
                    );
                    return;
                }
                Err(e) => {
                    report(None, format!("Cannot check worker process: {e}"));
                    return;
                }
            }
        }
        match ready {
            Ok(()) => report(
                Some(credentials.clone()),
                if worker_crawls() {
                    "Worker connected. Worker discovery is active, so desktop discovery is paused."
                } else {
                    "Worker connected. Health check passed."
                },
            ),
            Err(err) => {
                let paused = if worker_crawls() {
                    " Desktop discovery paused until worker ownership is resolved."
                } else {
                    ""
                };
                report(None, format!("{err}. Retrying automatically.{paused}"))
            }
        }
        std::thread::sleep(Duration::from_secs(10));
    }
}

pub fn start_sidecar(data_dir: &Path, resource_dir: Option<&Path>) {
    let dir = data_dir.to_owned();
    let resources = resource_dir.map(Path::to_owned);
    // Wait for the external scheduler's first health report before starting a sweep.
    WORKER_CRAWLS.store(
        std::env::var_os("AUTOJOB_PORT").is_some() && std::env::var_os("AUTOJOB_TOKEN").is_some(),
        Ordering::Release,
    );
    report(None, "Checking worker configuration…");
    std::thread::spawn(move || {
        if let Err(err) = connect(&dir, resources.as_deref()) {
            shutdown_sidecar();
            WORKER_CRAWLS.store(false, Ordering::Release);
            report(None, format!("Worker offline. {err}"));
        }
    });
}
fn connect(data_dir: &Path, resource_dir: Option<&Path>) -> Result<()> {
    if std::env::var_os("AUTOJOB_PORT").is_some() || std::env::var_os("AUTOJOB_TOKEN").is_some() {
        let port = std::env::var("AUTOJOB_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|n| *n != 0)
            .context("Set a valid AUTOJOB_PORT and AUTOJOB_TOKEN together")?;
        let token = std::env::var("AUTOJOB_TOKEN")
            .ok()
            .filter(|t| !t.trim().is_empty())
            .context("Missing AUTOJOB_TOKEN")?;
        monitor((port, token), false);
        return Ok(());
    }
    if std::env::var("AUTOJOB_DISABLE_WORKER")
        .is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    {
        report(
            None,
            "Worker startup disabled. Local tracking is available.",
        );
        return Ok(());
    }
    let Some(executable) = worker_executable(resource_dir) else {
        report(
            None,
            "No worker installed. Set AUTOJOB_WORKER_PATH or use local tracking.",
        );
        return Ok(());
    };
    ensure!(
        executable.is_file(),
        "AUTOJOB_WORKER_PATH does not point to a file"
    );
    let mut command = Command::new(executable);
    command
        .arg("--data-dir")
        .arg(data_dir)
        .args(["--host", "127.0.0.1", "--port", "0", "--parent-pid"])
        .arg(std::process::id().to_string())
        .args(["--log-level", "info"])
        .env("AUTOJOB_WORKER_DISCOVERY", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| anyhow::anyhow!("Could not launch worker: {e}"))?;
    let stdout = child.stdout.take().context("Worker output missing")?;
    *CHILD.lock().unwrap() = Some(child);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut pending = Some(tx);
        // Keep draining stdout after the handshake so the child cannot block on a full pipe.
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(payload) = line.strip_prefix("AUTOJOB_READY ") {
                if let Some(sender) = pending.take() {
                    let _ = sender.send(handshake(payload));
                }
            }
        }
    });
    let credentials = rx
        .recv_timeout(Duration::from_secs(30))
        .map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => {
                anyhow::anyhow!("No startup handshake after 30 seconds")
            }
            mpsc::RecvTimeoutError::Disconnected => {
                anyhow::anyhow!("Worker exited before the startup handshake")
            }
        })??;
    monitor(credentials, true);
    Ok(())
}
pub fn shutdown_sidecar() {
    if let Some(mut child) = CHILD.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    report(None, "Worker stopped");
}
fn worker_executable(resource_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AUTOJOB_WORKER_PATH").map(PathBuf::from) {
        return Some(path);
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

pub fn autonomous_allowed(db: &Connection, id: &str) -> Result<bool> {
    let s = crate::settings::load(db)?;
    Ok(s["mode"]=="autonomous" && s["autonomous_opt_in"]==true &&
 db.prepare("SELECT 1 FROM jobs WHERE id=? AND status='ready_to_apply' AND match_score>=95 AND lower(ats_provider)!='linkedin' AND lower(source) NOT LIKE '%linkedin%' AND lower(application_url) NOT LIKE '%linkedin.com%'")?.exists([id])?)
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
                    let mode = val(f, "mode");
                    ensure!(
                        mode == "assisted" || (mode == "autonomous" && autonomous_allowed(db, id)?),
                        "Submission mode changed. Refresh the job before starting."
                    );
                    health(&(port, token.clone()))?;
                    format!("applications/start/{id}?requested_mode={mode}")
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
    let client = client(90)?;
    let url = format!("http://127.0.0.1:{port}/api/v1/{endpoint}");
    let response = if op == "status" {
        client.get(url)
    } else {
        client.post(url)
    }
    .bearer_auth(token)
    .send()
    .context("Worker request interrupted. Check the application history before retrying")?;
    ensure!(
        response.status().is_success(),
        "Worker returned HTTP {}. Refresh the job and check Runs for details",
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_handshake() {
        for line in [
            r#"{}"#,
            r#"{"port":0,"token":"abc"}"#,
            r#"{"port":65536,"token":"abc"}"#,
            r#"{"port":9999,"token":" "}"#,
            "invalid",
        ] {
            assert!(handshake(line).is_err());
        }
        assert_eq!(
            handshake(r#"{"port":9999,"token":"abc"}"#).unwrap(),
            (9999, "abc".into())
        );
    }
}
