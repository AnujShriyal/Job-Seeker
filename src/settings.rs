use crate::store;
use crate::Form;
use anyhow::{ensure, Result};
use rusqlite::Connection;
use serde_json::{json, Value};

pub fn load(db: &Connection) -> Result<Value> {
    let mut v = store::setting(db, "system_settings", json!({}))?;
    ensure!(v.is_object(), "Invalid system settings");
    let defaults = json!({
        "native_schedule": false,
        "crawl_interval_minutes": 5,
        "crawl_max_companies_per_day": 50,
        "daily_caps": {"linkedin": 25, "ats": 40, "global": 20},
        "mode": "assisted",
        "company_cooldown_days": 14,
        "working_hours": {"start": "08:30", "end": "18:30", "days": [0, 1, 2, 3, 4]},
        "autonomous_opt_in": false,
        "linkedin_opt_in": false,
        "llm": {
            "provider": "openai",
            "model": "gpt-4o-mini",
            "model_strong": "gpt-4o",
            "monthly_budget_usd": 30.0,
            "spend_this_month_usd": 0.0
        },
        "inter_application_cooldown_min": [3, 8]
    });
    for (key, value) in defaults.as_object().unwrap() {
        if v[key].is_null() {
            v[key] = value.clone();
        }
    }
    Ok(v)
}

pub fn save(db: &mut Connection, f: &Form) -> Result<()> {
    let tx = db.transaction()?;
    let mut s = load(&tx)?;
    for (key, max) in [
        ("crawl_interval_minutes", 1440),
        ("crawl_max_companies_per_day", 500),
        ("company_cooldown_days", 365),
    ] {
        let n = crate::val(f, key).parse::<i64>()?;
        ensure!((1..=max).contains(&n), "Invalid {key}");
        s[key] = json!(n);
    }
    s["native_schedule"] = json!(f.contains_key("native_schedule"));
    ensure!(
        s["daily_caps"].is_object() && s["working_hours"].is_object(),
        "Invalid application settings"
    );
    for key in ["global", "ats", "linkedin"] {
        let n = crate::val(f, key).parse::<i64>()?;
        ensure!((0..=500).contains(&n), "Invalid daily limit");
        s["daily_caps"][key] = json!(n);
    }
    let time_pattern = regex::Regex::new(r"^([01][0-9]|2[0-3]):[0-5][0-9]$")?;
    for key in ["start", "end"] {
        let t = crate::val(f, key);
        ensure!(time_pattern.is_match(t), "Invalid time");
        s["working_hours"][key] = json!(t);
    }
    ensure!(
        crate::val(f, "start") < crate::val(f, "end"),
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
