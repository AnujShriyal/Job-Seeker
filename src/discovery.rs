use crate::store::{self, Profile};
use crate::{val, Form};
use anyhow::{ensure, Context, Result};
use regex::Regex;
use reqwest::{blocking::Client, Url};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, io::Read, path::Path, sync::LazyLock, time::Duration};
use uuid::Uuid;

pub const PROVIDERS: [&str; 3] = ["greenhouse", "lever", "ashby"];
pub fn token_key(p: &str) -> &str {
    if p == "greenhouse" {
        "greenhouse_token"
    } else {
        p
    }
}
pub fn registry(db: &Connection) -> Result<Vec<Value>> {
    let seed: Value = serde_json::from_str(include_str!("assets/company_registry.json"))?;
    let mut list = seed["companies"]
        .as_array()
        .context("Missing registry")?
        .clone();
    let custom = store::setting(db, "company_sources", json!([]))?;
    for item in custom.as_array().context("Invalid company_sources")? {
        let name = item["company"].as_str().context("Missing company")?;
        if let Some(existing) = list.iter_mut().find(|v| {
            v["company"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(name))
        }) {
            existing
                .as_object_mut()
                .unwrap()
                .extend(item.as_object().unwrap().clone());
        } else {
            list.push(item.clone())
        }
    }
    Ok(list)
}
pub fn valid_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 120
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn fetch(c: &Client, provider: &str, t: &str) -> Result<Value> {
    ensure!(valid_token(t), "Invalid board token");
    let url = match provider {
        "lever" => format!("https://api.lever.co/v0/postings/{t}?mode=json"),
        "ashby" => format!("https://api.ashbyhq.com/posting-api/job-board/{t}"),
        _ => format!("https://boards-api.greenhouse.io/v1/boards/{t}/jobs?content=true"),
    };
    let mut bytes = Vec::new();
    c.get(url)
        .send()?
        .error_for_status()?
        .take(32 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
fn canonical(url: &str) -> Result<String> {
    let mut u = Url::parse(url)?;
    ensure!(
        u.scheme() == "https" && u.has_host(),
        "Expected HTTPS job URL"
    );
    u.set_fragment(None);
    let pairs: Vec<_> = u
        .query_pairs()
        .filter(|(k, v)| {
            !v.is_empty()
                && !matches!(
                    k.to_ascii_lowercase().as_str(),
                    "utm_source"
                        | "utm_medium"
                        | "utm_campaign"
                        | "utm_term"
                        | "utm_content"
                        | "ref"
                        | "reference"
                        | "source"
                        | "trackingid"
                        | "tracking_id"
                        | "fbclid"
                        | "gclid"
                        | "trk"
                        | "midtoken"
                )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    u.set_query(None);
    if !pairs.is_empty() {
        u.query_pairs_mut().extend_pairs(pairs);
    }
    if u.path().len() > 1 {
        let path = u.path().trim_end_matches('/').to_owned();
        u.set_path(&path);
    }
    Ok(u.to_string())
}
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]*>").unwrap());
static VISA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(us citizen only|citizenship required|u\.s\. citizen|no visa sponsorship|not eligible for visa sponsorship|must possess active security clearance|must have ts/sci)\b").unwrap()
});
static KEYWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z][A-Za-z0-9+#.-]{1,}").expect("valid keyword regex"));

fn add_keywords(tokens: &mut BTreeSet<String>, text: &str) {
    const STOP: &[&str] = &[
        "and",
        "the",
        "for",
        "with",
        "from",
        "that",
        "this",
        "your",
        "you",
        "are",
        "our",
        "will",
        "have",
        "has",
        "was",
        "were",
        "into",
        "over",
        "under",
        "about",
        "their",
        "they",
        "them",
        "who",
        "what",
        "when",
        "where",
        "which",
        "while",
        "using",
        "used",
        "work",
        "working",
        "role",
        "team",
        "teams",
        "job",
        "jobs",
        "experience",
        "years",
        "year",
        "plus",
        "preferred",
        "required",
        "requirements",
        "responsibilities",
        "about",
        "join",
        "build",
        "building",
        "strong",
        "skills",
        "skill",
        "ability",
        "including",
        "etc",
        "all",
        "any",
        "can",
        "may",
        "more",
        "most",
        "other",
        "than",
        "then",
        "there",
        "these",
        "those",
        "not",
        "but",
        "its",
        "it's",
        "as",
        "at",
        "by",
        "in",
        "of",
        "on",
        "or",
        "to",
        "is",
        "be",
        "an",
        "a",
        "we",
        "us",
        "new",
        "well",
        "across",
        "through",
        "within",
        "also",
        "such",
        "per",
    ];
    for found in KEYWORD.find_iter(text) {
        let word = found.as_str().trim_matches('.').to_ascii_lowercase();
        if word.len() >= 2 && word.len() <= 40 && !STOP.contains(&word.as_str()) {
            tokens.insert(word);
        }
    }
}

fn collect_pref_keywords(tokens: &mut BTreeSet<String>, value: &Value) {
    match value {
        Value::String(text) => add_keywords(tokens, text),
        Value::Array(items) => {
            for item in items {
                collect_pref_keywords(tokens, item);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                if matches!(
                    key.as_str(),
                    "target_roles"
                        | "target_titles"
                        | "roles"
                        | "titles"
                        | "keywords"
                        | "skills"
                        | "resume_keywords"
                ) {
                    collect_pref_keywords(tokens, item);
                }
            }
        }
        _ => {}
    }
}

fn candidate_keywords(db: &Connection, profile: &Profile) -> Vec<String> {
    let mut tokens = BTreeSet::new();
    add_keywords(&mut tokens, &profile.fields[10]);
    collect_pref_keywords(&mut tokens, &profile.prefs);
    if !profile.id.is_empty() {
        if let Ok(mut stmt) =
            db.prepare("SELECT canonical_name, aliases FROM skills WHERE candidate_id=?")
        {
            if let Ok(rows) = stmt.query_map([&profile.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for row in rows.flatten() {
                    add_keywords(&mut tokens, &row.0);
                    if let Ok(Value::Array(aliases)) = serde_json::from_str::<Value>(&row.1) {
                        for alias in aliases {
                            if let Some(text) = alias.as_str() {
                                add_keywords(&mut tokens, text);
                            }
                        }
                    }
                }
            }
        }
    }
    tokens.into_iter().take(160).collect()
}

fn contains_keyword(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let begin = start + pos;
        let end = begin + needle.len();
        let before_ok = haystack[..begin]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        start = begin + needle.len().max(1);
    }
    false
}

fn score_job(
    keywords: &[String],
    title: &str,
    description: &str,
    workplace: &str,
    profile: &Profile,
) -> Option<(f64, Vec<String>)> {
    if keywords.is_empty() {
        return None;
    }
    let title_l = title.to_ascii_lowercase();
    let description_l: String = description
        .chars()
        .take(40_000)
        .collect::<String>()
        .to_ascii_lowercase();
    let mut title_hits = Vec::new();
    let mut description_hits = Vec::new();
    for keyword in keywords {
        if contains_keyword(&title_l, keyword) {
            title_hits.push(keyword.clone());
        } else if contains_keyword(&description_l, keyword) {
            description_hits.push(keyword.clone());
        }
    }
    let mut score = 15.0
        + (title_hits.len().min(5) as f64) * 10.0
        + (description_hits.len().min(10) as f64) * 3.0;
    let mut reasons = Vec::new();
    if !title_hits.is_empty() {
        reasons.push(format!("title matches: {}", title_hits.join(", ")));
    }
    if !description_hits.is_empty() {
        reasons.push(format!(
            "description matches: {}",
            description_hits.join(", ")
        ));
    }
    if profile.remote && workplace == "remote" {
        score += 5.0;
        reasons.push("remote preference".into());
    }
    if reasons.is_empty() {
        reasons.push("no profile keyword match".into());
    }
    Some((score.clamp(0.0, 100.0), reasons))
}

fn exclusions(profile: &Profile) -> Result<Regex> {
    Ok(regex::RegexBuilder::new(profile.prefs["exclude_titles"].as_str().unwrap_or(r"\b(director|vp|vice president|sales|account executive|recruiter|sales development|head of)\b")).case_insensitive(true).build()?)
}

fn evaluate(
    profile: &Profile,
    keywords: &[String],
    exclude: &Regex,
    title: &str,
    clean: &str,
    workplace: &str,
) -> (&'static str, Option<f64>, Vec<String>, Option<&'static str>) {
    let reason = if exclude.is_match(title) {
        Some("title_blacklisted")
    } else if profile.sponsor && VISA.is_match(&clean) {
        Some("visa_sponsorship_unavailable")
    } else if profile.remote && workplace == "onsite" {
        Some("onsite_conflict_with_remote_only")
    } else {
        None
    };
    let (score, reasons) = if reason.is_some() {
        (None, Vec::new())
    } else {
        match score_job(keywords, title, clean, workplace, profile) {
            Some((score, reasons)) => (Some(score), reasons),
            None => (None, Vec::new()),
        }
    };
    let status = if reason.is_some() {
        "filtered_out"
    } else if score.is_some() {
        "scored"
    } else {
        "discovered"
    };

    (status, score, reasons, reason)
}

// Called inside the profile transaction. Keep explicit decisions and worker-owned matches.
pub fn rescore(db: &Connection) -> Result<usize> {
    let profile = Profile::load(db)?;
    let keywords = candidate_keywords(db, &profile);
    let exclude = exclusions(&profile)?;
    let mut read = db.prepare(
        "SELECT id,title,description_clean,workplace_type,status FROM jobs NOT INDEXED
 WHERE status IN ('discovered','filtered_out','scored','ready_to_apply','skipped','archived')
 AND json_valid(metadata) AND json_type(metadata,'$.filter_reason') IS NOT NULL
 AND json_type(metadata,'$.parsed') IS NULL AND json_type(metadata,'$.semantic_fingerprint') IS NULL
 ORDER BY rowid",
    )?;
    let mut write=db.prepare("UPDATE jobs SET status=?, match_score=?, match_reasons=?, metadata=json_set(metadata,'$.filter_reason',?) WHERE id=?")?;
    let mut rows = read.query([])?;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let get = |i: usize| row.get::<_, String>(i);
        let old = get(4)?;
        let (status, score, reasons, reason) =
            evaluate(&profile, &keywords, &exclude, &get(1)?, &get(2)?, &get(3)?);
        let status = if matches!(old.as_str(), "ready_to_apply" | "skipped" | "archived") {
            old.as_str()
        } else {
            status
        };
        count += write.execute(params![
            status,
            score,
            serde_json::to_string(&reasons)?,
            reason,
            get(0)?
        ])?;
    }
    Ok(count)
}

fn ingest(
    db: &mut Connection,
    company: &str,
    p: &str,
    data: &Value,
    profile: &Profile,
) -> Result<usize> {
    let rows = if p == "lever" { data } else { &data["jobs"] }
        .as_array()
        .context("Unexpected board format")?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let saved = Profile::load(&tx)?;
    let profile = if saved.id.is_empty() { profile } else { &saved };
    let exclude = exclusions(profile)?;
    let keywords = candidate_keywords(&tx, profile);
    let mut count = 0;
    for j in rows {
        if j["isListed"] == false {
            continue;
        }
        let (title, url, loc, desc) = match p {
            "lever" => (
                &j["text"],
                &j["hostedUrl"],
                &j["categories"]["location"],
                &j["descriptionPlain"],
            ),
            "ashby" => (
                &j["title"],
                &j["jobUrl"],
                &j["location"],
                &j["descriptionPlain"],
            ),
            _ => (
                &j["title"],
                &j["absolute_url"],
                &j["location"]["name"],
                &j["content"],
            ),
        };
        let title = title.as_str().unwrap_or("").trim();
        let url = url.as_str().unwrap_or("");
        let Ok(key) = canonical(url) else { continue };
        if title.is_empty() {
            continue;
        }
        let location = loc.as_str().unwrap_or("Unknown");
        let mode = format!(
            "{} {} {}",
            location, j["workplaceType"], j["workplace_type"]
        )
        .to_lowercase();
        let workplace = if mode.contains("hybrid") {
            "hybrid"
        } else if j["isRemote"] == true || mode.contains("remote") {
            "remote"
        } else if location == "Unknown" {
            "unknown"
        } else {
            "onsite"
        };
        let raw = desc.as_str().unwrap_or("");
        let clean = if p == "greenhouse" {
            TAGS.replace_all(&html_escape::decode_html_entities(raw), " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            raw.to_string()
        };
        let (status, score, reasons, reason) =
            evaluate(profile, &keywords, &exclude, title, &clean, workplace);
        let fp = format!("{:x}", Sha256::digest(key.to_lowercase().as_bytes()));
        let source_id = j
            .get("id")
            .map(|v| v.to_string().trim_matches('"').to_owned());
        let posted = j["updated_at"].as_str().or(j["publishedAt"].as_str());
        let reasons_json = serde_json::to_string(&reasons)?;
        count+=tx.execute("INSERT INTO jobs(id,fingerprint,source,source_job_id,source_url,canonical_url,title,company,location,workplace_type,skills_required,description_raw,description_clean,application_type,ats_provider,application_url,status,match_score,match_reasons,metadata,date_posted)
 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'[]',?11,?12,'ats_direct',?3,?5,?13,?14,?15,?16,coalesce(datetime(?17),datetime(?18/1000,'unixepoch'))) ON CONFLICT(fingerprint) DO NOTHING",
 params![Uuid::new_v4().to_string(),fp,p,source_id,url,key,title,company,location,workplace,raw,clean,status,score,reasons_json,json!({"filter_reason":reason}).to_string(),posted,j["createdAt"].as_i64()])?;
    }
    tx.commit()?;
    Ok(count)
}

pub fn update_board(db: &mut Connection, f: &Form) -> Result<()> {
    let tx = db.transaction()?;
    let name = val(f, "company").trim();
    ensure!(!name.is_empty() && name.len() <= 120, "Enter a company");
    let same = |b: &Value| {
        b["company"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    };
    let existing = registry(&tx)?.into_iter().find(same);
    let mut item = existing.unwrap_or_else(|| json!({"company": name, "providers": []}));
    let p = val(f, "provider");
    if !p.is_empty() {
        let token = val(f, "token").trim();
        ensure!(
            PROVIDERS.contains(&p) && valid_token(token),
            "Invalid provider or board token"
        );
        item[token_key(p)] = json!(token);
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

// Reserve the daily slot before I/O, including empty boards and timeouts.
fn reserve(db: &Connection, name: &str, limit: i64) -> Result<bool> {
    Ok(db.execute("INSERT INTO native_visits(day,company) SELECT date('now','localtime'),? WHERE (SELECT count(*) FROM native_visits WHERE day=date('now','localtime'))<? ON CONFLICT DO NOTHING",params![name,limit])?==1)
}
pub fn sweep(path: &Path, limit: i64) -> Result<String> {
    let mut db = store::open(path)?;
    let profile = Profile::load(&db)?;
    let c = Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut list = registry(&db)?;
    let mut last = std::collections::HashMap::new();
    let mut stmt =
        db.prepare("SELECT lower(company),max(day) FROM native_visits GROUP BY lower(company)")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (k, v) = row?;
        last.insert(k, v);
    }
    drop(stmt);
    list.sort_by_key(|v| {
        last.get(&v["company"].as_str().unwrap_or("").to_lowercase())
            .cloned()
    });
    let (mut total, mut visited, mut errors) = (0, 0, 0);
    let mut latest = String::new();
    for board in list {
        if crate::partner::worker_crawls() {
            break;
        }
        if board["enabled"] == false {
            continue;
        }
        let name = board["company"].as_str().context("Invalid registry")?;
        if !reserve(&db, name, limit)? {
            continue;
        }
        visited += 1;
        for p in PROVIDERS {
            if !board["providers"]
                .as_array()
                .is_some_and(|v| v.iter().any(|s| s == p))
            {
                continue;
            }
            let token = board[token_key(p)].as_str().unwrap_or(name);
            match fetch(&c, p, token).and_then(|data| ingest(&mut db, name, p, &data, &profile)) {
                Ok(n) => total += n,
                Err(e) => {
                    errors += 1;
                    latest = format!("{name} ({p}) • {e}");
                }
            }
        }
    }
    let summary = format!("{visited} companies • {total} new jobs • {errors} errors  {latest}");
    if visited > 0 {
        db.execute("INSERT INTO audit_logs(id,entity_type,event_type,severity,message,details) VALUES(?,'discovery','sweep',?,?,?)",params![Uuid::new_v4().to_string(),if errors>0{"WARNING"}else{"INFO"},summary,json!({"visited":visited,"new_jobs":total,"errors":errors}).to_string()])?;
    }
    Ok(summary)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Connection {
        store::open(Path::new(":memory:")).unwrap()
    }
    #[test]
    fn refreshing_keywords_preserves_manual_actions_and_worker_scores() -> Result<()> {
        let mut db = db();
        let data = json!({"jobs":[
            {"title":"Rust Engineer","location":{"name":"London"},"absolute_url":"https://example.org/1"},
            {"title":"SQL Engineer","absolute_url":"https://example.org/2"},
            {"title":"Python Engineer","absolute_url":"https://example.org/3"}
        ]});
        ingest(&mut db, "Acme", "greenhouse", &data, &Profile::default())?;
        db.execute(
            "UPDATE jobs SET status='ready_to_apply' WHERE title='SQL Engineer'",
            [],
        )?;
        db.execute("UPDATE jobs SET status='scored', match_score=97, metadata=json_set(metadata,'$.parsed',1) WHERE title='Python Engineer'",[])?;
        let mut p = Profile::default();
        p.fields = [
            "A", "a@b.co", "123", "London", "London", "UK", "Permit", "", "", "", "Rust SQL",
        ]
        .map(String::from);
        p.save(&db)?;
        assert_eq!(rescore(&db)?, 2);
        let read = |title: &str| {
            db.query_row(
                "SELECT status,match_score FROM jobs WHERE title=?",
                [title],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?)),
            )
        };
        assert_eq!(read("Rust Engineer")?, ("scored".into(), Some(25.0)));
        assert_eq!(read("SQL Engineer")?, ("ready_to_apply".into(), Some(25.0)));
        assert_eq!(read("Python Engineer")?, ("scored".into(), Some(97.0)));
        p.remote = true;
        p.fields[10].clear();
        p.save(&db)?;
        rescore(&db)?;
        assert_eq!(read("Rust Engineer")?, ("filtered_out".into(), None));
        assert_eq!(read("SQL Engineer")?, ("ready_to_apply".into(), None));
        Ok(())
    }
    #[test]
    fn cap_counts_empty_and_failed_requests() -> Result<()> {
        let db = db();
        assert!(reserve(&db, "Acme", 2)?);
        assert!(!reserve(&db, "ACME", 2)?);
        assert!(reserve(&db, "XYZ", 2)?);
        assert!(!reserve(&db, "Other", 2)?);
        Ok(())
    }
    #[test]
    fn discovery_review_and_export() -> Result<()> {
        let mut db = db();
        let data = json!({"jobs":[{"title":"Rust engineer","absolute_url":"https://example.org/job/1?utm_source=ad","location":{"name":"Remote"},"content":"&lt;b&gt;Build&lt;/b&gt; systems"},{"title":"Sales Director","absolute_url":"https://example.org/job/2"}]});
        let profile = Profile::default();
        assert_eq!(ingest(&mut db, "=Acme", "greenhouse", &data, &profile)?, 2);
        assert_eq!(ingest(&mut db, "=Acme", "greenhouse", &data, &profile)?, 0);
        let f = store::Filter {
            remote: true,
            search: "rust".into(),
            ..Default::default()
        };
        let jobs = store::jobs(&db, &f)?;
        assert_eq!(jobs.len(), 1);
        let j = &jobs[0];
        assert_eq!(j.status, "discovered");
        assert_eq!(
            db.query_row(
                "SELECT description_clean FROM jobs WHERE id=?",
                [&j.id],
                |r| r.get::<_, String>(0)
            )?,
            "Build systems"
        );
        store::action(&mut db, &j.id, &j.status, "ready_to_apply")?;
        assert!(store::action(&mut db, &j.id, &j.status, "skipped").is_err());
        db.execute("INSERT INTO applications(id,job_id,platform,submission_mode,status) VALUES('1',?,'greenhouse','ASSISTED_REVIEW','SUBMITTED')",[&j.id])?;
        assert!(store::action(&mut db, &j.id, "ready_to_apply", "archived").is_err());
        let second = store::jobs(
            &db,
            &store::Filter {
                status: "filtered_out".into(),
                ..Default::default()
            },
        )?
        .remove(0);
        store::action(&mut db, &second.id, "filtered_out", "ready_to_apply")?;
        store::action(&mut db, &second.id, "ready_to_apply", "applied")?;
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM applications WHERE submission_mode='MANUAL'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        assert!(store::action(&mut db, &second.id, "applied", "archived").is_err());
        let file = std::env::temp_dir().join(Uuid::new_v4().to_string());
        store::export(&db, &file)?;
        assert!(std::fs::read_to_string(&file)?.contains("'=Acme"));
        std::fs::remove_file(file)?;
        Ok(())
    }
    #[test]
    fn native_scoring_and_filtering() -> Result<()> {
        let mut db = db();
        let mut profile = Profile::default();
        profile.fields[10] = "Backend engineer working with Rust, Python and PostgreSQL.".into();
        profile.prefs = json!({"target_roles": ["platform engineer"], "remote_only": false});
        let data = json!({"jobs":[
            {"title":"Rust Platform Engineer","absolute_url":"https://example.org/job/rust","location":{"name":"Remote"},"content":"Build Python APIs and PostgreSQL pipelines."},
            {"title":"Marketing Manager","absolute_url":"https://example.org/job/marketing","location":{"name":"Remote"},"content":"Own campaigns and brand strategy."}
        ]});
        assert_eq!(ingest(&mut db, "Acme", "greenhouse", &data, &profile)?, 2);
        let scored: (String, Option<f64>, String, String) = db.query_row(
            "SELECT status,match_score,match_reasons,metadata FROM jobs WHERE title='Rust Platform Engineer'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        assert_eq!(scored.0, "scored");
        let score = scored.1.expect("score present");
        assert!((45.0..=100.0).contains(&score), "unexpected score {score}");
        let reasons: Vec<String> = serde_json::from_str(&scored.2)?;
        assert!(reasons.iter().any(|r| r.contains("rust")));
        assert!(reasons.iter().any(|r| r.contains("python")));
        let low: Option<f64> = db.query_row(
            "SELECT match_score FROM jobs WHERE title='Marketing Manager'",
            [],
            |r| r.get(0),
        )?;
        assert!(low.is_some_and(|v| v < score));
        Ok(())
    }
    #[test]
    fn boards_and_legacy_settings() -> Result<()> {
        let mut db = db();
        let n = registry(&db)?.len();
        assert_eq!(n, 115);
        store::put(
            &db,
            "company_sources",
            &json!([{"company":"acorns","enabled":false},{"company":"Test","providers":["lever"],"lever":"test-board"}]),
        )?;
        let list = registry(&db)?;
        assert_eq!(list.len(), n + 1);
        assert_eq!(list[0]["ashby"], "acorns");
        assert_eq!(list[0]["enabled"], false);
        let ashby: Value = serde_json::from_str(include_str!("assets/amplitude_board.json"))?;
        assert!(ingest(&mut db, "Amplitude", "ashby", &ashby, &Profile::default())? > 0);
        let lever = json!([{"text":"Dev","hostedUrl":"https://jobs.lever.co/example/123","categories":{"location":"Paris"},"createdAt":1600000000000_i64}]);
        assert_eq!(
            ingest(&mut db, "Test", "lever", &lever, &Profile::default())?,
            1
        );
        assert_eq!(
            canonical("https://EXAMPLE.com/job/?ref=123&id=456#text")?,
            "https://example.com/job?id=456"
        );
        assert!(canonical("file:///example").is_err());
        Ok(())
    }
}
