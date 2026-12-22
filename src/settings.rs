use crate::store;
use crate::Form;
use anyhow::{ensure, Result};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

fn merge_defaults(target: &mut Map<String, Value>, defaults: &Map<String, Value>) {
    for (key, default) in defaults {
        match target.get_mut(key) {
            Some(Value::Object(inner)) if default.is_object() => {
                if let Some(default_map) = default.as_object() {
                    merge_defaults(inner, default_map);
                }
            }
            Some(Value::Null) | None => {
                target.insert(key.clone(), default.clone());
            }
            Some(existing) if default.is_object() && !existing.is_object() => {
                target.insert(key.clone(), default.clone());
            }
            _ => {}
        }
    }
}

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
            "spend_this_month_usd": 0.0,
            "spend_month": ""
        },
        "inter_application_cooldown_min": [3, 8]
    });
    if let (Some(map), Some(default_map)) = (v.as_object_mut(), defaults.as_object()) {
        merge_defaults(map, default_map);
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

    // Submission mode and risk-lane opt-ins.
    let requested_mode = crate::val(f, "mode").trim().to_ascii_lowercase();
    let mut mode = if requested_mode.is_empty() {
        s["mode"].as_str().unwrap_or("assisted").to_string()
    } else {
        requested_mode
    };
    ensure!(
        mode == "assisted" || mode == "autonomous",
        "Invalid submission mode"
    );
    let autonomous_on = f.contains_key("autonomous_opt_in");
    let linkedin_on = f.contains_key("linkedin_opt_in");
    if linkedin_on && s["linkedin_opt_in"] != true {
        ensure!(
            crate::val(f, "linkedin_acknowledgment").trim() == "I UNDERSTAND THE RISK",
            "Type I UNDERSTAND THE RISK to enable the LinkedIn lane"
        );
    }
    if !autonomous_on {
        mode = "assisted".into();
    }
    s["mode"] = json!(mode);
    s["autonomous_opt_in"] = json!(autonomous_on);
    s["linkedin_opt_in"] = json!(linkedin_on);

    // Optional LLM provider/model/budget configuration.
    if [
        "llm_provider",
        "llm_model",
        "llm_model_strong",
        "llm_monthly_budget_usd",
    ]
    .iter()
    .any(|key| f.contains_key(*key))
    {
        ensure!(s["llm"].is_object(), "Invalid LLM settings");
        let provider = crate::val(f, "llm_provider").trim().to_ascii_lowercase();
        let model = crate::val(f, "llm_model").trim().to_string();
        let model_strong = crate::val(f, "llm_model_strong").trim().to_string();
        let provider_ok = !provider.is_empty()
            && provider.len() <= 40
            && provider
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ensure!(provider_ok, "Invalid LLM provider");
        for value in [&model, &model_strong] {
            ensure!(
                !value.is_empty() && value.len() <= 120 && !value.chars().any(|c| c.is_control()),
                "Invalid LLM model"
            );
        }
        let budget: f64 = crate::val(f, "llm_monthly_budget_usd")
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid monthly LLM budget"))?;
        ensure!(
            budget.is_finite() && (0.0..=10_000.0).contains(&budget),
            "Invalid monthly LLM budget"
        );
        s["llm"]["provider"] = json!(provider);
        s["llm"]["model"] = json!(model);
        s["llm"]["model_strong"] = json!(model_strong);
        s["llm"]["monthly_budget_usd"] = json!(budget);
    }

    store::put(&tx, "system_settings", &s)?;
    tx.commit()?;
    Ok(())
}
