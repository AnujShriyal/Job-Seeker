mod discovery;
mod partner;
mod records;
mod store;
mod views;

use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use rusqlite::{Connection, DatabaseName};
use serde_json::{json, Value};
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
pub fn schedule(path: &Path) -> Result<(bool, u64)> {
    let settings = settings(&store::open(path)?)?;
    Ok((
        settings["native_schedule"] == true,
        settings["crawl_interval_minutes"]
            .as_u64()
            .unwrap_or(5)
            .clamp(1, 1440),
    ))
}
pub fn discover(path: &Path) -> Result<String> {
    let limit = settings(&store::open(path)?)?["crawl_max_companies_per_day"]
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
fn settings(db: &Connection) -> Result<Value> {
    let mut v = store::setting(db, "system_settings", json!({}))?;
    ensure!(v.is_object(), "Invalid system settings");
    let defaults = json!({"native_schedule":false,"crawl_interval_minutes":5,"crawl_max_companies_per_day":50,"daily_caps":{"linkedin":25,"ats":40,"global":20},"mode":"assisted","company_cooldown_days":14,"working_hours":{"start":"08:30","end":"18:30","days":[0,1,2,3,4]},"autonomous_opt_in":false,"linkedin_opt_in":false,"llm":{"provider":"openai","model":"gpt-4o-mini","model_strong":"gpt-4o","monthly_budget_usd":30.0,"spend_this_month_usd":0.0},"inter_application_cooldown_min":[3,8]});
    for (key, value) in defaults.as_object().unwrap() {
        if v[key].is_null() {
            v[key] = value.clone();
        }
    }
    Ok(v)
}
fn save_settings(db: &mut Connection, f: &Form) -> Result<()> {
    let tx = db.transaction()?;
    let mut s = settings(&tx)?;
    for (key, max) in [
        ("crawl_interval_minutes", 1440),
        ("crawl_max_companies_per_day", 500),
        ("company_cooldown_days", 365),
    ] {
        let n = val(f, key).parse::<i64>()?;
        ensure!((1..=max).contains(&n), "Invalid {key}");
        s[key] = json!(n);
    }
    s["native_schedule"] = json!(f.contains_key("native_schedule"));
    ensure!(
        s["daily_caps"].is_object() && s["working_hours"].is_object(),
        "Invalid application settings"
    );
    for key in ["global", "ats", "linkedin"] {
        let n = val(f, key).parse::<i64>()?;
        ensure!((0..=500).contains(&n), "Invalid daily limit");
        s["daily_caps"][key] = json!(n);
    }
    for key in ["start", "end"] {
        let t = val(f, key);
        ensure!(
            regex::Regex::new(r"^([01][0-9]|2[0-3]):[0-5][0-9]$")?.is_match(t),
            "Invalid time"
        );
        s["working_hours"][key] = json!(t);
    }
    ensure!(
        val(f, "start") < val(f, "end"),
        "Working hours must end after they start"
    );
    let days: Vec<_> = (0..7)
        .filter(|i| f.contains_key(&format!("day{i}")))
        .collect();
    s["working_hours"]["days"] = json!(days);
    store::put(&tx, "system_settings", &s)?;
    tx.commit()?;
    Ok(())
}
fn board(db: &mut Connection, f: &Form) -> Result<()> {
    let tx = db.transaction()?;
    let name = val(f, "company").trim();
    ensure!(!name.is_empty() && name.len() <= 120, "Enter a company");
    let same = |b: &Value| {
        b["company"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    };
    let existing = discovery::registry(&tx)?.into_iter().find(same);
    let mut item = existing.unwrap_or_else(|| json!({"company":name,"providers":[]}));
    let p = val(f, "provider");
    if !p.is_empty() {
        let token = val(f, "token").trim();
        ensure!(
            discovery::PROVIDERS.contains(&p) && discovery::valid_token(token),
            "Invalid provider or board token"
        );
        item[discovery::token_key(p)] = json!(token);
        let providers = item["providers"]
            .as_array_mut()
            .context("Invalid provider list")?;
        if !providers.contains(&json!(p)) {
            providers.push(json!(p));
        }
        item["enabled"] = json!(true);
    } else {
        ensure!(
            item["providers"].as_array().is_some_and(|v| !v.is_empty()),
            "Unknown company"
        );
        item["enabled"] = json!(item["enabled"] == false);
    }
    let mut data = store::setting(&tx, "company_sources", json!([]))?;
    let entries = data.as_array_mut().context("Invalid sources")?;
    entries.retain(|b| !same(b));
    entries.push(item);
    store::put(&tx, "company_sources", &data)?;
    tx.commit()?;
    Ok(())
}

pub fn import_text(encoded: &str) -> Result<String> {
    ensure!(encoded.len() <= 7_000_000, "Select a file under 5 MB");
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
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

pub fn render(path: &Path, page: &str, params: &Form) -> Result<String> {
    let db = store::open(path)?;
    Ok(views::screen(&db, path, page, params)?.into_string())
}
pub fn mutate(path: &Path, action: &str, f: &Form) -> Result<String> {
    let mut db = store::open(path)?;
    let id = val(f, "id");
    match action {
        "profile" => {
            let mut profile = Profile::load(&db)?;
            for (i, field) in profile.fields.iter_mut().enumerate() {
                *field = val(f, &format!("f{i}")).trim().into();
            }
            profile.sponsor = f.contains_key("sponsor");
            profile.remote = f.contains_key("remote");
            profile.relocate = f.contains_key("relocate");
            profile.save(&db)?;
        }
        "record" | "delete" => records::update(&db, f, action == "delete")?,
        "settings" => save_settings(&mut db, f)?,
        "board" => board(&mut db, f)?,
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
            &json!({"crawl_interval_minutes":42}),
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
        assert!(render(&path, "home", &empty)?.contains("Set up your profile"));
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
        mutate(&path, "record", &record)?;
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
