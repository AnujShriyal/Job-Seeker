use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};
use uuid::Uuid;

pub fn open(path: &Path) -> Result<Connection> {
    let mut db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "foreign_keys", true)?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if !tx
        .prepare("SELECT 1 FROM sqlite_master WHERE type='table'")?
        .exists([])?
    {
        tx.execute_batch(include_str!("schema.sql"))?;
    }
    ensure!(
        tx.prepare("SELECT 1 FROM alembic_version WHERE version_num='3a832ea95481'")?
            .exists([])?,
        "Unsupported JobSeeker schema"
    );
    tx.execute_batch("CREATE TABLE IF NOT EXISTS native_visits(day TEXT, company TEXT COLLATE NOCASE, PRIMARY KEY(day,company));")?;
    tx.commit()?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    Ok(db)
}

// SQLAlchemy's JSON column contains a serialized JSON string in older builds.
pub fn setting(db: &Connection, key: &str, default: Value) -> Result<Value> {
    let raw: Option<String> = db
        .query_row("SELECT value FROM app_settings WHERE key=?", [key], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(match raw {
        None => default,
        Some(s) => match serde_json::from_str(&s)? {
            Value::String(inner) => serde_json::from_str(&inner)?,
            v => v,
        },
    })
}
pub fn put(db: &Connection, key: &str, value: &Value) -> Result<()> {
    db.execute("INSERT INTO app_settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=CURRENT_TIMESTAMP",params![key,serde_json::to_string(&value.to_string())?])?;
    Ok(())
}

pub const PROFILE_FIELDS: [&str; 11] = [
    "Full name",
    "Email",
    "Phone",
    "City",
    "State",
    "Country",
    "Work authorization",
    "LinkedIn",
    "GitHub",
    "Portfolio",
    "Summary",
];
#[derive(Default)]
pub struct Profile {
    pub id: String,
    pub fields: [String; 11],
    pub sponsor: bool,
    pub relocate: bool,
    pub remote: bool,
    pub prefs: Value,
}
impl Profile {
    pub fn load(db: &Connection) -> Result<Self> {
        let mut profile = Self::default();
        let mut stmt=db.prepare("SELECT id,full_name,email,phone,city,state,country,work_authorization,linkedin_url,github_url,portfolio_url,summary_baseline,requires_sponsorship,willing_to_relocate,target_preferences FROM candidate_profiles ORDER BY created_at LIMIT 1")?;
        if let Some(r) = stmt.query([])?.next()? {
            profile.id = r.get(0)?;
            for (i, f) in profile.fields.iter_mut().enumerate() {
                *f = r.get::<_, Option<String>>(i + 1)?.unwrap_or_default();
            }
            profile.sponsor = r.get(12)?;
            profile.relocate = r.get(13)?;
            profile.prefs = serde_json::from_str(&r.get::<_, String>(14)?)?;
            profile.remote = profile.prefs["remote_only"] == true;
        }
        Ok(profile)
    }
    pub fn save(&mut self, db: &Connection) -> Result<()> {
        let f = &self.fields;
        ensure!(
            f[..7].iter().all(|v| !v.trim().is_empty()),
            "Complete the first seven fields"
        );
        ensure!(
            f[1].split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && b.contains('.')),
            "Enter a valid email address"
        );
        let key = if self.id.is_empty() {
            Uuid::new_v4().to_string()
        } else {
            self.id.clone()
        };
        if self.prefs.is_null() {
            self.prefs = json!({});
        }
        ensure!(self.prefs.is_object(), "Invalid profile preferences");
        self.prefs["remote_only"] = json!(self.remote);
        db.execute("INSERT INTO candidate_profiles(id,full_name,email,phone,city,state,country,work_authorization,linkedin_url,github_url,portfolio_url,summary_baseline,requires_sponsorship,willing_to_relocate,target_preferences,citizenship,requires_future_sponsorship,notice_period_weeks)
 VALUES(?,?,?,?,?,?,?, ?,NULLIF(?,''),NULLIF(?,''),NULLIF(?,''),?,?,?,?,'[]',0,2)
 ON CONFLICT(id) DO UPDATE SET full_name=excluded.full_name,email=excluded.email,phone=excluded.phone,city=excluded.city,state=excluded.state,country=excluded.country,work_authorization=excluded.work_authorization,linkedin_url=excluded.linkedin_url,github_url=excluded.github_url,portfolio_url=excluded.portfolio_url,summary_baseline=excluded.summary_baseline,requires_sponsorship=excluded.requires_sponsorship,willing_to_relocate=excluded.willing_to_relocate,target_preferences=excluded.target_preferences,updated_at=CURRENT_TIMESTAMP",
 params![key,f[0],f[1],f[2],f[3],f[4],f[5],f[6],f[7],f[8],f[9],f[10],self.sponsor,self.relocate,self.prefs.to_string()])?;
        self.id = key;
        Ok(())
    }
}

#[derive(Default)]
pub struct Filter {
    pub search: String,
    pub status: String,
    pub remote: bool,
    pub source: String,
    pub min: i32,
    pub recent: bool,
    pub page: i64,
}
pub struct Job {
    pub id: String,
    pub title: String,
    pub company: String,
    pub location: String,
    pub status: String,
    pub score: Option<f64>,
    pub source: String,
    pub date: String,
    pub workplace: String,
    pub salary: Option<String>,
    pub fresh: bool,
}
pub fn jobs(db: &Connection, f: &Filter) -> Result<Vec<Job>> {
    let mut s = db.prepare(
        "SELECT id,title,company,location,status,match_score,source,datetime(date_discovered,'localtime'),
                workplace_type,salary_info,date_discovered >= datetime('now','-1 day')
 FROM jobs
 WHERE (?1='' OR instr(lower(company||' '||title||' '||location),lower(?1))>0)
 AND (?2='' OR status=?2) AND (NOT ?3 OR workplace_type='remote')
 AND (?4='' OR source=?4) AND (?5=0 OR match_score>=?5)
 ORDER BY CASE WHEN NOT ?6 THEN match_score END DESC,date_discovered DESC,id LIMIT 26 OFFSET ?7",
    )?;
    let rows = s.query_map(
        params![
            f.search,
            f.status,
            f.remote,
            f.source,
            f.min,
            f.recent,
            f.page * 25
        ],
        |r| {
            Ok(Job {
                id: r.get(0)?,
                title: r.get(1)?,
                company: r.get(2)?,
                location: r.get(3)?,
                status: r.get(4)?,
                score: r.get(5)?,
                source: r.get(6)?,
                date: r.get(7)?,
                workplace: r.get(8)?,
                salary: r.get(9)?,
                fresh: r.get(10)?,
            })
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
pub fn action(db: &mut Connection, id: &str, old: &str, new: &str) -> Result<()> {
    ensure!(
        matches!(
            new,
            "ready_to_apply" | "skipped" | "archived" | "discovered" | "applied"
        ),
        "Invalid action"
    );
    let tx = db.transaction()?;
    ensure!(tx.execute("UPDATE jobs SET status=? WHERE id=? AND status=? AND status NOT IN ('applied','applying','tailoring') AND NOT EXISTS (SELECT 1 FROM applications WHERE job_id=jobs.id AND status NOT IN ('FAILED','CANCELLED','ABORTED','DISCARDED'))",params![new,id,old])?==1,"Job changed or has an active or submitted application");
    if new == "applied" {
        let source: String =
            tx.query_row("SELECT source FROM jobs WHERE id=?", [id], |r| r.get(0))?;
        let settings = crate::settings::load(&tx)?;
        let caps = &settings["daily_caps"];
        let global_cap = caps["global"].as_i64().unwrap_or(20).max(0);
        let is_linkedin = source.to_ascii_lowercase().contains("linkedin");
        let lane_cap = if is_linkedin {
            caps["linkedin"].as_i64().unwrap_or(25).max(0)
        } else {
            caps["ats"].as_i64().unwrap_or(40).max(0)
        };
        let global_used: i64 = tx.query_row(
            "SELECT count(*) FROM applications WHERE date(started_at,'localtime')=date('now','localtime') AND status NOT IN ('FAILED','CANCELLED','ABORTED','DISCARDED')",
            [],
            |r| r.get(0),
        )?;
        ensure!(
            global_used < global_cap,
            "Daily application cap of {global_cap} reached"
        );
        let lane_used: i64 = tx.query_row(
            "SELECT count(*) FROM applications WHERE date(started_at,'localtime')=date('now','localtime') AND status NOT IN ('FAILED','CANCELLED','ABORTED','DISCARDED') AND (lower(platform) LIKE '%linkedin%')=?1",
            [is_linkedin],
            |r| r.get(0),
        )?;
        ensure!(
            lane_used < lane_cap,
            "{} daily safety limit of {lane_cap} reached",
            if is_linkedin { "LinkedIn" } else { "ATS" }
        );
        tx.execute("INSERT INTO applications(id,job_id,platform,submission_mode,status,completed_at,duration_seconds) SELECT ?,id,source,'MANUAL','APPLIED',CURRENT_TIMESTAMP,0 FROM jobs WHERE id=?",params![Uuid::new_v4().to_string(),id])?;
    }
    tx.execute("INSERT INTO audit_logs(id,entity_type,entity_id,event_type,severity,message,details) VALUES(?,'job',?,'job_action','INFO',?,?)",params![Uuid::new_v4().to_string(),id,new,json!({"previous":old}).to_string()])?;
    tx.commit()?;
    Ok(())
}
pub fn export(db: &Connection, path: &Path) -> Result<()> {
    let mut s=db.prepare("SELECT a.id,j.company,j.title,a.platform,a.status,datetime(a.started_at,'localtime'),coalesce(datetime(a.completed_at,'localtime'),''),coalesce(a.duration_seconds,0)||'',coalesce(a.confirmation_receipt,''),coalesce(a.failure_reason,'') FROM applications a JOIN jobs j ON j.id=a.job_id ORDER BY a.started_at DESC")?;
    let mut out = csv::Writer::from_writer(std::fs::File::create_new(path)?);
    out.write_record([
        "ID",
        "Company",
        "Job",
        "Platform",
        "Status",
        "Started (local)",
        "Completed (local)",
        "Seconds",
        "Receipt",
        "Failure",
    ])?;
    let mut rows = s.query([])?;
    while let Some(r) = rows.next()? {
        let mut fields = Vec::new();
        for i in 0..10 {
            let mut v: String = r.get(i)?;
            if v.trim_start().starts_with(['=', '+', '-', '@']) {
                v.insert(0, '\'');
            }
            fields.push(v);
        }
        out.write_record(fields)?;
    }
    out.flush()?;
    Ok(())
}
