//! Optional adapter for a separately managed worker sharing this database.
use crate::{val, Form};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use rusqlite::Connection;
use std::{io::Read, path::Path, time::Duration};

fn connection() -> Option<(u16, String)> {
    let port = std::env::var("AUTOJOB_PORT").ok()?.parse::<u16>().ok()?;
    let token = std::env::var("AUTOJOB_TOKEN").ok()?;
    (port > 0 && !token.trim().is_empty()).then_some((port, token))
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
