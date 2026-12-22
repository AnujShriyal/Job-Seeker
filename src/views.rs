use crate::store::{self, Profile};
use crate::{discovery, partner, records, settings, ui, val, Form};
use anyhow::{bail, Result};
use maud::{html, Markup};
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

// ---------------------------------------------------------------------------
// Small form helpers
// ---------------------------------------------------------------------------

fn check(key: &str, label: &str, on: bool) -> Markup {
    html! {
        label.check {
            input type="checkbox" name=(key) checked[on];
            span{(label)}
        }
    }
}

fn hidden(key: &str, value: &str) -> Markup {
    html! { input type="hidden" name=(key) value=(value); }
}

fn action_button(action: &str, label: &str, id: &str, class: &str) -> Markup {
    html! { button type="button" class=(class) data-action=(action) data-id=(id){(label)} }
}

fn worker_button(op: &str, label: &str, id: &str, class: &str) -> Markup {
    let confirm = match op {
        "approve" => Some("Submit this application through the connected worker?"),
        "start" => Some("Start assisted form filling in the connected browser?"),
        "abort" => Some("Abort this application?"),
        _ => None,
    };
    html! {
        button type="button" class=(class) data-action="partner" data-op=(op) data-id=(id) data-confirm=[confirm]{(label)}
    }
}

fn file_button(kind: &str, label: &str, id: &str, class: &str) -> Markup {
    html! { button type="button" class=(class) data-action="artifact" data-kind=(kind) data-id=(id){(label)} }
}

fn pager(n: i64, more: bool) -> Markup {
    html! {
        div.pager {
            button.btn.btn-outline.btn-sm type="button" data-page=(n - 1) disabled[n == 0] {
                (ui::icon("arrow-left", "icon icon-xs")) "Previous"
            }
            span.pager-label{"Page " (n + 1)}
            button.btn.btn-outline.btn-sm type="button" data-page=(n + 1) disabled[!more] {
                "Next" (ui::icon("arrow-right", "icon icon-xs"))
            }
        }
    }
}

fn count(db: &Connection, sql: &str) -> Result<i64> {
    Ok(db.query_row(sql, [], |r| r.get(0))?)
}

fn settings_int(value: &serde_json::Value, key: &str, default: i64) -> i64 {
    value[key].as_i64().unwrap_or(default)
}

// ---------------------------------------------------------------------------
// Application shell (sidebar, logo, palette)
// ---------------------------------------------------------------------------

pub fn screen(db: &Connection, path: &Path, name: &str, f: &Form) -> Result<Markup> {
    let profile = Profile::load(db)?;
    let name = if name == "home" {
        if profile.id.is_empty() {
            "onboarding"
        } else {
            "dashboard"
        }
    } else {
        name
    };
    let pending = count(
        db,
        "SELECT count(*) FROM applications WHERE status='PAUSED_FOR_REVIEW'",
    )?;
    let body = match name {
        "dashboard" => dashboard(db)?,
        "jobs" => jobs(db, f, false)?,
        "review" => review(db, f)?,
        "applications" => applications(db, f)?,
        "runs" => runs(db, f)?,
        "profile" => profile_view(db, &profile)?,
        "onboarding" => onboarding(&profile)?,
        "settings" => preferences(db, path)?,
        _ => bail!("Unknown page"),
    };
    Ok(html! {
        div.app-shell data-screen=(name) {
            div.aurora aria-hidden="true" {}
            div.grain aria-hidden="true" {}
            (sidebar(name, pending))
            main.main id="main" tabindex="-1" {
                (body)
            }
            (palette())
        }
    })
}

fn sidebar(active: &str, pending: i64) -> Markup {
    let nav_active = if active == "onboarding" {
        "profile"
    } else {
        active
    };
    let items = [
        ("dashboard", "Dashboard", "layout-dashboard"),
        ("jobs", "Inbox", "briefcase"),
        ("review", "Review", "clipboard-check"),
        ("runs", "Runs", "radar"),
        ("applications", "Applications", "history"),
        ("profile", "Profile", "user-round"),
    ];
    let worker = if partner::enabled() {
        "worker online"
    } else {
        "local workspace"
    };
    html! {
        aside.sidebar aria-label="Sidebar" {
            div.sidebar-head {
                (ui::brand())
            }
            div.sidebar-search-wrap {
                button.sidebar-search type="button" data-palette-open title="Search (Ctrl+K)" {
                    (ui::icon("search", "icon"))
                    span.sidebar-search-label{"Search…"}
                    kbd{"Ctrl K"}
                }
            }
            nav.sidebar-nav aria-label="Main" {
                @for (view, label, icon_name) in items {
                    button class=(format!("nav-item{}", if nav_active == view {" active"} else {""})) type="button" data-view=(view) title=(label) aria-current=[(nav_active == view).then_some("page")] {
                        (ui::icon(icon_name, "icon"))
                        span.nav-label{(label)}
                        @if view == "review" && pending > 0 {
                            span.nav-badge{(pending)}
                        }
                    }
                }
            }
            div.sidebar-footer {
                div.telemetry title="Local workspace activity" {
                    span.telemetry-dot {}
                    span.telemetry-label id="activity"{(worker)}
                }
                @if pending > 0 {
                    button.review-pill type="button" data-view="review" {
                        (pending) " to review"
                    }
                }
                button class=(format!("nav-item{}", if nav_active == "settings" {" active"} else {""})) type="button" data-view="settings" title="Settings" aria-current=[(nav_active == "settings").then_some("page")] {
                    (ui::icon("settings", "icon"))
                    span.nav-label{"Settings"}
                }
            }
        }
    }
}

fn palette() -> Markup {
    let navigate = [
        (
            "dashboard",
            "Dashboard",
            "overview & caps",
            "layout-dashboard",
        ),
        ("jobs", "Job Inbox", "triage discovered roles", "briefcase"),
        (
            "review",
            "Review Queue",
            "human-in-the-loop",
            "clipboard-check",
        ),
        ("runs", "Run Monitor", "stages & receipts", "radar"),
        ("applications", "Applications", "history & audit", "history"),
        ("profile", "Master Profile", "verified facts", "user-round"),
        ("settings", "Settings", "caps · modes · opt-ins", "settings"),
    ];
    html! {
        dialog.palette-dialog id="actions" aria-label="Command palette" {
            div.palette {
                div.palette-search {
                    (ui::icon("sparkles", "icon accent-icon"))
                    input id="palette-input" type="search" placeholder="Search jobs, jump to a screen, run an action…" aria-label="Quick actions" autocomplete="off";
                    kbd{"ESC"}
                }
                div.palette-list {
                    div.palette-group {
                        div.palette-group-title{"Navigate"}
                        @for (view, label, hint, icon_name) in navigate {
                            button.palette-item type="button" data-view=(view) {
                                (ui::icon(icon_name, "icon"))
                                span.palette-item-label{(label)}
                                span.palette-item-hint{(hint)}
                            }
                        }
                    }
                    div.palette-group {
                        div.palette-group-title{"Actions"}
                        button.palette-item type="button" data-action="discover" {
                            (ui::icon("refresh-cw", "icon"))
                            span.palette-item-label{"Trigger discovery sweep"}
                            span.palette-item-hint{"check company boards"}
                        }
                        @if partner::enabled() {
                            button.palette-item type="button" data-action="partner" data-op="launch" {
                                (ui::icon("monitor", "icon"))
                                span.palette-item-label{"Open automation browser"}
                                span.palette-item-hint{"worker launch"}
                            }
                        }
                        button.palette-item type="button" data-action="backup" {
                            (ui::icon("database", "icon"))
                            span.palette-item-label{"Create database backup"}
                            span.palette-item-hint{"save a local copy"}
                        }
                    }
                    div.palette-empty id="palette-empty" hidden{"Nothing matches that."}
                }
                div.palette-foot {
                    span{"JobSeeker"}
                    span{"↑↓ move · ↵ select"}
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Dashboard — "Command center"
// ---------------------------------------------------------------------------

fn sparkline(data: &[f64], width: f64, height: f64) -> Markup {
    let min = data.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = data.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(1.0);
    let step = width / (data.len().max(2) - 1) as f64;
    let mut line = String::new();
    let mut pts = Vec::new();
    for (i, d) in data.iter().enumerate() {
        let x = i as f64 * step;
        let y = height - 4.0 - ((d - min) / span) * (height - 10.0);
        pts.push((x, y));
        line.push_str(&format!(
            "{} {:.1},{:.1} ",
            if i == 0 { "M" } else { "L" },
            x,
            y
        ));
    }
    let area = format!("{line} L{width},{height} L0,{height} Z");
    html! {
        svg.sparkline width="200" height="46" viewBox="0 0 200 46" xmlns="http://www.w3.org/2000/svg" aria-hidden="true" {
            path.spark-area d=(area) {}
            path.spark-line d=(line) {}
        }
    }
}

fn status_tile(icon_name: &str, label: &str, value: &str, state: &str) -> Markup {
    html! {
        div.status-tile {
            span class=(format!("tile-icon tile-{state}")) { (ui::icon(icon_name, "icon")) }
            div.tile-copy {
                div.tile-label{(label)}
                div class=(format!("tile-value tile-text-{state}")){(value)}
            }
            span class=(format!("tile-dot dot-{state}")) {}
        }
    }
}

fn loop_row(label: &str, state: &str, running: bool) -> Markup {
    html! {
        div.loop-row {
            span.loop-label {
                span class=(format!("status-ping{}", if running {" is-running"} else {""})) {
                    span.status-ping-ring {}
                    span.status-ping-dot {}
                }
                (label)
            }
            span class=(format!("loop-state{}", if running {" running"} else {""})){(state)}
        }
    }
}

fn meter(label: &str, value: i64, max: i64, tone: &str) -> Markup {
    html! {
        div.meter {
            div.meter-head { span.meter-label{(label)} span.meter-value{(value)} }
            progress class=(format!("meter-bar {tone}")) max=(max.max(1)) value=(value) {}
        }
    }
}

fn cap_ring(used: i64, limit: i64, label: &str, tone: &str) -> Markup {
    let safe_limit = limit.max(0);
    let pct = if safe_limit > 0 {
        (used as f64 / safe_limit as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let r = 41.0_f64;
    let c = 2.0 * std::f64::consts::PI * r;
    let offset = c * (1.0 - pct);
    let tone_class = if pct >= 1.0 {
        "ring-neg"
    } else if pct >= 0.8 {
        "ring-warn"
    } else {
        tone
    };
    html! {
        div.cap-wrap {
            div.cap-ring {
                svg width="88" height="88" viewBox="0 0 88 88" xmlns="http://www.w3.org/2000/svg" aria-hidden="true" {
                    circle cx="44" cy="44" r=(format!("{r:.1}")) class="ring-track" stroke-width="6" fill="none" {}
                    circle cx="44" cy="44" r=(format!("{r:.1}")) class=(format!("ring-value {tone_class}")) stroke-width="6" stroke-linecap="round" fill="none" stroke-dasharray=(format!("{c:.1}")) stroke-dashoffset=(format!("{offset:.1}")) transform="rotate(-90 44 44)" {}
                }
                div.cap-center {
                    span.cap-pct{(format!("{:.0}%", pct * 100.0))}
                    span.cap-of{(format!("of {limit}"))}
                }
            }
            span.cap-label{(label)}
        }
    }
}

fn dashboard(db: &Connection) -> Result<Markup> {
    let jobs_total = count(db, "SELECT count(*) FROM jobs")?;
    let ready = count(
        db,
        "SELECT count(*) FROM jobs WHERE status='ready_to_apply'",
    )?;
    let submitted = count(
        db,
        "SELECT count(*) FROM applications WHERE status IN ('SUBMITTED','APPLIED')",
    )?;
    let paused = count(
        db,
        "SELECT count(*) FROM applications WHERE status='PAUSED_FOR_REVIEW'",
    )?;
    let tailored = count(db, "SELECT count(*) FROM tailored_resumes")?;
    let avg: f64 = db.query_row(
        "SELECT coalesce(avg(duration_seconds),0) FROM applications WHERE duration_seconds>0",
        [],
        |r| r.get(0),
    )?;
    let s = settings::load(db)?;
    let boards = discovery::registry(db)?;
    let enabled_boards = boards.iter().filter(|b| b["enabled"] != false).count();
    let interval = settings_int(&s, "crawl_interval_minutes", 5);
    let day_cap = settings_int(&s, "crawl_max_companies_per_day", 50);
    let scheduled = s["native_schedule"] == true;
    let cap_global = s["daily_caps"]["global"].as_i64().unwrap_or(0);
    let cap_ats = s["daily_caps"]["ats"].as_i64().unwrap_or(0);
    let cap_li = s["daily_caps"]["linkedin"].as_i64().unwrap_or(0);
    let used_li = count(
        db,
        "SELECT count(*) FROM applications WHERE date(started_at)=date('now','localtime') AND status NOT IN ('FAILED','CANCELLED','ABORTED','DISCARDED') AND lower(platform) LIKE '%linkedin%'",
    )?;
    let used_total = count(
        db,
        "SELECT count(*) FROM applications WHERE date(started_at)=date('now','localtime') AND status NOT IN ('FAILED','CANCELLED','ABORTED','DISCARDED')",
    )?;
    let used_ats = (used_total - used_li).max(0);
    let recent = store::jobs(
        db,
        &store::Filter {
            recent: true,
            ..Default::default()
        },
    )?;

    let latest: Option<(String, String, String, String, String)> = db
        .query_row(
            "SELECT a.id, a.status, a.platform, j.company, j.title
             FROM applications a JOIN jobs j ON j.id=a.job_id
             ORDER BY a.started_at DESC, a.rowid DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;

    let mut spark = Vec::with_capacity(12);
    {
        let mut stmt = db.prepare(
            "SELECT count(*) FROM jobs WHERE date(date_discovered)=date('now','localtime', ?1)",
        )?;
        for offset in (0..12).rev() {
            let modifier = format!("-{offset} days");
            let n: i64 = stmt.query_row([modifier], |r| r.get(0))?;
            spark.push(n as f64);
        }
    }
    let worker = partner::enabled();

    let header_actions = html! {
        button.btn.btn-primary.btn-lg type="button" data-view="jobs" {
            "Open inbox" (ui::icon("arrow-up-right", "icon icon-sm"))
        }
    };

    let stages = [
        "NAVIGATING",
        "FILLING",
        "UPLOADING",
        "ANSWERING",
        "REVIEW",
        "SUBMITTED",
    ];
    let active_stage = latest
        .as_ref()
        .and_then(|(_, status, _, _, _)| match status.as_str() {
            "QUEUED" | "NAVIGATING" | "STARTING" => Some((0usize, false)),
            "FILLING_FIELDS" | "FILLING" => Some((1, false)),
            "UPLOADING_RESUME" | "UPLOADING" => Some((2, false)),
            "ANSWERING_QA" | "ANSWERING" => Some((3, false)),
            "PAUSED_FOR_REVIEW" => Some((4, false)),
            "SUBMITTED" | "APPLIED" => Some((5, false)),
            "FAILED" | "CAPTCHA_BLOCKED" | "BLOCKED" => Some((5, true)),
            _ => None,
        });

    Ok(html! {
        div.page.dashboard {
            (ui::page_header(
                "Overview",
                "Command center",
                Some("Every subsystem in one glance — discovery, caps and the latest run. Nothing here submits without you."),
                header_actions,
            ))
            div.dashboard-stack {
                // Row A — local index + status grid
                div.dash-row.dash-row-a {
                    article.panel.panel-glass.spot.ring-conic.hero-index {
                        div.hero-glow aria-hidden="true" {}
                        (ui::section_title("Local index", Some(html! {
                            span.live-hint {
                                span class=(format!("live-dot{}", if worker {" live"} else {""})) {}
                                (if worker {"worker connected"} else {"local desktop"})
                            }
                        })))
                        div.index-number-row {
                            span.index-number.hero-num{(jobs_total)}
                            span.index-caption{"jobs discovered & de-duplicated"}
                        }
                        div.index-meta {
                            span { strong.tnum{(enabled_boards)} " companies" }
                            span { "sweep " strong.tnum{(interval) " min"} }
                            span { "cap " strong.tnum{(day_cap) "/day"} }
                        }
                        div.index-foot {
                            div.index-trend {
                                div.mini-label{"discovery trend"}
                                (sparkline(&spark, 200.0, 46.0))
                            }
                            div.index-core {
                                div.mini-label{"core"}
                                div.core-version.tnum{"v" (env!("CARGO_PKG_VERSION"))}
                                div.mini-faint{"Rust · Tauri 2"}
                            }
                        }
                    }
                    article.panel.status-panel {
                        div.status-grid {
                            (status_tile("activity", "Core", "healthy", "ok"))
                            (status_tile("database", "Database", "SQLite · WAL", "ok"))
                            (status_tile("bot", "Worker", if worker {"online"} else {"offline"}, if worker {"ok"} else {"off"}))
                            (status_tile("key-round", "Schedule", if scheduled {"automatic"} else {"manual"}, if scheduled {"ok"} else {"warn"}))
                        }
                    }
                }

                // Row B — caps + scheduler/funnel
                div.dash-row.dash-row-b {
                    article.panel.panel-glass.caps-panel {
                        (ui::section_title("Daily caps", Some(html! { span.mini-faint{"reset midnight"} })))
                        div.caps-grid {
                            div.cap-wrap {
                                (cap_ring(used_li, cap_li, "LinkedIn", "ring-accent"))
                            }
                            (cap_ring(used_ats, cap_ats, "Direct ATS", "ring-accent"))
                            (cap_ring(used_total, cap_global, "Global", "ring-pos"))
                        }
                        div.panel-footnote{"Hard limits, enforced locally — discovery and the worker stop when a lane is full."}
                    }
                    article.panel.panel-glass.funnel-panel {
                        (ui::section_title("Scheduler & funnel", Some(html! {
                            span.inline-hint {(ui::icon("repeat", "icon icon-xs")) " DB enforced"}
                        })))
                        div.loop-grid {
                            (loop_row("Crawl", if scheduled {"scheduled"} else {"manual"}, scheduled))
                            (loop_row("Match", if worker {"worker"} else {"offline"}, worker))
                            (loop_row("Apply", if worker {"assisted"} else {"manual"}, worker))
                        }
                        div.funnel-meters {
                            (meter("Discovered", jobs_total, jobs_total, "fill-accent"))
                            (meter("Shortlisted", ready, jobs_total, "fill-accent"))
                            (meter("Tailored", tailored, jobs_total, "fill-clay"))
                            (meter("Applied", submitted, jobs_total, "fill-pos"))
                        }
                        div.panel-footnote{"Counts come from the local workspace. " (format!("{avg:.0}")) "s average application duration."}
                    }
                }

                // Row C — live/latest run
                article.panel.panel-glass.live-panel {
                    (ui::section_title("Run monitor", Some(html! {
                        span.inline-hints {
                            (ui::chip(if partner::enabled() {"worker online"} else {"local tracking"}, if partner::enabled() {"pos"} else {"neutral"}))
                            @if paused > 0 { (ui::chip(&format!("{paused} waiting"), "accent")) }
                        }
                    })))
                    @if let Some((app_id, status, platform, company, title)) = latest {
                        div.run-headline {
                            span.run-headline-title {
                                (ui::avatar(&company, "sm"))
                                div {
                                    strong{(company) " · " (title)}
                                    small{(platform) " · " (status.replace('_', " "))}
                                }
                            }
                            div.run-headline-actions {
                                @if status == "PAUSED_FOR_REVIEW" {
                                    button.btn.btn-outline.btn-sm type="button" data-view="review"{"Review queue"}
                                }
                                button.btn.btn-outline.btn-sm type="button" data-view="runs" data-id=(app_id){"Open run"}
                            }
                        }
                        div.stepper {
                            @for (i, stage) in stages.iter().enumerate() {
                                @let done = active_stage.is_some_and(|(idx, failed)| failed && i >= idx || !failed && i <= idx);
                                @let current = active_stage.is_some_and(|(idx, _)| idx == i);
                                @let failed = active_stage.is_some_and(|(idx, fail)| fail && idx == i);
                                div class=(format!("step{}", if done {" done"} else {""})) {
                                    div class=(format!("step-node{}{}", if current {" current"} else {""}, if failed {" failed"} else {""})) {}
                                    span.step-caption{(stage)}
                                    @if i < stages.len() - 1 {
                                        span class=(format!("step-line{}", if active_stage.is_some_and(|(idx, fail)| !fail && i < idx) {" done"} else {""})) {}
                                    }
                                }
                            }
                        }
                    } @else {
                        div.live-empty {
                            span.icon-badge {(ui::icon("radar", "icon"))}
                            p{"No active run — discovery is ready and the automation browser is idle. Shortlist a role to begin."}
                            button.btn.btn-outline.btn-sm type="button" data-view="jobs"{"Find a role" (ui::icon("arrow-up-right", "icon icon-xs"))}
                        }
                    }
                }

                // Recently discovered (kept from the working desktop)
                article.panel.recent-panel {
                    (ui::section_title("Recently discovered", Some(html! {
                        button.link-btn type="button" data-view="jobs"{"View inbox" (ui::icon("arrow-right", "icon icon-xs"))}
                    })))
                    @if recent.is_empty() {
                        div.recent-empty {
                            p{"Your inbox is ready. Choose company boards in Settings, then run Discover jobs."}
                            button.btn.btn-outline.btn-sm type="button" data-view="settings"{"Choose boards"}
                        }
                    } @else {
                        div.recent-list {
                            @for j in recent.iter().take(6) {
                                button.recent-row type="button" data-view="jobs" data-id=(j.id) {
                                    (ui::avatar(&j.company, "sm"))
                                    div.recent-copy {
                                        strong{(j.title)}
                                        small{(j.company) " · " (j.location)}
                                    }
                                    (ui::score_chip(j.score, &j.status))
                                    (ui::icon("chevron-right", "icon icon-sm muted"))
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Jobs inbox and detail
// ---------------------------------------------------------------------------

fn jobs(db: &Connection, f: &Form, review: bool) -> Result<Markup> {
    let filter = store::Filter {
        search: val(f, "search").into(),
        status: if review {
            "ready_to_apply"
        } else {
            val(f, "status")
        }
        .into(),
        remote: f.contains_key("remote"),
        source: val(f, "source").into(),
        min: val(f, "min").parse::<i32>().unwrap_or(0).clamp(0, 100),
        recent: f.contains_key("recent"),
        page: page(f),
    };
    let rows = store::jobs(db, &filter)?;
    let id = val(f, "id");
    let total = count(db, "SELECT count(*) FROM jobs")?;

    let toolbar = html! {
        form.toolbar.filter-bar data-action="filter" {
            div.filter-search-wrap {
                (ui::icon("search", "icon icon-sm"))
                input.field.filter-search type="search" name="search" placeholder="Role, company or location" aria-label="Search jobs" value=(filter.search);
            }
            @if !review {
                select.field.filter-select name="status" aria-label="Job stage" {
                    option value=""{"All stages"}
                    @for s in ["discovered", "filtered_out", "scored", "ready_to_apply", "skipped", "archived", "applied", "tailoring", "applying"] {
                        option value=(s) selected[filter.status == s]{(s.replace('_', " "))}
                    }
                }
            }
            select.field.filter-select name="source" aria-label="Source" {
                option value=""{"All boards"}
                @for p in discovery::PROVIDERS {
                    option value=(p) selected[filter.source == p]{(p)}
                }
            }
            input.field.filter-min type="number" name="min" min="0" max="100" placeholder="Min score" aria-label="Minimum score" value=(if filter.min > 0 { filter.min.to_string() } else { String::new() });
            label.check.filter-check { input type="checkbox" name="remote" checked[filter.remote]; span{"Remote"} }
            label.check.filter-check { input type="checkbox" name="recent" checked[filter.recent]; span{"Newest first"} }
            button.btn.btn-primary.btn-sm type="submit"{(ui::icon("search", "icon icon-xs")) "Filter"}
        }
    };

    let header_actions = if review {
        html! {}
    } else {
        html! {
            div.jobs-header-actions {
                div.count-hero {
                    div.count-number.hero-num{(total)}
                    div.mini-label{"jobs discovered"}
                }
                button.btn.btn-primary.btn-lg type="button" data-action="discover" {
                    (ui::icon("refresh-cw", "icon icon-sm")) "Discover jobs"
                }
            }
        }
    };

    let list = html! {
        article.panel.jobs-panel {
            div.jobs-table-head {
                span{}
                span{"Role"}
                span{"Source"}
                span.right{"Salary"}
                span.right{"Score"}
                span.right{"Found"}
            }
            @if rows.is_empty() {
                div.empty-inline {
                    @if filter.search.is_empty() && filter.status.is_empty() && filter.source.is_empty() && filter.min == 0 && !filter.remote && !filter.recent {
                        div.empty-state.compact {
                            span.icon-badge{(ui::icon("inbox", "icon"))}
                            h3.display{"Inbox zero — for now"}
                            p{"The crawler sweeps company boards every few minutes. New matches land here with a score and a reason."}
                            button.btn.btn-primary.btn-sm type="button" data-view="settings"{"Choose boards"}
                        }
                    } @else {
                        p{"No matching jobs."}
                        button.btn.btn-ghost.btn-sm type="button" data-view=(if review {"review"} else {"jobs"}){"Clear filters"}
                    }
                }
            } @else {
                div.jobs-list {
                    @for job in rows.iter().take(25) {
                        button.job-row type="button" data-detail=(job.id) {
                            (ui::avatar(&job.company, "md"))
                            div.job-main {
                                div.job-title{(job.title)}
                                div.job-meta {
                                    span.job-company{(job.company)}
                                    span.meta-sep{"·"}
                                    span.job-loc {(ui::icon("map-pin", "icon icon-xs")) (job.location)}
                                    @if job.workplace != "unknown" && !job.workplace.is_empty() {
                                        span.meta-sep{"·"}
                                        span.capitalize{(job.workplace)}
                                    }
                                }
                            }
                            div.job-source { span.source-badge{(job.source)} }
                            div.job-salary {
                                @if let Some(salary) = job.salary.as_deref().filter(|s| !s.trim().is_empty()) {
                                    span.salary-text.mono title=(salary){(salary)}
                                } @else {
                                    span.faint{"—"}
                                }
                            }
                            div.job-score {(ui::score_chip(job.score, &job.status))}
                            div.job-found {
                                @if job.fresh { span.fresh-dot title="discovered < 24h ago" {} }
                                span.tnum{(ui::short_date(&job.date))}
                            }
                        }
                    }
                }
            }
            @if rows.len() > 25 {
                (pager(filter.page, true))
            }
        }
    };

    if review {
        return Ok(html! {
            div.review-jobs {
                (ui::section_title("Shortlisted jobs", Some(html! { span.mini-faint{(rows.len().min(25)) " shown"} })))
                (toolbar)
                @if !id.is_empty() { (detail(db, id)?) }
                (list)
            }
        });
    }

    let content = if !id.is_empty() {
        html! { (detail(db, id)?) }
    } else {
        html! { (toolbar) (list) }
    };

    Ok(html! {
        div.page.jobs-page {
            (ui::page_header(
                "Discovery",
                "Job inbox",
                Some("Use j and k to walk the list — open a row for the full brief, score and artifacts."),
                header_actions,
            ))
            (content)
        }
    })
}

fn page(f: &Form) -> i64 {
    val(f, "page")
        .parse::<i64>()
        .unwrap_or(0)
        .clamp(0, 1_000_000)
}

fn detail(db: &Connection, id: &str) -> Result<Markup> {
    let mut stmt = db.prepare(
        "SELECT title,company,location,workplace_type,status,description_clean,match_reasons,salary_info,match_score,source,date_discovered
         FROM jobs WHERE id=?",
    )?;
    let mut rows = stmt.query([id])?;
    let Some(r) = rows.next()? else {
        return Ok(html! { article.panel.detail-panel { p{"Job no longer available"} } });
    };
    let title: String = r.get(0)?;
    let company: String = r.get(1)?;
    let location: String = r.get(2)?;
    let workplace: String = r.get(3)?;
    let status: String = r.get(4)?;
    let description: String = r.get(5)?;
    let reasons: String = r.get(6)?;
    let salary: Option<String> = r.get(7)?;
    let score: Option<f64> = r.get(8)?;
    let source: String = r.get(9)?;
    let date: String = r.get(10)?;
    let artifact = db
        .query_row(
            "SELECT fact_check_status,cover_letter_text,cover_letter_pdf_path,resume_pdf_path
             FROM tailored_resumes WHERE job_id=? ORDER BY created_at DESC LIMIT 1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    drop(rows);

    let reasons_list: Vec<String> =
        serde_json::from_str::<Vec<String>>(&reasons).unwrap_or_default();

    let actions = html! {
        (action_button("open", "Open posting", id, "btn btn-outline btn-sm"))
        @if !matches!(status.as_str(), "applied" | "applying" | "tailoring") {
            @for (label, new) in [
                ("Shortlist", "ready_to_apply"),
                ("Skip", "skipped"),
                ("Archive", "archived"),
                ("Restore", "discovered"),
            ] {
                @if status != new {
                    button.btn.btn-outline.btn-sm type="button" data-action="job" data-id=(id) data-old=(status) data-new=(new){(label)}
                }
            }
            @if status == "ready_to_apply" {
                button.btn.btn-outline.btn-sm type="button" data-action="job" data-id=(id) data-old=(status) data-new="applied" data-confirm="Confirm that you already applied. This only changes local history." {
                    "Record manual application"
                }
            }
            @if partner::enabled() {
                (worker_button("tailor", "Tailor résumé", id, "btn btn-outline btn-sm"))
                @if status == "ready_to_apply" {
                    (worker_button("start", "Start assisted review", id, "btn btn-primary btn-sm"))
                }
            }
        }
    };

    Ok(html! {
        article.panel.detail-panel {
            div.detail-header {
                button.btn.btn-ghost.btn-sm.back-button type="button" data-detail="" {
                    (ui::icon("arrow-left", "icon icon-xs")) "Back to inbox"
                }
                div.detail-glow aria-hidden="true" {}
                div.detail-head-row {
                    div.detail-identity {
                        (ui::avatar(&company, "lg"))
                        div.detail-copy {
                            h1.detail-title.display{(title)}
                            div.detail-meta {
                                span.inline-hint {(ui::icon("briefcase", "icon icon-xs")) (company)}
                                span.meta-sep{"·"}
                                span.inline-hint {(ui::icon("map-pin", "icon icon-xs")) (location)}
                                @if workplace != "unknown" && !workplace.is_empty() {
                                    span.meta-sep{"·"}
                                    span.capitalize{(workplace)}
                                }
                                span.meta-sep{"·"}
                                span{"via " (source)}
                                @if !date.is_empty() {
                                    span.meta-sep{"·"}
                                    span{"found " (ui::short_date(&date))}
                                }
                            }
                        }
                    }
                    div.detail-score {
                        (ui::score_chip(score, &status))
                        (ui::chip(&status.replace('_', " "), ui::job_tone(&status)))
                        @if let Some(s) = salary.as_deref().filter(|s| !s.trim().is_empty()) {
                            span.salary-chip{(s)}
                        }
                    }
                }
                div.detail-tabs role="tablist" aria-label="Job sections" {
                    button.detail-tab.active type="button" role="tab" aria-selected="true" data-detail-tab="job" {
                        (ui::icon("file-text", "icon icon-xs")) "Job"
                    }
                    button.detail-tab type="button" role="tab" aria-selected="false" data-detail-tab="score" {
                        (ui::icon("gauge", "icon icon-xs")) "Score"
                    }
                    button.detail-tab type="button" role="tab" aria-selected="false" data-detail-tab="artifacts" {
                        (ui::icon("package", "icon icon-xs")) "Artifacts"
                    }
                }
            }
            div.detail-body {
                div.tab-panel data-tab-panel="job" {
                    div.detail-actions{(actions)}
                    @if !reasons_list.is_empty() {
                        div.reason-chips {
                            @for reason in &reasons_list {
                                (ui::chip(reason, "neutral"))
                            }
                        }
                    }
                    div.description-box {
                        pre.description{(description)}
                    }
                }
                div.tab-panel data-tab-panel="score" hidden {
                    @if let Some(score_value) = score {
                        div.score-overview {
                            div.score-big {
                                span.hero-num{(format!("{score_value:.0}"))}
                                span.score-outof{"/100"}
                            }
                            div.score-copy {
                                p{"Discovery-stage match score computed locally in Rust from your profile keywords and skills."}
                                small{"The optional Python worker can run full weighted matching with hard gates and component breakdowns."}
                            }
                        }
                    } @else {
                        div.empty-inline {
                            span.icon-badge{(ui::icon("gauge", "icon"))}
                            p{"Not scored yet — add skills or a profile summary, then run discovery again, or connect the Python worker for full matching."}
                        }
                    }
                    @if !reasons_list.is_empty() {
                        div.reason-panel {
                            (ui::section_title("Match reasons", None))
                            ul.reason-list {
                                @for reason in &reasons_list { li{(reason)} }
                            }
                        }
                    }
                }
                div.tab-panel data-tab-panel="artifacts" hidden {
                    @if let Some((fact, letter, pdf, resume_pdf)) = artifact {
                        div.artifact-row {
                            div.artifact-copy {
                                strong{"Tailored résumé"}
                                small{"Fact check · " (fact)}
                            }
                            div.artifact-actions {
                                (file_button("resume", "View résumé", id, "btn btn-outline.btn-sm"))
                                (ui::chip("PDF", "neutral"))
                            }
                        }
                        @if pdf.is_some() {
                            div.artifact-row {
                                div.artifact-copy {
                                    strong{"Cover letter"}
                                    small{"Generated for this role"}
                                }
                                (file_button("letter", "View letter", id, "btn btn-outline.btn-sm"))
                            }
                        }
                        @let _ = resume_pdf;
                        details.cover-letter {
                            summary{"Cover letter text"}
                            pre{(letter)}
                        }
                    } @else {
                        div.artifact-empty {
                            span.icon-badge{(ui::icon("package", "icon"))}
                            div {
                                strong{"No tailored artifacts yet"}
                                p{"Approve or tailor this job with the worker to generate a résumé and cover letter."}
                            }
                        }
                    }
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Review queue
// ---------------------------------------------------------------------------

fn review(db: &Connection, f: &Form) -> Result<Markup> {
    let pending = count(
        db,
        "SELECT count(*) FROM applications WHERE status='PAUSED_FOR_REVIEW'",
    )?;
    let n = val(f, "paused")
        .parse::<i64>()
        .unwrap_or(0)
        .clamp(0, 1_000_000);
    let rows = application_rows(db, "PAUSED_FOR_REVIEW", 26, n * 25)?;
    let actions = html! {
        div.count-hero {
            div.count-number.accent.hero-num{(pending)}
            div.mini-label{"waiting"}
        }
    };
    let mut cards: Vec<Markup> = Vec::new();
    for r in rows.iter().take(25) {
        let log = events(db, &r.id)?;
        cards.push(html! {
            article.panel.panel-glass.spot.review-card data-status=(r.status) {
                div.review-top {
                    (ui::avatar(&r.company, "lg"))
                    div.review-main {
                        div.review-company-row {
                            span.review-company{(r.company)}
                            (ui::chip(&r.platform, "neutral"))
                            @if !r.submission_mode.is_empty() { (ui::chip(&r.submission_mode.replace('_', " "), "neutral")) }
                        }
                        div.review-role{(r.title)}
                        div.review-meta {
                            (ui::chip_with_dot("waiting", "accent"))
                            span.inline-hint {(ui::icon("clock", "icon icon-xs")) (ui::duration(r.duration_seconds))}
                            span{"started " (ui::short_datetime(&r.started))}
                        }
                    }
                }
                @if !r.failure_reason.is_empty() {
                    div.alert.alert-neg {(ui::icon("alert-triangle", "icon icon-sm")) (r.failure_reason)}
                }
                @if !log.is_empty() {
                    div.review-log {
                        div.timeline {
                            @for (i, (time, stage, message, severity)) in log.iter().enumerate() {
                                div.timeline-item {
                                    @if i < log.len() - 1 { span.timeline-line {} }
                                    span class=(format!("timeline-dot {}", if severity == "ERROR" {"error"} else if severity == "WARN" {"warn"} else {""})) {}
                                    div.timeline-copy {
                                        div.timeline-meta {
                                            span.timeline-time.mono{(ui::clock_time(time))}
                                            span.timeline-type.mono{(stage)}
                                        }
                                        div.timeline-message{(message)}
                                    }
                                }
                            }
                        }
                    }
                }
                div.review-actions {
                    @if partner::enabled() {
                        (worker_button("approve", "Approve and submit", &r.id, "btn btn-primary btn-sm"))
                        (worker_button("abort", "Discard", &r.id, "btn btn-danger btn-sm"))
                    } @else {
                        small.faint{"Connect the application worker to approve or abort."}
                    }
                    button.btn.btn-outline.btn-sm type="button" data-view="runs" data-id=(r.id) {
                        "Open run" (ui::icon("arrow-right", "icon icon-xs"))
                    }
                }
            }
        });
    }

    Ok(html! {
        div.page.page-narrow.review-page {
            (ui::page_header(
                "Human in the loop",
                "Review queue",
                Some("Nothing submits without you. Runs that paused mid-form wait here — every answer and its provenance attached."),
                actions,
            ))
            @if pending == 0 {
                div.empty-state {
                    span.icon-badge{(ui::icon("shield-check", "icon"))}
                    h3.display{"Nothing waiting — the queue is clean"}
                    p{"When the applier pauses mid-run for your sign-off, the card appears here with every answer and its provenance."}
                }
            } @else {
                div.review-list {
                    @for card in cards { (card) }
                }
                @if n > 0 || rows.len() > 25 {
                    div.pager-row {
                        @if n > 0 {
                            button.btn.btn-outline.btn-sm type="button" data-paused=(n - 1){"Previous reviews"}
                        }
                        @if rows.len() > 25 {
                            button.btn.btn-outline.btn-sm type="button" data-paused=(n + 1){"More reviews"}
                        }
                    }
                }
            }
            (jobs(db, f, true)?)
        }
    })
}

// ---------------------------------------------------------------------------
// Applications ledger & run monitor
// ---------------------------------------------------------------------------

struct AppRow {
    id: String,
    title: String,
    company: String,
    status: String,
    started: String,
    platform: String,
    submission_mode: String,
    duration_seconds: i64,
    completed: String,
    receipt: String,
    failure_reason: String,
    failure_stage: String,
    screenshot: Option<String>,
    job_id: String,
}

fn application_rows(db: &Connection, status: &str, limit: i64, offset: i64) -> Result<Vec<AppRow>> {
    let mut stmt = db.prepare(
        "SELECT a.id, j.title, j.company, a.status, coalesce(a.started_at,''), a.platform,
                coalesce(a.submission_mode,''), coalesce(a.duration_seconds,0), coalesce(a.completed_at,''),
                coalesce(a.confirmation_receipt,''), coalesce(a.failure_reason,''), coalesce(a.failure_stage,''),
                a.screenshot_path, j.id
         FROM applications a JOIN jobs j ON j.id=a.job_id
         WHERE (?1='' OR a.status=?1)
         ORDER BY a.started_at DESC, a.rowid DESC LIMIT ?2 OFFSET ?3",
    )?;
    let rows = stmt.query_map(rusqlite::params![status, limit, offset], |r| {
        Ok(AppRow {
            id: r.get(0)?,
            title: r.get(1)?,
            company: r.get(2)?,
            status: r.get(3)?,
            started: r.get(4)?,
            platform: r.get(5)?,
            submission_mode: r.get(6)?,
            duration_seconds: r.get(7)?,
            completed: r.get(8)?,
            receipt: r.get(9)?,
            failure_reason: r.get(10)?,
            failure_stage: r.get(11)?,
            screenshot: r.get(12)?,
            job_id: r.get(13)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn application_by_id(db: &Connection, id: &str) -> Result<Option<AppRow>> {
    Ok(db
        .query_row(
            "SELECT a.id, j.title, j.company, a.status, coalesce(a.started_at,''), a.platform,
                    coalesce(a.submission_mode,''), coalesce(a.duration_seconds,0), coalesce(a.completed_at,''),
                    coalesce(a.confirmation_receipt,''), coalesce(a.failure_reason,''), coalesce(a.failure_stage,''),
                    a.screenshot_path, j.id
             FROM applications a JOIN jobs j ON j.id=a.job_id WHERE a.id=?",
            [id],
            |r| {
                Ok(AppRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    company: r.get(2)?,
                    status: r.get(3)?,
                    started: r.get(4)?,
                    platform: r.get(5)?,
                    submission_mode: r.get(6)?,
                    duration_seconds: r.get(7)?,
                    completed: r.get(8)?,
                    receipt: r.get(9)?,
                    failure_reason: r.get(10)?,
                    failure_stage: r.get(11)?,
                    screenshot: r.get(12)?,
                    job_id: r.get(13)?,
                })
            },
        )
        .optional()?)
}

fn qa_answers(db: &Connection, id: &str) -> Result<Vec<(String, String, String, f64)>> {
    let mut q = db.prepare(
        "SELECT question_text,answer_value,resolution_tier,confidence_score
         FROM qa_answers_audit WHERE application_id=? ORDER BY timestamp",
    )?;
    let rows = q.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn events(db: &Connection, id: &str) -> Result<Vec<(String, String, String, String)>> {
    let mut q = db.prepare(
        "SELECT coalesce(timestamp,''), event_type, message, coalesce(severity,'INFO')
         FROM audit_logs WHERE entity_type='application' AND entity_id=? ORDER BY timestamp, rowid",
    )?;
    let rows = q.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn application_details(db: &Connection, r: &AppRow, allow_review_actions: bool) -> Result<Markup> {
    let answers = qa_answers(db, &r.id)?;
    let events = events(db, &r.id)?;
    let mut actions = html! {};
    if allow_review_actions && r.status == "PAUSED_FOR_REVIEW" {
        actions = html! {
            @if partner::enabled() {
                (worker_button("approve", "Approve and submit", &r.id, "btn btn-primary btn-sm"))
                (worker_button("abort", "Discard", &r.id, "btn btn-danger btn-sm"))
            } @else {
                small.faint{"Connect the application worker to approve or abort."}
            }
        };
    } else if r.status == "PAUSED_FOR_REVIEW" {
        actions = html! {
            @if partner::enabled() {
                (worker_button("approve", "Approve and submit", &r.id, "btn btn-primary btn-sm"))
                (worker_button("abort", "Abort", &r.id, "btn btn-danger btn-sm"))
            } @else {
                small.faint{"Connect the application worker to approve or abort."}
            }
        };
    }
    let failure_stage = if r.failure_stage.is_empty() {
        "unknown stage".to_string()
    } else {
        r.failure_stage.replace('_', " ")
    };
    Ok(html! {
        div.ledger-detail {
            @if !r.failure_reason.is_empty() || !r.failure_stage.is_empty() {
                div.alert.alert-neg {
                    (ui::icon("alert-triangle", "icon icon-sm"))
                    div {
                        strong{"Failed at " (failure_stage)}
                        @if !r.failure_reason.is_empty() { p{(r.failure_reason)} }
                    }
                }
            }
            div.detail-grid {
                div.detail-main {
                    @if !events.is_empty() {
                        (ui::section_title("Timeline", None))
                        div.timeline {
                            @for (i, (time, stage, message, severity)) in events.iter().enumerate() {
                                div.timeline-item {
                                    @if i < events.len() - 1 { span.timeline-line {} }
                                    span class=(format!("timeline-dot {}", if severity == "ERROR" {"error"} else if severity == "WARN" {"warn"} else {""})) {}
                                    div.timeline-copy {
                                        div.timeline-meta {
                                            span.timeline-time.mono{(ui::clock_time(time))}
                                            span.timeline-type.mono{(stage)}
                                        }
                                        div.timeline-message{(message)}
                                    }
                                }
                            }
                        }
                    }
                }
                div.detail-side {
                    @if !answers.is_empty() {
                        (ui::section_title("Answers given", None))
                        div.answers-list {
                            @for (question, answer, tier, score) in &answers {
                                div.answer-item {
                                    div.answer-question{(question)}
                                    div.answer-meta {
                                        (ui::chip(&tier.replace('_', " "), match tier.as_str() {"USER_VERIFIED" => "pos", "DETERMINISTIC" => "neutral", "LLM_GENERATED" => "warn", _ => "neg"}))
                                        span.tnum.faint{(format!("{:.0}%", score * 100.0))}
                                    }
                                    div.answer-value{(answer)}
                                }
                            }
                        }
                    }
                    div.receipt-box {
                        div.receipt-line {
                            span.receipt-label{"Receipt"}
                            span.receipt-value.mono{(if r.receipt.is_empty() { "—" } else { r.receipt.as_str() })}
                        }
                        div.receipt-line {
                            span.receipt-label{"Screenshot"}
                            @if r.screenshot.is_some() {
                                (file_button("screenshot", "View screenshot", &r.id, "btn btn-outline btn-sm"))
                            } @else {
                                span.faint{"Captured on completion"}
                            }
                        }
                        @if !r.completed.is_empty() {
                            div.receipt-line {
                                span.receipt-label{"Completed"}
                                span{(ui::short_datetime(&r.completed))}
                            }
                        }
                    }
                }
            }
            div.review-actions.ledger-actions {
                button.btn.btn-outline.btn-sm type="button" data-view="jobs" data-id=(r.job_id){"View job"}
                @if !r.screenshot.is_some() {
                    span.faint{"No screenshot attached"}
                }
                (actions)
            }
        }
    })
}

fn applications(db: &Connection, f: &Form) -> Result<Markup> {
    let status = val(f, "status");
    let n = page(f);
    let rows = application_rows(db, status, 26, n * 25)?;
    let shown = rows.len().min(25);
    let header_actions = html! {
        (action_button("export", "Export CSV", "", "btn btn-outline btn-md"))
    };
    let filter = html! {
        div.list-toolbar {
            form.toolbar.filter-bar.compact data-action="filter" {
                select.field.filter-select name="status" aria-label="Status" {
                    option value=""{"All applications"}
                    @for s in ["SUBMITTED", "APPLIED", "QUEUED", "PAUSED_FOR_REVIEW", "FAILED", "BLOCKED", "CAPTCHA_BLOCKED", "DISCARDED"] {
                        option value=(s) selected[status == s]{(s.replace('_', " "))}
                    }
                }
                button.btn.btn-outline.btn-sm type="submit"{(ui::icon("search", "icon icon-xs")) "Filter"}
                @if !status.is_empty() {
                    button.btn.btn-ghost.btn-sm type="button" data-view="applications"{"Clear"}
                }
            }
            span.mini-faint{(shown) " shown"}
        }
    };
    let mut items = Vec::new();
    for r in rows.iter().take(25) {
        items.push(html! {
            details.ledger-row data-key=(r.id) {
                summary.ledger-summary {
                    span.ledger-date.tnum{(ui::short_date(&r.started))}
                    span.ledger-company {(ui::avatar(&r.company, "xs")) span.truncate{(r.company)}}
                    span.ledger-role {(r.title)}
                    span.ledger-platform {(ui::chip(&r.platform, "neutral"))}
                    span.ledger-mode {(ui::chip(&if r.submission_mode.is_empty() {"—".into()} else {r.submission_mode.replace('_', " ")} , "neutral"))}
                    span.ledger-status {(ui::chip(&r.status.replace('_', " "), ui::app_tone(&r.status)))}
                    span.ledger-duration.tnum{(ui::duration(r.duration_seconds))}
                    span.ledger-receipt.mono title=(r.receipt){(if r.receipt.is_empty() { "—".into() } else { truncate(&r.receipt, 18) })}
                    span.ledger-chevron {(ui::icon("chevron-right", "icon icon-sm"))}
                }
                (application_details(db, r, true)?)
            }
        });
    }
    Ok(html! {
        div.page.applications-page {
            (ui::page_header(
                "Record",
                "Applications",
                Some("The accountability ledger — every submission, its mode, duration and confirmation receipt, kept immutably."),
                header_actions,
            ))
            (filter)
            @if rows.is_empty() && status.is_empty() {
                div.empty-state {
                    span.icon-badge{(ui::icon("file-search", "icon"))}
                    h3.display{"No applications yet"}
                    p{"When a run submits, its row lands here with the proof — receipt, screenshot and duration. Until then this ledger stays empty."}
                }
            } @else if rows.is_empty() {
                article.panel.empty-panel{p{"No records in this view."}}
            } @else {
                article.panel.ledger-panel {
                    div.ledger-head {
                        span{"Date"}
                        span{"Company"}
                        span{"Role"}
                        span{"Platform"}
                        span{"Mode"}
                        span{"Status"}
                        span.right{"Duration"}
                        span{"Receipt"}
                        span{}
                    }
                    div.ledger-list {
                        @for item in items { (item) }
                    }
                    @if rows.len() > 25 {
                        (pager(n, true))
                    }
                }
            }
        }
    })
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        let mut out: String = value.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn run_stepper(status: &str) -> Markup {
    let stages = [
        "NAVIGATING",
        "FILLING",
        "UPLOADING",
        "ANSWERING",
        "REVIEW",
        "SUBMITTED",
    ];
    let active_idx = match status {
        "QUEUED" | "NAVIGATING" | "STARTING" => 0usize,
        "FILLING_FIELDS" | "FILLING" => 1,
        "UPLOADING_RESUME" | "UPLOADING" => 2,
        "ANSWERING_QA" | "ANSWERING" => 3,
        "PAUSED_FOR_REVIEW" => 4,
        "SUBMITTED" | "APPLIED" | "FAILED" | "CAPTCHA_BLOCKED" | "BLOCKED" => 5,
        _ => 0,
    };
    let failed = status == "FAILED";
    let blocked = status == "CAPTCHA_BLOCKED" || status == "BLOCKED";
    let discarded = matches!(status, "DISCARDED" | "ABORTED" | "CANCELLED");
    html! {
        div.run-stepper-wrap {
            div.stepper {
                @for (i, stage) in stages.iter().enumerate() {
                    @let current = i == active_idx;
                    @let tone = if discarded { "muted" } else if failed && i >= active_idx { "failed" } else if blocked && i == active_idx { "warn" } else if i <= active_idx { "done" } else { "muted" };
                    div class=(format!("step {tone}")) {
                        div class=(format!("step-node{}{}", if current && !failed && !discarded { " current"} else {""}, if tone == "failed" {" failed"} else if tone == "warn" {" warn"} else {""})) {}
                        span.step-caption{(stage)}
                        @if i < stages.len() - 1 {
                            span class=(format!("step-line{}{}", if tone == "done" { " done"} else {""}, if failed && i >= active_idx {" failed"} else {""})) {}
                        }
                    }
                }
            }
        }
    }
}

fn run_detail(db: &Connection, id: &str) -> Result<Markup> {
    let Some(r) = application_by_id(db, id)? else {
        return Ok(html! {
            div.page.page-narrow.runs-page {
                button.link-quiet.back-link type="button" data-view="runs" {(ui::icon("arrow-left", "icon icon-xs")) " All runs"}
                div.empty-state {
                    span.icon-badge{(ui::icon("alert-triangle", "icon"))}
                    h3.display{"Run not found"}
                    p{"This application id doesn't exist. It may have been discarded before any stage ran."}
                }
            }
        });
    };
    let answers = qa_answers(db, &r.id)?;
    let events = events(db, &r.id)?;
    let failure_stage = if r.failure_stage.is_empty() {
        "unknown stage".to_string()
    } else {
        r.failure_stage.replace('_', " ")
    };
    Ok(html! {
        div.page.page-narrow.runs-page {
            button.link-quiet.back-link type="button" data-view="runs" {
                (ui::icon("arrow-left", "icon icon-xs")) " All runs"
            }
            div.run-detail-stack {
                article.panel.panel-glass.run-header {
                    div.review-top {
                        (ui::avatar(&r.company, "lg"))
                        div.review-main {
                            div.review-company-row {
                                span.review-company{(r.company)}
                                (ui::chip(&r.platform, "neutral"))
                                @if !r.submission_mode.is_empty() { (ui::chip(&r.submission_mode.replace('_', " "), "neutral")) }
                                (ui::chip(&r.status.replace('_', " "), ui::app_tone(&r.status)))
                            }
                            div.run-title.display{(r.title)}
                            div.review-meta {
                                span{"started " (ui::short_datetime(&r.started))}
                                span.inline-hint {(ui::icon("clock", "icon icon-xs")) (ui::duration(r.duration_seconds))}
                                @if !r.receipt.is_empty() {
                                    span.receipt-inline.mono title=(r.receipt){"receipt " (truncate(&r.receipt, 32))}
                                }
                            }
                        }
                    }
                    (run_stepper(&r.status))
                }
                @if r.status == "CAPTCHA_BLOCKED" {
                    div.alert.alert-warn {
                        span.icon-badge {(ui::icon("timer", "icon"))}
                        div {
                            strong{"CAPTCHA — human needed"}
                            p{"The run hit a challenge it won't solve silently. You have 5:00 to clear it in the visible browser — after that the run aborts."}
                        }
                        span.captcha-clock.hero-num{"5:00"}
                    }
                }
                @if r.status == "FAILED" && (!r.failure_stage.is_empty() || !r.failure_reason.is_empty()) {
                    div.alert.alert-neg {
                        (ui::icon("alert-triangle", "icon icon-sm"))
                        div {
                            strong{"Failed at " (failure_stage)}
                            @if !r.failure_reason.is_empty() { p{(r.failure_reason)} }
                        }
                    }
                }
                div.run-grid {
                    article.panel.event-panel {
                        (ui::section_title("Event log", None))
                        @if events.is_empty() {
                            div.empty-inline.compact{p{"No events recorded yet — the run may still be queueing."}}
                        } @else {
                            div.timeline {
                                @for (i, (time, stage, message, severity)) in events.iter().enumerate() {
                                    div.timeline-item {
                                        @if i < events.len() - 1 { span.timeline-line {} }
                                        span class=(format!("timeline-dot {}", if severity == "ERROR" {"error"} else if severity == "WARN" {"warn"} else {""})) {}
                                        div.timeline-copy {
                                            div.timeline-meta {
                                                span.timeline-time.mono{(ui::clock_time(time))}
                                                span.timeline-type.mono{(stage)}
                                            }
                                            div.timeline-message{(message)}
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div.run-side {
                        article.panel.side-panel {
                            (ui::section_title("Answers given", None))
                            @if answers.is_empty() {
                                div.side-empty{"No form questions answered yet — they appear here with provenance as the run fills fields."}
                            } @else {
                                div.answers-list {
                                    @for (question, answer, tier, score) in &answers {
                                        div.answer-item {
                                            div.answer-question title=(question){(question)}
                                            div.answer-meta {
                                                (ui::chip(&tier.replace('_', " "), match tier.as_str() {"USER_VERIFIED" => "pos", "DETERMINISTIC" => "neutral", "LLM_GENERATED" => "warn", _ => "neg"}))
                                                span.tnum.faint{(format!("{:.0}%", score * 100.0))}
                                            }
                                            div.answer-value title=(answer){(answer)}
                                        }
                                    }
                                }
                            }
                        }
                        article.panel.side-panel {
                            (ui::section_title("Receipt", None))
                            div.receipt-box {
                                div.receipt-line {
                                    span.receipt-label{"Screenshot"}
                                    @if r.screenshot.is_some() {
                                        (file_button("screenshot", "View proof of submission", &r.id, "btn btn-outline btn-sm"))
                                    } @else {
                                        span.faint{"Captured when the run completes."}
                                    }
                                }
                                div.receipt-line {
                                    span.receipt-label{"Confirmation"}
                                    span.receipt-value.mono{(if r.receipt.is_empty() { "—" } else { r.receipt.as_str() })}
                                }
                            }
                            @if r.status == "PAUSED_FOR_REVIEW" {
                                div.review-actions {
                                    @if partner::enabled() {
                                        (worker_button("approve", "Approve and submit", &r.id, "btn btn-primary btn-sm"))
                                        (worker_button("abort", "Abort", &r.id, "btn btn-danger btn-sm"))
                                    } @else {
                                        small.faint{"Connect the application worker to approve or abort."}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}

fn runs(db: &Connection, f: &Form) -> Result<Markup> {
    let id = val(f, "id");
    if !id.is_empty() {
        return run_detail(db, id);
    }
    let n = page(f);
    let rows = application_rows(db, "", 26, n * 25)?;
    let worker_actions = if partner::enabled() {
        html! {
            div.header-actions-row {
                (worker_button("status", "Browser status", "", "btn btn-outline btn-sm"))
                (worker_button("launch", "Launch browser", "", "btn btn-outline btn-sm"))
                (worker_button("close", "Close browser", "", "btn btn-outline btn-sm"))
            }
        }
    } else {
        html! {}
    };
    let mut items = Vec::new();
    for r in rows.iter().take(25) {
        items.push(html! {
            button.run-row type="button" data-view="runs" data-id=(r.id) {
                span class=(format!("run-status-dot {}", ui::tone_dot_class(&r.status))) {}
                (ui::avatar(&r.company, "sm"))
                div.run-row-main {
                    div.run-row-title {
                        strong{(r.company)}
                        span.run-row-role{" · " (r.title)}
                    }
                    div.run-row-meta {
                        span.mono{(r.platform)}
                        span{(ui::duration(r.duration_seconds))}
                        span{(ui::short_datetime(&r.started))}
                    }
                }
                (ui::chip(&r.status.replace('_', " "), ui::app_tone(&r.status)))
                (ui::icon("chevron-right", "icon icon-sm muted"))
            }
        });
    }
    Ok(html! {
        div.page.page-narrow.runs-page {
            (ui::page_header(
                "Automation",
                "Run monitor",
                Some("Every application run, stage by stage. Open one to watch it work and read the receipts."),
                worker_actions,
            ))
            @if rows.is_empty() {
                div.empty-state {
                    span.icon-badge{(ui::icon("radar", "icon"))}
                    h3.display{"No runs yet"}
                    p{"Approve a job from the inbox and its run appears here — every stage, answer and receipt recorded as it happens."}
                }
            } @else {
                article.panel.runs-panel {
                    @for item in items { (item) }
                }
                @if rows.len() > 25 || n > 0 {
                    (pager(n, rows.len() > 25))
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Profile, onboarding and résumé records
// ---------------------------------------------------------------------------

fn profile_view(db: &Connection, p: &Profile) -> Result<Markup> {
    if p.id.is_empty() {
        return onboarding(p);
    }
    let skills = count(
        db,
        &format!(
            "SELECT count(*) FROM skills WHERE candidate_id='{}'",
            escape_id(&p.id)
        ),
    )
    .unwrap_or(0);
    let experiences = count(
        db,
        &format!(
            "SELECT count(*) FROM work_experiences WHERE candidate_id='{}'",
            escape_id(&p.id)
        ),
    )
    .unwrap_or(0);
    let verified_bullets = count(
        db,
        &format!(
            "SELECT count(*) FROM experience_bullets b JOIN work_experiences e ON e.id=b.experience_id WHERE e.candidate_id='{}' AND b.verified=1",
            escape_id(&p.id)
        ),
    )
    .unwrap_or(0);

    let location = [p.fields[3].as_str(), p.fields[4].as_str()]
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let heading = if p.fields[0].trim().is_empty() {
        "Profile"
    } else {
        p.fields[0].trim()
    };
    Ok(html! {
        div.page.page-narrow.profile-page {
            section.profile-hero {
                span.eyebrow { span.eyebrow-line {} "Master profile" }
                h1.page-title.display{(heading)}
                div.profile-meta {
                    @if !p.fields[1].trim().is_empty() {
                        span.inline-hint {(ui::icon("mail", "icon icon-xs")) (p.fields[1])}
                        span.meta-sep{"·"}
                    }
                    @if !p.fields[2].trim().is_empty() {
                        span.inline-hint {(ui::icon("phone", "icon icon-xs")) (p.fields[2])}
                        span.meta-sep{"·"}
                    }
                    @if !location.is_empty() {
                        span.inline-hint {(ui::icon("map-pin", "icon icon-xs")) (location)}
                        span.meta-sep{"·"}
                    }
                    span.inline-hint {(ui::icon("shield-check", "icon icon-xs")) (p.fields[6])}
                }
            }
            article.panel.stats-strip {
                div.profile-stat {
                    span.stat-label{"Skills"}
                    span.stat-number.hero-num{(skills)}
                }
                div.profile-stat {
                    span.stat-label{"Experiences"}
                    span.stat-number.hero-num{(experiences)}
                }
                div.profile-stat {
                    span.stat-label{"Verified bullets"}
                    span.stat-number.hero-num.accent{(verified_bullets)}
                }
            }
            article.panel.profile-form-panel {
                (ui::section_title("Personal information", Some(html! { span.mini-faint{"Used as ground truth for applications"} })))
                p.form-intro{"Complete the first seven fields. Review imported résumé text before saving."}
                form.form-grid data-action="profile" {
                    @for (i, name) in store::PROFILE_FIELDS.iter().enumerate() {
                        @if i == 10 {
                            label.field-group.span-2 {
                                span.field-label{(name)}
                                textarea.field name="f10" rows="5"{(p.fields[i])}
                            }
                        } @else {
                            label.field-group {
                                span.field-label{(name)}
                                input.field name=(format!("f{i}")) type=(if i == 1 { "email" } else { "text" }) value=(p.fields[i]) required[i < 7];
                            }
                        }
                    }
                    label.field-group.span-2.import-field {
                        span.field-label{"Import résumé text into summary"}
                        input id="resume" class="field file-field" type="file" accept=".pdf,.txt";
                        small.field-hint{"Text is extracted locally from a PDF or UTF-8 file under 5 MB. Review it before saving."}
                    }
                    div.flags-row.span-2 {
                        (check("sponsor", "Sponsorship needed", p.sponsor))
                        (check("relocate", "Willing to relocate", p.relocate))
                        (check("remote", "Remote only", p.remote))
                    }
                    div.form-actions.span-2 {
                        button.btn.btn-primary.btn-md type="submit" {
                            (ui::icon("save", "icon icon-sm")) "Save profile"
                        }
                    }
                }
            }
            section.records-section {
                (ui::section_title("Résumé and answers", Some(html! { span.mini-faint{"Skills, experience, education, projects, certifications and Q&A"} })))
                (records::show(db, &p.id)?)
            }
        }
    })
}

// Profile IDs are UUIDs generated by the application; this keeps the count queries
// parameter-free while refusing anything unexpected.
fn escape_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

fn onboarding(p: &Profile) -> Result<Markup> {
    let steps = ["Import", "Facts", "Profile", "Preferences"];
    let step_icons = ["upload", "shield-check", "user", "settings"];
    Ok(html! {
        div.page.page-narrow.onboarding-page {
            div.onboarding-head {
                span.eyebrow { span.eyebrow-line {} "First run" }
                h1.page-title.display{"Set up JobSeeker"}
                p.page-subtitle{"Set up your profile in four steps, one-time. Nothing is trusted until you confirm it."}
            }
            div.step-rail data-ob-rail {
                @for (i, step) in steps.iter().enumerate() {
                    div class=(format!("step-item{}", if i == 0 { " active" } else { "" })) data-ob-indicator=(i) {
                        span class=(format!("ob-step-dot{}", if i == 0 { " active" } else { "" })) {
                            @if i == 0 { (i + 1) } @else { (i + 1) }
                        }
                        span.ob-step-label{(step)}
                        @if i < steps.len() - 1 { span.ob-step-line {} }
                    }
                }
            }
            form.panel.panel-glass.onboarding-panel data-action="profile" novalidate {
                div.ob-step data-ob-step="0" {
                    div.ob-step-head {
                        span.icon-badge {(ui::icon(step_icons[0], "icon"))}
                        div { strong{(steps[0])} small{"Upload your résumé — extracted text becomes an editable draft you confirm."} }
                    }
                    label.dropzone for="resume" {
                        (ui::icon("upload", "icon dropzone-icon"))
                        div.dropzone-copy {
                            strong{"Drop your résumé here, or browse"}
                            small{"PDF / TXT under 5 MB — text is extracted locally."}
                        }
                        input id="resume" class="file-input" type="file" accept=".pdf,.txt";
                    }
                    label.field-group.summary-label for="f10" {
                        span.field-label{"Summary"}
                        textarea.field name="f10" rows="6" placeholder="Your professional summary — extracted résumé text lands here for review."{(p.fields[10])}
                        small.field-hint{"Review the extracted text before saving. Edit freely."}
                    }
                }
                div.ob-step data-ob-step="1" hidden {
                    div.ob-step-head {
                        span.icon-badge {(ui::icon(step_icons[1], "icon"))}
                        div { strong{(steps[1])} small{"Contact, location and work authorization — the first seven fields are required."} }
                    }
                    div.form-grid {
                        @for (i, name) in store::PROFILE_FIELDS.iter().enumerate().take(7) {
                            label.field-group {
                                span.field-label{(name)}
                                input.field name=(format!("f{i}")) type=(if i == 1 { "email" } else { "text" }) value=(p.fields[i]) required[i < 7];
                            }
                        }
                    }
                }
                div.ob-step data-ob-step="2" hidden {
                    div.ob-step-head {
                        span.icon-badge {(ui::icon(step_icons[2], "icon"))}
                        div { strong{(steps[2])} small{"Links and the rest of your profile — optional, but useful for tailoring."} }
                    }
                    div.form-grid {
                        @for (i, name) in store::PROFILE_FIELDS.iter().enumerate().skip(7).take(3) {
                            label.field-group.span-2 {
                                span.field-label{(name)}
                                input.field name=(format!("f{i}")) type="url" value=(p.fields[i]);
                            }
                        }
                    }
                }
                div.ob-step data-ob-step="3" hidden {
                    div.ob-step-head {
                        span.icon-badge {(ui::icon(step_icons[3], "icon"))}
                        div { strong{(steps[3])} small{"Working preferences — daily caps, working hours and boards live in Settings after setup."} }
                    }
                    div.flags-col {
                        label.toggle-row {
                            input type="checkbox" name="sponsor" checked[p.sponsor];
                            span.toggle-copy { strong{"Sponsorship needed"} small{"Filter roles that state no visa sponsorship."} }
                        }
                        label.toggle-row {
                            input type="checkbox" name="relocate" checked[p.relocate];
                            span.toggle-copy { strong{"Willing to relocate"} small{"Include roles outside your current city."} }
                        }
                        label.toggle-row {
                            input type="checkbox" name="remote" checked[p.remote];
                            span.toggle-copy { strong{"Remote only"} small{"Filter onsite roles out of discovery."} }
                        }
                    }
                }
                div.ob-footer {
                    button.btn.btn-ghost.btn-sm type="button" data-ob-back hidden {
                        (ui::icon("arrow-left", "icon icon-xs")) "Back"
                    }
                    button.btn.btn-primary.btn-md type="button" data-ob-next {
                        "Continue" (ui::icon("arrow-right", "icon icon-xs"))
                    }
                    button.btn.btn-primary.btn-md type="submit" data-ob-save hidden {
                        (ui::icon("check", "icon icon-sm")) "Save & enter JobSeeker"
                    }
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

fn theme_toggle() -> Markup {
    html! {
        div.theme-toggle role="radiogroup" aria-label="Color theme" {
            button.theme-option.active type="button" role="radio" aria-checked="true" data-theme-set="dark" aria-label="Dark theme" title="Dark theme" {
                (ui::icon("moon", "icon icon-sm"))
            }
            button.theme-option type="button" role="radio" aria-checked="false" data-theme-set="light" aria-label="Light theme" title="Light theme" {
                (ui::icon("sun", "icon icon-sm"))
            }
        }
    }
}

fn preferences(db: &Connection, path: &Path) -> Result<Markup> {
    let s = settings::load(db)?;
    let boards = discovery::registry(db)?;
    let enabled = boards.iter().filter(|b| b["enabled"] != false).count();
    let interval = settings_int(&s, "crawl_interval_minutes", 5);
    let cap = settings_int(&s, "crawl_max_companies_per_day", 50);
    let days = s["working_hours"]["days"].as_array();
    let day_on = |i: usize| days.is_some_and(|a| a.contains(&serde_json::json!(i)));
    let linkedin_on = s["linkedin_opt_in"] == true;
    let autonomous_on = s["autonomous_opt_in"] == true;

    let board_rows: Vec<Markup> = boards
        .iter()
        .map(|b| {
            let company = b["company"].as_str().unwrap_or("");
            html! {
                form.board-row data-action="board" {
                    (hidden("company", company))
                    (ui::avatar(company, "sm"))
                    div.board-copy {
                        strong{(company)}
                        small {
                            @for p in discovery::PROVIDERS {
                                @if let Some(token_text) = b[discovery::token_key(p)].as_str() {
                                    span.board-provider{(p) ": " (token_text)}
                                }
                            }
                        }
                    }
                    button class=(format!("btn btn-sm {}", if b["enabled"] == false {"btn-outline"} else {"btn-ghost"})) type="submit" {
                        (if b["enabled"] == false { "Enable" } else { "Disable" })
                    }
                }
            }
        })
        .collect();

    Ok(html! {
        div.page.page-narrow.settings-page {
            (ui::page_header(
                "Configuration",
                "Settings",
                Some("Discovery pace, safety gates and risk lanes. Limits are enforced locally, not just in the UI."),
                html! {},
            ))
            div.settings-stack {
                article.panel.setting-panel.appearance-panel {
                    div.setting-head-row {
                        div {
                            div.panel-title{"Appearance"}
                            div.panel-sub{"Dark or light — applies instantly, remembered on this device."}
                        }
                        (theme_toggle())
                    }
                }
                form.settings-form data-action="settings" {
                    article.panel.setting-panel {
                        div.setting-head-row {
                            span.icon-badge {(ui::icon("gauge", "icon"))}
                            div {
                                div.panel-title{"Discovery pacing"}
                                div.panel-sub{"How often the crawler sweeps, and how many companies it may touch per day."}
                            }
                        }
                        div.form-grid.two-col {
                            label.field-group {
                                span.field-label{"Sweep interval (minutes)"}
                                input.field name="crawl_interval_minutes" type="number" min="1" max="1440" value=(interval);
                            }
                            label.field-group {
                                span.field-label{"Companies per day"}
                                input.field name="crawl_max_companies_per_day" type="number" min="1" max="500" value=(cap);
                            }
                        }
                        label.toggle-row {
                            input type="checkbox" name="native_schedule" checked[s["native_schedule"] == true];
                            span.toggle-copy { strong{"Check while open"} small{"Sweep automatically on the interval whenever the desktop is open."} }
                        }
                        div.panel-footnote{"Default 5 min · 50 companies. Lower = gentler on boards."}
                    }
                    article.panel.setting-panel {
                        (ui::section_title("Submission & risk lanes", None))
                        div.setting-rows {
                            div.setting-row {
                                div { div.row-label{"Submission mode"} div.row-hint{"Assisted pauses for your review; autonomous still requires a 95+ match, 100% deterministic answers and the opt-in below"} }
                                select.field name="mode" aria-label="Submission mode" {
                                    option value="assisted" selected[s["mode"].as_str().unwrap_or("assisted") == "assisted"]{"Assisted review"}
                                    option value="autonomous" selected[s["mode"].as_str().unwrap_or("assisted") == "autonomous"]{"Autonomous (gated)"}
                                }
                            }
                            div.setting-row {
                                div { div.row-label{"Autonomous mode opt-in"} div.row-hint{"Non-LinkedIn ATS roles only; non-deterministic answers automatically drop back to review"} }
                                label.check {
                                    input type="checkbox" name="autonomous_opt_in" checked[autonomous_on];
                                    span{ (if autonomous_on {"Enabled"} else {"Disabled"}) }
                                }
                            }
                            div.setting-row {
                                div { div.row-label{"LinkedIn lane"} div.row-hint{"Off by default. Requires typing I UNDERSTAND THE RISK to enable; assisted review only"} }
                                label.check {
                                    input type="checkbox" name="linkedin_opt_in" checked[linkedin_on];
                                    span{ (if linkedin_on {"Opted in"} else {"Off"}) }
                                }
                            }
                        }
                        div.form-grid.two-col {
                            label.field-group.span-2 {
                                span.field-label{"LinkedIn acknowledgment"}
                                input.field name="linkedin_acknowledgment" type="text" autocomplete="off" placeholder="I UNDERSTAND THE RISK" value="";
                                small.field-hint{"Required when enabling the LinkedIn lane (or after turning it off and on again)."}
                            }
                        }
                        div.form-grid.three-col.caps-inputs {
                            label.field-group { span.field-label{"Overall daily limit"} input.field name="global" type="number" min="0" max="500" value=(s["daily_caps"]["global"]); }
                            label.field-group { span.field-label{"ATS daily limit"} input.field name="ats" type="number" min="0" max="500" value=(s["daily_caps"]["ats"]); }
                            label.field-group { span.field-label{"LinkedIn daily limit"} input.field name="linkedin" type="number" min="0" max="500" value=(s["daily_caps"]["linkedin"]); }
                        }
                        div.form-grid.two-col {
                            label.field-group {
                                span.field-label{"Company cooldown (days)"}
                                input.field name="company_cooldown_days" type="number" min="1" max="365" value=(s["company_cooldown_days"]);
                                small.field-hint{"One application per company per window."}
                            }
                        }
                    }
                    article.panel.setting-panel {
                        (ui::section_title("LLM configuration", Some(html! { span.mini-faint{"worker matching, tailoring & QA"} })))
                        div.form-grid.two-col {
                            label.field-group {
                                span.field-label{"Provider"}
                                input.field name="llm_provider" type="text" list="llm-provider-options" value=(s["llm"]["provider"].as_str().unwrap_or("openai"));
                                datalist id="llm-provider-options" {
                                    option value="openai";
                                    option value="gemini";
                                    option value="anthropic";
                                    option value="openrouter";
                                }
                            }
                            label.field-group {
                                span.field-label{"Monthly budget (USD)"}
                                input.field name="llm_monthly_budget_usd" type="number" min="0" max="10000" step="0.01" value=(s["llm"]["monthly_budget_usd"]);
                            }
                            label.field-group {
                                span.field-label{"Fast model"}
                                input.field name="llm_model" type="text" value=(s["llm"]["model"].as_str().unwrap_or("gpt-4o-mini"));
                                small.field-hint{"Used for extraction, matching and Q&A."}
                            }
                            label.field-group {
                                span.field-label{"Strong model"}
                                input.field name="llm_model_strong" type="text" value=(s["llm"]["model_strong"].as_str().unwrap_or("gpt-4o"));
                                small.field-hint{"Used for tailoring and cover letters."}
                            }
                        }
                        div.panel-footnote{"Spend this month: $" (format!("{:.2}", s["llm"]["spend_this_month_usd"].as_f64().unwrap_or(0.0))) ". API keys are stored separately in the OS keyring by the worker."}
                    }
                    article.panel.setting-panel {
                        (ui::section_title("Working hours", None))
                        div.form-grid.two-col {
                            label.field-group {
                                span.field-label{"Working day starts"}
                                input.field name="start" type="time" value=(s["working_hours"]["start"].as_str().unwrap_or("08:30"));
                            }
                            label.field-group {
                                span.field-label{"Working day ends"}
                                input.field name="end" type="time" value=(s["working_hours"]["end"].as_str().unwrap_or("18:30"));
                            }
                        }
                        div.day-checks {
                            @for (i, day) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().enumerate() {
                                label.day-check {
                                    input type="checkbox" name=(format!("day{i}")) checked[day_on(i)];
                                    span{(day)}
                                }
                            }
                        }
                        div.form-actions.settings-save {
                            span.field-hint{"Limits and hours are validated before saving."}
                            button.btn.btn-primary.btn-md type="submit" {
                                (ui::icon("check", "icon icon-sm")) "Save preferences"
                            }
                        }
                    }
                }
                article.panel.setting-panel {
                    (ui::section_title("Local data", Some(html! {
                        (ui::chip(if partner::enabled() {"worker configured"} else {"worker offline"}, if partner::enabled() {"pos"} else {"neutral"}))
                    })))
                    div.path-box.mono{(path.display())}
                    div.local-actions {
                        (action_button("backup", "Create database backup", "", "btn btn-outline btn-sm"))
                        (action_button("export", "Export applications", "", "btn btn-outline btn-sm"))
                    }
                    p.panel-sub{(if partner::enabled(){"Local worker configured. Confirm its status on Runs."}else{"Worker offline. Manual tracking and discovery are available."})}
                }
                article.panel.setting-panel.boards-panel {
                    (ui::section_title(&format!("Company boards · {}", boards.len()), Some(html! { span.mini-faint{(enabled) " enabled"} })))
                    form.toolbar.board-add-form data-action="board" {
                        input.field name="company" placeholder="Company" aria-label="Company" required;
                        select.field name="provider" aria-label="Provider" {
                            @for p in discovery::PROVIDERS { option value=(p){(p)} }
                        }
                        input.field name="token" placeholder="Board token" aria-label="Board token" required;
                        button.btn.btn-primary.btn-sm type="submit"{"Add or update"}
                    }
                    div.board-search-wrap {
                        (ui::icon("search", "icon icon-sm"))
                        input id="board-search" class="field" placeholder="Filter companies" type="search" aria-label="Filter companies";
                    }
                    div.board-list {
                        @for row in board_rows { (row) }
                    }
                }
            }
        }
    })
}
