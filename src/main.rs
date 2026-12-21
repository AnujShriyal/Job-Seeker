#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod discovery;
mod records;
mod store;
use anyhow::{ensure, Result};
use eframe::egui::{self, Color32, RichText, Ui};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    thread::JoinHandle,
    time::{Duration, Instant},
};
use store::{Filter, Job, Profile};

fn main() -> Result<()> {
    let home = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?);
    let dir = std::env::var_os("AUTOJOB_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("JobSeekerNative/data"));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(std::env::var_os("AUTOJOB_DB_PATH").unwrap_or_else(|| "autojob.db".into()));
    let app = App::load(path)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180., 780.])
            .with_min_inner_size([850., 560.]),
        ..Default::default()
    };
    eframe::run_native(
        "JobSeeker",
        options,
        Box::new(move |cc| {
            cc.egui_ctx
                .set_pixels_per_point(cc.egui_ctx.pixels_per_point() * 1.12);
            cc.egui_ctx.style_mut(|s| {
                s.spacing.item_spacing = egui::vec2(10., 9.);
                s.spacing.button_padding = egui::vec2(11., 7.);
            });
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
const PAGES: [&str; 7] = [
    "Dashboard",
    "Jobs",
    "Review",
    "Applications",
    "Runs",
    "Profile",
    "Settings",
];
struct App {
    editor: Option<records::Editor>,
    db: Connection,
    path: PathBuf,
    page: usize,
    notice: String,
    filter: Filter,
    items: Vec<Job>,
    selected: Option<usize>,
    description: String,
    profile: Profile,
    settings: Value,
    boards: Vec<Value>,
    company: String,
    provider: String,
    token: String,
    worker: Option<JoinHandle<Result<String>>>,
    next: Instant,
    history_page: i64,
}
impl App {
    fn load(path: PathBuf) -> Result<Self> {
        let db = store::open(&path)?;
        let settings = store::setting(&db, "system_settings", json!({}))?;
        ensure!(settings.is_object(), "Invalid system settings");
        let profile = Profile::load(&db)?;
        let boards = discovery::registry(&db)?;
        Ok(Self {
            editor: None,
            page: if profile.id.is_empty() { 5 } else { 0 },
            db,
            path,
            notice: String::new(),
            filter: Filter::default(),
            items: vec![],
            selected: None,
            description: String::new(),
            profile,
            settings,
            boards,
            company: String::new(),
            provider: "greenhouse".into(),
            token: String::new(),
            worker: None,
            next: Instant::now(),
            history_page: 0,
        })
    }
    fn refresh(&mut self) -> Result<()> {
        self.items = store::jobs(&self.db, &self.filter)?;
        self.selected = None;
        Ok(())
    }
    fn navigate(&mut self, page: usize) -> Result<()> {
        self.page = page;
        self.history_page = 0;
        if page == 1 || page == 2 {
            self.filter = Filter::default();
            if page == 2 {
                self.filter.status = "ready_to_apply".into();
            }
            self.refresh()?;
        }
        Ok(())
    }
    fn tick(&mut self, ctx: &egui::Context) -> Result<()> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let outcome = self.worker.take().unwrap().join();
            self.next = Instant::now()
                + Duration::from_secs(
                    60 * self.settings["crawl_interval_minutes"]
                        .as_u64()
                        .unwrap_or(5)
                        .clamp(1, 1440),
                );
            self.notice = match outcome {
                Ok(v) => v?,
                Err(_) => "Discovery worker stopped".into(),
            };
            if matches!(self.page, 1 | 2) {
                self.refresh()?;
            }
        }
        if self.worker.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        } else if self.settings["native_schedule"] == true {
            if Instant::now() >= self.next {
                self.start();
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()));
            }
        }
        Ok(())
    }
    fn start(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let path = self.path.clone();
        let limit = self.settings["crawl_max_companies_per_day"]
            .as_i64()
            .unwrap_or(50)
            .clamp(1, 500);
        self.worker = Some(std::thread::spawn(move || discovery::sweep(&path, limit)));
    }
    fn dashboard(&mut self, ui: &mut Ui) -> Result<()> {
        ui.label("Your local job search");
        ui.add_space(10.);
        ui.columns(3, |cols| -> Result<()> {
            for (i, (name, sql, page)) in [
                ("Jobs", "SELECT count(*) FROM jobs", 1),
                (
                    "Ready for review",
                    "SELECT count(*) FROM jobs WHERE status='ready_to_apply'",
                    2,
                ),
                (
                    "Submitted",
                    "SELECT count(*) FROM applications WHERE status IN ('SUBMITTED','APPLIED')",
                    3,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let n: i64 = self.db.query_row(sql, [], |r| r.get(0))?;
                if cols[i]
                    .add_sized(
                        [cols[i].available_width(), 86.],
                        egui::Button::new(RichText::new(format!("{n}\n{name}")).size(18.)),
                    )
                    .clicked()
                {
                    self.navigate(page)?;
                }
            }
            Ok(())
        })?;
        ui.add_space(20.);
        ui.heading("Applications");
        let (total,failed,paused,blocked,avg):(i64,i64,i64,i64,f64)=self.db.query_row("SELECT count(*),count(*) FILTER (WHERE status='FAILED'),count(*) FILTER (WHERE status='PAUSED_FOR_REVIEW'),count(*) FILTER (WHERE status IN ('BLOCKED','CAPTCHA_BLOCKED')),coalesce(avg(duration_seconds) FILTER (WHERE duration_seconds>0),0) FROM applications",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        ui.label(format!("{total} total  •  {paused} paused  •  {failed} failed  •  {blocked} blocked  •  {avg:.0}s average duration"));
        let mut counts = self
            .db
            .prepare("SELECT platform,count(*) FROM applications GROUP BY platform")?;
        let mut platforms = counts.query([])?;
        while let Some(row) = platforms.next()? {
            ui.label(format!(
                "{}    {}",
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?
            ));
        }
        ui.separator();
        ui.heading("Pipeline");
        let mut s = self
            .db
            .prepare("SELECT status,count(*) FROM jobs GROUP BY status ORDER BY count(*) DESC")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            ui.label(format!(
                "{}     {}",
                r.get::<_, i64>(1)?,
                r.get::<_, String>(0)?
            ));
        }
        ui.separator();
        ui.label("Discover jobs to populate your inbox. Shortlisting a role queues it for review. Only you decide whether to apply.");
        Ok(())
    }
    fn jobs(&mut self, ui: &mut Ui) -> Result<()> {
        let f = &mut self.filter;
        let mut change = false;
        ui.horizontal_wrapped(|ui| {
            change |= ui
                .add(egui::TextEdit::singleline(&mut f.search).hint_text("Title, company or city"))
                .changed();
            change |= ui.checkbox(&mut f.remote, "Remote").changed();
            change |= ui.checkbox(&mut f.recent, "Newest first").changed();
            change |= ui
                .add(
                    egui::DragValue::new(&mut f.min)
                        .range(0..=100)
                        .prefix("Min score "),
                )
                .changed();
        });
        ui.horizontal_wrapped(|ui| {
            if self.page == 1 {
                change |= choose(
                    ui,
                    "All stages",
                    &mut f.status,
                    &[
                        "",
                        "discovered",
                        "filtered_out",
                        "scored",
                        "ready_to_apply",
                        "skipped",
                        "archived",
                        "applied",
                    ],
                );
            }
            change |= choose(
                ui,
                "All boards",
                &mut f.source,
                &["", "greenhouse", "lever", "ashby"],
            );
            if ui.button("Refresh").clicked() {
                change = true;
            }
        });
        if change {
            self.filter.page = 0;
            self.refresh()?;
            change = false;
        }
        let mut pick = None;
        let mut update = None;
        ui.columns(2, |c| {
            c[0].horizontal(|ui| {
                if ui
                    .add_enabled(self.filter.page > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.filter.page -= 1;
                    change = true;
                }
                ui.label(format!("Page {}", self.filter.page + 1));
                if ui
                    .add_enabled(self.items.len() > 25, egui::Button::new("Next"))
                    .clicked()
                {
                    self.filter.page += 1;
                    change = true;
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("jobs")
                .show(&mut c[0], |ui| {
                    if self.items.is_empty() {
                        ui.label("No jobs in this view.");
                    }
                    for (i, j) in self.items.iter().take(25).enumerate() {
                        let score = j.score.map(|s| format!("{s:.0} • ")).unwrap_or_default();
                        if ui
                            .selectable_label(
                                self.selected == Some(i),
                                format!(
                                    "{score}{}\n{} • {}\n{}",
                                    j.title, j.company, j.location, j.status
                                ),
                            )
                            .clicked()
                        {
                            pick = Some(i);
                        }
                        ui.separator();
                    }
                });
            egui::ScrollArea::vertical()
                .id_salt(("detail", self.selected))
                .show(&mut c[1], |ui| {
                    if let Some(j) = self.selected.and_then(|i| self.items.get(i)) {
                        ui.heading(&j.title);
                        ui.label(format!(
                            "{} • {}\n{} • {}",
                            j.company, j.location, j.source, j.date
                        ));
                        if reqwest::Url::parse(&j.url).is_ok_and(|u| u.scheme() == "https") {
                            ui.hyperlink_to("Open posting in browser", &j.url);
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (label, status) in [
                                ("Shortlist", "ready_to_apply"),
                                ("Skip", "skipped"),
                                ("Archive", "archived"),
                                ("Restore", "discovered"),
                            ] {
                                if j.status != status && ui.button(label).clicked() {
                                    update = Some((j.id.clone(), j.status.clone(), status));
                                }
                            }
                        });
                        ui.separator();
                        if j.status == "ready_to_apply" {
                            ui.collapsing("Record a manual application", |ui| {
                                ui.label("This only changes your local history.");
                                if ui.button("Confirm I already applied").clicked() {
                                    update = Some((j.id.clone(), j.status.clone(), "applied"));
                                }
                            });
                        }
                        ui.label(&self.description);
                    } else {
                        ui.label("Choose a job to see its description and review options.");
                    }
                });
        });
        if let Some(i) = pick {
            self.description = self.db.query_row(
                "SELECT description_clean FROM jobs WHERE id=?",
                [&self.items[i].id],
                |r| r.get(0),
            )?;
            self.selected = Some(i);
        }
        if let Some((id, old, new)) = update {
            store::action(&mut self.db, &id, &old, new)?;
            self.notice = format!("Moved to {new}");
            change = true;
        }
        if change {
            self.refresh()?;
        }
        Ok(())
    }
    fn history(&mut self, ui: &mut Ui) -> Result<()> {
        if self.page == 3 && ui.button("Export all applications to CSV").clicked() {
            let file = self
                .path
                .with_file_name(format!("applications-{}.csv", uuid::Uuid::new_v4()));
            store::export(&self.db, &file)?;
            self.notice = format!("Saved {}", file.display());
        }
        let sql = if self.page == 3 {
            "SELECT a.id,j.title||' • '||j.company,a.status,a.started_at,coalesce(a.failure_reason,a.confirmation_receipt,''),a.platform FROM applications a JOIN jobs j ON j.id=a.job_id ORDER BY a.started_at DESC LIMIT 51 OFFSET ?"
        } else {
            "SELECT id,event_type,severity,timestamp,message,entity_type FROM audit_logs ORDER BY timestamp DESC LIMIT 51 OFFSET ?"
        };
        let mut s = self.db.prepare(sql)?;
        let mut rows = s.query([self.history_page * 50])?;
        let mut count = 0;
        while let Some(r) = rows.next()? {
            count += 1;
            if count > 50 {
                break;
            }
            let id: String = r.get(0)?;
            let get = |i: usize| r.get::<_, String>(i);
            let label = format!("{}   •   {}   •   {}", get(3)?, get(1)?, get(2)?);
            let detail = format!("{}   {}", get(5)?, get(4)?);
            egui::CollapsingHeader::new(label)
                .id_salt(&id)
                .show(ui, |ui| -> Result<()> {
                    ui.label(detail);
                    if self.page == 3 {
                        let mut q = self.db.prepare(
                            "SELECT question_text,answer_value,resolution_tier
                        FROM qa_answers_audit WHERE application_id=? ORDER BY timestamp",
                        )?;
                        let mut answers = q.query([&id])?;
                        while let Some(a) = answers.next()? {
                            ui.strong(a.get::<_, String>(0)?);
                            ui.label(format!(
                                "{} ({})",
                                a.get::<_, String>(1)?,
                                a.get::<_, String>(2)?
                            ));
                        }
                    }
                    Ok(())
                })
                .body_returned
                .transpose()?;
        }
        if count == 0 {
            ui.label("No records yet.");
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.history_page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.history_page -= 1;
            }
            if ui
                .add_enabled(count > 50, egui::Button::new("Next"))
                .clicked()
            {
                self.history_page += 1;
            }
        });
        Ok(())
    }
    fn profile(&mut self, ui: &mut Ui) -> Result<()> {
        ui.label("Complete the first seven fields to get started.");
        egui::Grid::new("contact").show(ui, |ui| {
            for (i, field) in self.profile.fields.iter_mut().enumerate() {
                ui.label(store::PROFILE_FIELDS[i]);
                let edit = if i == 10 {
                    egui::TextEdit::multiline(field).desired_rows(4)
                } else {
                    egui::TextEdit::singleline(field)
                };
                ui.add(edit.desired_width(395.).min_size(egui::vec2(395., 24.)));
                ui.end_row();
            }
        });
        ui.checkbox(&mut self.profile.sponsor, "I need sponsorship");
        ui.checkbox(&mut self.profile.relocate, "Willing to relocate");
        ui.checkbox(&mut self.profile.remote, "Remote only");
        if ui.button("Save profile").clicked() {
            self.profile.save(&self.db)?;
            self.notice = "Profile saved".into();
        }
        if !self.profile.id.is_empty() {
            ui.separator();
            records::show(ui, &self.db, &self.profile.id, &mut self.editor)?;
        }
        Ok(())
    }
    fn save_board(&mut self, board: Value) -> Result<()> {
        let mut sources = store::setting(&self.db, "company_sources", json!([]))?;
        let items = sources
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("Invalid sources"))?;
        items.retain(|b| !same_company(b, &board));
        items.push(board);
        store::put(&self.db, "company_sources", &sources)?;
        self.boards = discovery::registry(&self.db)?;
        self.notice = "Sources saved".into();
        Ok(())
    }
    fn settings(&mut self, ui: &mut Ui) -> Result<()> {
        ui.heading("Discovery");
        let mut auto = self.settings["native_schedule"].as_bool().unwrap_or(false);
        let mut minutes = self.settings["crawl_interval_minutes"]
            .as_i64()
            .unwrap_or(5);
        let mut cap = self.settings["crawl_max_companies_per_day"]
            .as_i64()
            .unwrap_or(50);
        let mut changed = ui
            .checkbox(&mut auto, "Check boards automatically while open")
            .changed();
        ui.horizontal_wrapped(|ui| {
            ui.label("Interval in minutes");
            changed |= ui
                .add(egui::DragValue::new(&mut minutes).range(1..=1440))
                .changed();
            ui.label("Companies per day");
            changed |= ui
                .add(egui::DragValue::new(&mut cap).range(1..=500))
                .changed();
        });
        if changed {
            let mut settings = self.settings.clone();
            settings["native_schedule"] = json!(auto);
            settings["crawl_interval_minutes"] = json!(minutes);
            settings["crawl_max_companies_per_day"] = json!(cap);
            store::put(&self.db, "system_settings", &settings)?;
            self.settings = settings;
            self.next = Instant::now();
        }
        ui.separator();
        ui.heading("Local data");
        ui.label(self.path.display().to_string());
        if ui.button("Create database backup").clicked() {
            let file = self
                .path
                .with_file_name(format!("backup-{}.db", uuid::Uuid::new_v4()));
            self.db.backup(rusqlite::DatabaseName::Main, &file, None)?;
            self.notice = format!("Saved {}", file.display());
        }
        ui.separator();
        ui.heading(format!("Company boards ({})", self.boards.len()));
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.company)
                    .hint_text("Company name")
                    .desired_width(145.),
            );
            choose(ui, "Provider", &mut self.provider, &discovery::PROVIDERS);
            ui.add(
                egui::TextEdit::singleline(&mut self.token)
                    .hint_text("Board token")
                    .desired_width(145.),
            );
        });
        if ui.button("Add or update board").clicked() {
            ensure!(
                !self.company.trim().is_empty() && discovery::valid_token(self.token.trim()),
                "Enter a company and valid board token"
            );
            let mut board = json!({"company":self.company.trim(),"providers":[]});
            if let Some(existing) = self.boards.iter().find(|b| same_company(b, &board)) {
                board = existing.clone();
            }
            board["enabled"] = json!(true);
            board[discovery::token_key(&self.provider)] = json!(self.token.trim());
            let providers = board["providers"]
                .as_array_mut()
                .ok_or_else(|| anyhow::anyhow!("Invalid providers"))?;
            if !providers.contains(&json!(self.provider)) {
                providers.push(json!(self.provider));
            }
            self.save_board(board)?;
            self.company.clear();
            self.token.clear();
        }
        let mut update = None;
        for b in &self.boards {
            let mut enabled = b["enabled"] != false;
            let tokens = discovery::PROVIDERS
                .iter()
                .filter_map(|p| {
                    b[discovery::token_key(p)]
                        .as_str()
                        .map(|v| format!("{p} / {v}"))
                })
                .collect::<Vec<_>>()
                .join("    ");
            if ui
                .checkbox(
                    &mut enabled,
                    format!("{}    {tokens}", b["company"].as_str().unwrap_or("")),
                )
                .changed()
            {
                let mut v = b.clone();
                v["enabled"] = json!(enabled);
                update = Some(v);
            }
        }
        if let Some(v) = update {
            self.save_board(v)?;
        }
        Ok(())
    }
    fn draw(&mut self, ctx: &egui::Context) -> Result<()> {
        self.tick(ctx)?;
        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(166.)
            .show(ctx, |ui| -> Result<()> {
                ui.add_space(15.);
                ui.heading(RichText::new("JobSeeker").color(Color32::from_rgb(65, 175, 152)));
                ui.add_space(20.);
                for (i, p) in PAGES.iter().enumerate() {
                    if ui.selectable_label(self.page == i, *p).clicked() {
                        self.navigate(i)?;
                    }
                }
                ui.separator();
                if self.worker.is_some() {
                    ui.spinner();
                    ui.label("Checking boards…");
                } else if ui.button("Discover jobs").clicked() {
                    self.start();
                }
                if ui
                    .button(if ui.visuals().dark_mode {
                        "Use light theme"
                    } else {
                        "Use dark theme"
                    })
                    .clicked()
                {
                    ctx.set_theme(if ui.visuals().dark_mode {
                        egui::Theme::Light
                    } else {
                        egui::Theme::Dark
                    });
                }
                Ok(())
            })
            .inner?;
        egui::TopBottomPanel::bottom("message").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if !self.notice.is_empty() && ui.small_button("Dismiss").clicked() {
                    self.notice.clear();
                }
                ui.label(&self.notice);
            });
        });
        egui::CentralPanel::default()
            .show(ctx, |ui| {
                ui.add_space(12.);
                ui.heading(RichText::new(PAGES[self.page]).size(26.));
                ui.separator();
                if matches!(self.page, 1 | 2) {
                    return self.jobs(ui);
                }
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .show(ui, |ui| match self.page {
                        0 => self.dashboard(ui),
                        3 | 4 => self.history(ui),
                        5 => self.profile(ui),
                        _ => self.settings(ui),
                    })
                    .inner
            })
            .inner
    }
}
fn same_company(a: &Value, b: &Value) -> bool {
    a["company"]
        .as_str()
        .unwrap_or("")
        .eq_ignore_ascii_case(b["company"].as_str().unwrap_or(""))
}
fn choose(ui: &mut Ui, label: &str, value: &mut String, options: &[&str]) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(label)
        .selected_text(if value.is_empty() {
            label
        } else {
            value.as_str()
        })
        .show_ui(ui, |ui| {
            for &opt in options {
                changed |= ui
                    .selectable_value(
                        value,
                        opt.to_owned(),
                        if opt.is_empty() { label } else { opt },
                    )
                    .changed();
            }
        });
    changed
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Err(e) = self.draw(ctx) {
            self.notice = format!("{e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_round_trip_and_navigation() -> Result<()> {
        let mut app = App::load(":memory:".into())?;
        assert_eq!(app.page, 5);
        assert!(app.profile.save(&app.db).is_err());
        app.profile.fields = [
            "Sample",
            "me@example.org",
            "123",
            "City",
            "State",
            "Country",
            "Permit",
            "",
            "",
            "",
            "Summary",
        ]
        .map(String::from);
        app.profile.remote = true;
        app.profile.save(&app.db)?;
        let id = app.profile.id.clone();
        app.profile.fields[0] = "Updated".into();
        app.profile.save(&app.db)?;
        let loaded = Profile::load(&app.db)?;
        assert_eq!(loaded.id, id);
        assert!(loaded.remote);
        assert_eq!(loaded.fields[0], "Updated");
        let ctx = egui::Context::default();
        for page in 0..PAGES.len() {
            app.navigate(page)?;
            let output = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx).unwrap());
            assert!(!output.shapes.is_empty());
        }
        Ok(())
    }
    #[test]
    fn original_db_reopens_and_backup_works() -> Result<()> {
        let db = store::open(std::path::Path::new(":memory:"))?;
        let file = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        store::put(
            &db,
            "system_settings",
            &json!({"crawl_interval_minutes":42}),
        )?;
        db.backup(rusqlite::DatabaseName::Main, &file, None)?;
        let copy = store::open(&file)?;
        assert_eq!(
            store::setting(&copy, "system_settings", Value::Null)?["crawl_interval_minutes"],
            42
        );
        drop(copy);
        std::fs::remove_file(file)?;
        Ok(())
    }
}
