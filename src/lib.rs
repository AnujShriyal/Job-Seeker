mod discovery;
mod partner;
mod records;
mod resume;
mod settings;
mod store;
mod ui;
mod views;

use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use rusqlite::DatabaseName;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use store::Profile;
use uuid::Uuid;

pub type Form = BTreeMap<String, String>;

fn val<'a>(data: &'a Form, key: &str) -> &'a str {
    data.get(key).map(String::as_str).unwrap_or("")
}

pub fn database_path() -> Result<PathBuf> {
    let home = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .context("Missing home directory")?;
    let path = resolve(
        &home,
        std::env::var_os("AUTOJOB_DATA_DIR").map(PathBuf::from),
        std::env::var_os("AUTOJOB_DB_PATH").map(PathBuf::from),
    )?;
    std::fs::create_dir_all(path.parent().context("Missing database directory")?)?;
    store::open(&path)?;
    Ok(path)
}

fn resolve(home: &Path, dir: Option<PathBuf>, file: Option<PathBuf>) -> Result<PathBuf> {
    let native = home.join("JobSeekerNative/data");
    let original = home.join("JobSeeker/data");
    let default = if native.join("autojob.db").exists() {
        native
    } else {
        original
    };
    let path = dir
        .unwrap_or(default)
        .join(file.unwrap_or_else(|| "autojob.db".into()));
    Ok(std::path::absolute(path)?)
}

pub fn start_worker(data_dir: &Path, resource_dir: Option<&Path>) {
    partner::start_sidecar(data_dir, resource_dir);
}

pub use partner::{enabled as worker_enabled, worker_crawls};
pub fn worker_status() -> String {
    partner::status()
}

pub fn stop_worker() {
    partner::shutdown_sidecar();
}

pub fn schedule(path: &Path) -> Result<(bool, u64)> {
    let settings = settings::load(&store::open(path)?)?;
    Ok((
        settings["native_schedule"] == true && !partner::worker_crawls(),
        settings["crawl_interval_minutes"]
            .as_u64()
            .unwrap_or(5)
            .clamp(1, 1440),
    ))
}

pub fn discover(path: &Path) -> Result<String> {
    ensure!(!partner::worker_crawls(),"Discovery is managed by the external worker. Disable AUTOJOB_WORKER_DISCOVERY to use desktop discovery.");
    let limit = settings::load(&store::open(path)?)?["crawl_max_companies_per_day"]
        .as_i64()
        .unwrap_or(50)
        .clamp(1, 500);
    discovery::sweep(path, limit)
}

// SQLite changes made by a separate worker are visible on this long-lived connection.
pub fn activity_monitor(path: &Path) -> Result<impl FnMut() -> Result<bool>> {
    let db = store::open(path)?;
    let mut version: i64 = db.pragma_query_value(None, "data_version", |row| row.get(0))?;
    Ok(move || {
        let next = db.pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok(std::mem::replace(&mut version, next) != next)
    })
}

pub fn import_text(encoded: &str) -> Result<String> {
    ensure!(encoded.len() <= 7_000_000, "Select a file under 5 MB");
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    ensure!(bytes.len() <= 5_000_000, "Select a file under 5 MB");
    let text = if bytes.starts_with(b"%PDF-") {
        pdf_extract::extract_text_from_mem(&bytes)?
    } else {
        String::from_utf8(bytes)?
    };
    ensure!(
        !text.trim().is_empty() && text.len() < 500_000 && !text.contains('\0'),
        "Choose a readable PDF or text résumé"
    );
    Ok(text)
}

pub fn import_draft(encoded: &str) -> Result<String> {
    Ok(serde_json::to_string(&resume::draft(&import_text(
        encoded,
    )?))?)
}

pub fn render(path: &Path, page: &str, params: &Form) -> Result<String> {
    let db = store::open(path)?;
    Ok(views::screen(&db, path, page, params)?.into_string())
}

pub fn mutate(path: &Path, action: &str, f: &Form) -> Result<String> {
    let mut db = store::open(path)?;
    let id = val(f, "id");
    match action {
        "profile" => {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut profile = Profile::load(&tx)?;
            for (i, field) in profile.fields.iter_mut().enumerate() {
                *field = val(f, &format!("f{i}")).trim().into();
            }
            profile.sponsor = f.contains_key("sponsor");
            profile.remote = f.contains_key("remote");
            profile.relocate = f.contains_key("relocate");
            if let Some(keywords) = f.get("resume_keywords") {
                let skills: Vec<_> = keywords
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                ensure!(
                    skills.len() <= 100 && skills.iter().all(|s| s.len() <= 60),
                    "Use up to 100 short skill keywords"
                );
                ensure!(
                    profile.prefs.is_null() || profile.prefs.is_object(),
                    "Invalid profile preferences"
                );
                profile.prefs["resume_keywords"] = serde_json::json!(skills);
            }
            profile.save(&tx)?;
            let count = discovery::rescore(&tx)?;
            tx.commit()?;
            return Ok(format!("Profile saved · {count} jobs recalculated"));
        }
        "record" | "delete" => {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            records::update(&tx, f, action == "delete")?;
            if matches!(val(f, "table"), "skills" | "candidate_profiles") {
                discovery::rescore(&tx)?;
            }
            tx.commit()?;
        }
        "settings" => settings::save(&mut db, f)?,
        "board" => discovery::update_board(&mut db, f)?,
        "job" => {
            let (old, new) = (val(f, "old"), val(f, "new"));
            ensure!(
                new != "applied" || old == "ready_to_apply",
                "Shortlist the job before recording an application"
            );
            store::action(&mut db, id, old, new)?;
        }
        "open" => {
            let url: String =
                db.query_row("SELECT application_url FROM jobs WHERE id=?", [id], |r| {
                    r.get(0)
                })?;
            let parsed = reqwest::Url::parse(&url)?;
            ensure!(
                parsed.scheme() == "https" && parsed.has_host(),
                "Only HTTPS job postings can be opened"
            );
            webbrowser::open(parsed.as_str())?;
            return Ok("Opened posting in browser".into());
        }
        "backup" | "export" => {
            let file = path.with_file_name(format!(
                "{}-{}.{}",
                action,
                Uuid::new_v4(),
                if action == "backup" { "db" } else { "csv" }
            ));
            if action == "backup" {
                db.backup(DatabaseName::Main, &file, None)?;
            } else {
                store::export(&db, &file)?;
            }
            return Ok(format!("Saved {}", file.display()));
        }
        "artifact" => return partner::artifact(&db, path, f),
        "partner" => return partner::request(&db, f),
        _ => bail!("Unknown action"),
    }
    Ok("Changes saved".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Result<Self> {
            let p = std::env::temp_dir().join(Uuid::new_v4().to_string());
            std::fs::create_dir(&p)?;
            Ok(Self(p))
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn form(fields: &[(&str, &str)]) -> Form {
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }
    #[test]
    fn migration_priority_and_backup() -> Result<()> {
        let root = TestDir::new()?;
        let first = resolve(&root.0, None, None)?;
        assert_eq!(first, root.0.join("JobSeeker/data/autojob.db"));
        std::fs::create_dir_all(first.parent().unwrap())?;
        let db = store::open(&first)?;
        store::put(
            &db,
            "system_settings",
            &serde_json::json!({"crawl_interval_minutes":42}),
        )?;
        let native = root.0.join("JobSeekerNative/data/autojob.db");
        std::fs::create_dir_all(native.parent().unwrap())?;
        db.backup(DatabaseName::Main, &native, None)?;
        assert_eq!(resolve(&root.0, None, None)?, native);
        assert_eq!(resolve(&root.0, None, Some(first.clone()))?, first);
        assert_eq!(schedule(&native)?, (false, 42));
        assert!(mutate(&native, "backup", &Form::new())?.contains("backup-"));
        Ok(())
    }
    #[test]
    fn navigation_and_forms() -> Result<()> {
        let root = TestDir::new()?;
        let path = root.0.join("test.db");
        let empty = Form::new();
        let onboarding = render(&path, "home", &empty)?;
        assert!(
            onboarding.contains("data-ob-step") && onboarding.contains("name=\"resume_keywords\"")
        );
        assert!(mutate(&path, "profile", &empty).is_err());
        let profile = form(&[
            ("f0", "<b>Test</b>"),
            ("f1", "test@example.org"),
            ("f2", "123"),
            ("f3", "City"),
            ("f4", "Region"),
            ("f5", "Country"),
            ("f6", "Permit"),
            ("remote", "on"),
        ]);
        mutate(&path, "profile", &profile)?;
        assert!(render(&path, "home", &empty)?.contains("Dashboard"));
        for page in [
            "dashboard",
            "jobs",
            "applications",
            "runs",
            "review",
            "settings",
            "profile",
            "onboarding",
        ] {
            let html = render(&path, page, &empty)?;
            assert!(html.contains("data-screen="));
            assert!(!html.contains("<b>Test</b>"));
        }
        let db = store::open(&path)?;
        let p = Profile::load(&db)?;
        assert!(p.remote);
        let record = form(&[
            ("owner", &p.id),
            ("table", "skills"),
            ("canonical_name", "Rust"),
            ("category", "technical"),
            ("proficiency", "advanced"),
            ("years_of_experience", "2"),
            ("last_used_year", "2026"),
            ("aliases", "[]"),
        ]);
        db.execute_batch(r#"INSERT INTO jobs(id,fingerprint,source,source_url,canonical_url,title,company,
            location,workplace_type,skills_required,description_clean,application_type,ats_provider,
            application_url,status,match_reasons,metadata)
            VALUES ('job','hash','lever','https://example.org','https://example.org','Rust Developer',
            'Acme','Remote','remote','[]','Build systems','ats_direct','lever',
            'https://example.org','discovered','[]','{"filter_reason":null}')"#)?;
        let score = || {
            db.query_row("SELECT match_score FROM jobs WHERE id='job'", [], |r| {
                r.get::<_, Option<f64>>(0)
            })
        };
        mutate(&path, "record", &record)?;
        assert_eq!(score()?, Some(30.0));
        let skill_id: String = db.query_row("SELECT id FROM skills", [], |r| r.get(0))?;
        mutate(
            &path,
            "delete",
            &form(&[("table", "skills"), ("owner", &p.id), ("id", &skill_id)]),
        )?;
        assert_eq!(score()?, None);
        let mut updated = profile.clone();
        updated.insert("resume_keywords".into(), "Rust".into());
        mutate(&path, "profile", &updated)?;
        assert_eq!(score()?, Some(30.0));
        assert!(render(&path, "profile", &empty)?.contains("Rust"));
        assert!(mutate(
            &path,
            "delete",
            &form(&[
                ("table", "candidate_profiles"),
                ("id", &p.id),
                ("owner", &p.id)
            ])
        )
        .is_err());
        assert!(render(&path, "bogus", &empty).is_err());
        Ok(())
    }
    #[test]
    fn settings_and_registry_round_trip() -> Result<()> {
        let root = TestDir::new()?;
        let path = root.0.join("test.db");
        let db = store::open(&path)?;
        let mut f = form(&[
            ("global", "10"),
            ("ats", "5"),
            ("linkedin", "0"),
            ("start", "08:30"),
            ("end", "17:00"),
            ("day0", "on"),
            ("company_cooldown_days", "12"),
            ("crawl_interval_minutes", "30"),
            ("crawl_max_companies_per_day", "12"),
            ("native_schedule", "on"),
        ]);
        mutate(&path, "settings", &f)?;
        assert_eq!(schedule(&path)?, (true, 30));
        f.insert("end".into(), "07:00".into());
        assert!(mutate(&path, "settings", &f).is_err());
        for p in ["lever", "ashby"] {
            mutate(
                &path,
                "board",
                &form(&[
                    ("company", "Test Company"),
                    ("token", "test-board"),
                    ("provider", p),
                ]),
            )?;
        }
        mutate(&path, "board", &form(&[("company", "test company")]))?;
        let boards = discovery::registry(&db)?;
        let last = boards.last().unwrap();
        assert_eq!(last["enabled"], false);
        assert_eq!(last["lever"], "test-board");
        assert_eq!(last["ashby"], "test-board");
        Ok(())
    }
    #[test]
    fn worker_updates_and_review_are_visible_without_network_calls() -> Result<()> {
        let root = TestDir::new()?;
        let path = root.0.join("test.db");
        let mut changed = activity_monitor(&path)?;
        let db = store::open(&path)?;
        assert!(!changed()?);
        db.execute_batch(
            "INSERT INTO jobs(id,fingerprint,source,source_url,canonical_url,title,company,
            location,workplace_type,skills_required,description_clean,application_type,ats_provider,
            application_url,status,match_reasons,metadata)
            VALUES ('job','hash','lever','https://example.org','https://example.org','Developer',
            'A & B','London','remote','[]','<script>untrusted</script>','ats_direct','lever',
            'https://example.org','ready_to_apply','[]','{}');
            INSERT INTO applications(id,job_id,platform,submission_mode,status)
            VALUES ('app','job','lever','ASSISTED_REVIEW','PAUSED_FOR_REVIEW');
            INSERT INTO audit_logs(id,entity_type,entity_id,event_type,severity,message,details)
            VALUES ('event','application','app','pause','INFO','Ready to check','{}');",
        )?;
        assert!(changed()?);
        assert!(!changed()?);
        let screen = render(&path, "review", &form(&[("id", "job")]))?;
        for text in [
            "PAUSED_FOR_REVIEW",
            "Ready to check",
            "A &amp; B",
            "&lt;script&gt;",
        ] {
            assert!(screen.contains(text), "Missing {text}");
        }
        assert!(!screen.contains("<script>"));
        assert!(mutate(
            &path,
            "job",
            &form(&[("id", "job"), ("old", "ready_to_apply"), ("new", "applied")])
        )
        .is_err());
        Ok(())
    }
    #[test]
    fn editable_settings_and_manual_caps() -> Result<()> {
        let root = TestDir::new()?;
        let path = root.0.join("test.db");
        let f = form(&[
            ("global", "1"),
            ("ats", "1"),
            ("linkedin", "0"),
            ("start", "08:30"),
            ("end", "17:00"),
            ("day0", "on"),
            ("company_cooldown_days", "12"),
            ("crawl_interval_minutes", "30"),
            ("crawl_max_companies_per_day", "12"),
            ("mode", "autonomous"),
            ("autonomous_opt_in", "on"),
            ("llm_provider", "gemini"),
            ("llm_model", "gemini-2.0-flash"),
            ("llm_model_strong", "gemini-2.5-pro"),
            ("llm_monthly_budget_usd", "12.50"),
        ]);
        mutate(&path, "settings", &f)?;
        let db = store::open(&path)?;
        let saved = settings::load(&db)?;
        assert_eq!(saved["mode"], "autonomous");
        assert_eq!(saved["autonomous_opt_in"], true);
        assert_eq!(saved["llm"]["provider"], "gemini");
        assert_eq!(saved["llm"]["model_strong"], "gemini-2.5-pro");
        assert_eq!(saved["llm"]["monthly_budget_usd"], 12.5);
        assert_eq!(saved["llm"]["spend_this_month_usd"], 0.0);

        // LinkedIn opt-in needs the typed acknowledgment the first time.
        let linkedin = form(&[
            ("global", "1"),
            ("ats", "1"),
            ("linkedin", "0"),
            ("start", "08:30"),
            ("end", "17:00"),
            ("day0", "on"),
            ("company_cooldown_days", "12"),
            ("crawl_interval_minutes", "30"),
            ("crawl_max_companies_per_day", "12"),
            ("linkedin_opt_in", "on"),
        ]);
        assert!(mutate(&path, "settings", &linkedin).is_err());
        let mut linkedin_ok = linkedin.clone();
        linkedin_ok.insert(
            "linkedin_acknowledgment".into(),
            "I UNDERSTAND THE RISK".into(),
        );
        mutate(&path, "settings", &linkedin_ok)?;
        let saved = settings::load(&db)?;
        assert_eq!(saved["linkedin_opt_in"], true);
        assert_eq!(saved["autonomous_opt_in"], false);
        assert_eq!(saved["mode"], "assisted");

        for (id, source, title) in [
            ("job-cap-1", "greenhouse", "Engineer One"),
            ("job-cap-2", "lever", "Engineer Two"),
            ("job-cap-3", "linkedin", "Engineer Three"),
        ] {
            db.execute(
                "INSERT INTO jobs(id,fingerprint,source,source_url,canonical_url,title,company,location,workplace_type,skills_required,description_clean,application_type,ats_provider,application_url,status,match_reasons,metadata) VALUES (?1,?1,?2,'https://example.org','https://example.org',?3,'Acme','Remote','remote','[]','Build systems','ats_direct',?2,'https://example.org','ready_to_apply','[]','{}')",
                rusqlite::params![id, source, title],
            )?;
        }
        assert!(mutate(
            &path,
            "job",
            &form(&[
                ("id", "job-cap-1"),
                ("old", "ready_to_apply"),
                ("new", "applied")
            ])
        )
        .is_ok());
        assert!(mutate(
            &path,
            "job",
            &form(&[
                ("id", "job-cap-2"),
                ("old", "ready_to_apply"),
                ("new", "applied")
            ])
        )
        .is_err());
        assert!(mutate(
            &path,
            "job",
            &form(&[
                ("id", "job-cap-3"),
                ("old", "ready_to_apply"),
                ("new", "applied")
            ])
        )
        .is_err());
        let dashboard = render(&path, "dashboard", &Form::new())?;
        assert!(dashboard.contains("discovery-chart"));
        assert_eq!(dashboard.matches("class=\"chart-column\"").count(), 7);
        let history = render(
            &path,
            "dashboard",
            &form(&[("period", "28"), ("offset", "-7")]),
        )?;
        assert!(history.contains("data-period=\"28\" aria-pressed=\"true\""));
        assert!(history.contains("0 in selected period"));
        let settings_page = render(&path, "settings", &Form::new())?;
        for field in [
            "name=\"mode\"",
            "name=\"autonomous_opt_in\"",
            "name=\"linkedin_opt_in\"",
            "name=\"linkedin_acknowledgment\"",
            "name=\"llm_provider\"",
            "name=\"llm_model\"",
            "name=\"llm_model_strong\"",
            "name=\"llm_monthly_budget_usd\"",
        ] {
            assert!(
                settings_page.contains(field),
                "missing settings field {field}"
            );
        }
        Ok(())
    }
    #[test]
    fn legacy_settings_merge_nested_defaults() -> Result<()> {
        let root = TestDir::new()?;
        let path = root.0.join("test.db");
        let db = store::open(&path)?;
        store::put(
            &db,
            "system_settings",
            &serde_json::json!({
                "mode": "assisted",
                "daily_caps": {"global": 5},
                "llm": {"provider": "gemini"}
            }),
        )?;
        let legacy = settings::load(&db)?;
        assert_eq!(legacy["daily_caps"]["global"], 5);
        assert_eq!(legacy["daily_caps"]["ats"], 40);
        assert_eq!(legacy["daily_caps"]["linkedin"], 25);
        assert_eq!(legacy["llm"]["provider"], "gemini");
        assert_eq!(legacy["llm"]["model"], "gpt-4o-mini");
        assert_eq!(legacy["llm"]["monthly_budget_usd"], 30.0);
        assert_eq!(legacy["working_hours"]["start"], "08:30");
        Ok(())
    }
    #[test]
    fn import_and_attachment_checks() -> Result<()> {
        let root = TestDir::new()?;
        let path = root.0.join("test.db");
        assert_eq!(import_text("SGVsbG8=")?, "Hello");
        assert!(import_text("AA==").is_err());
        assert!(mutate(&path, "artifact", &form(&[("kind", "other")])).is_err());
        assert!(mutate(&path, "arbitrary", &Form::new()).is_err());
        Ok(())
    }
}
