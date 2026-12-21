use anyhow::{ensure, Result};
use eframe::egui::{self, Ui};
use rusqlite::{params_from_iter, types::Value, Connection};
use uuid::Uuid;

// Only these static identifiers are interpolated into SQL. All user data is bound.
#[derive(Clone, Copy)]
struct Section {
    table: &'static str,
    owner: &'static str,
    fields: &'static str,
}
const ADVANCED: Section = Section {
    table: "candidate_profiles",
    owner: "id",
    fields: "postal_code citizenship requires_future_sponsorship target_salary_min target_salary_desired notice_period_weeks",
};
const SECTIONS: [Section; 6] = [
    Section {
        table: "skills",
        owner: "candidate_id",
        fields: "canonical_name category proficiency years_of_experience last_used_year aliases",
    },
    Section {
        table: "work_experiences",
        owner: "candidate_id",
        fields: "company_name company_url role_title location location_type start_date end_date is_current technologies",
    },
    Section {
        table: "education",
        owner: "candidate_id",
        fields: "institution degree field_of_study start_date end_date gpa honors relevant_coursework",
    },
    Section {
        table: "projects",
        owner: "candidate_id",
        fields: "name role repo_url live_url start_date end_date technologies",
    },
    Section {
        table: "certifications",
        owner: "candidate_id",
        fields: "name issuing_organization issue_date expiration_date credential_id verification_url",
    },
    Section {
        table: "qa_knowledge_base",
        owner: "candidate_id",
        fields: "question_canonical category question_patterns answer_value answer_type source confidence_score",
    },
];
fn bullets(owner: &'static str) -> Section {
    Section {
        table: "experience_bullets",
        owner,
        fields: "raw_text action_verb skills_used metrics_quantified domain_tags verified priority_score",
    }
}
struct Field {
    name: &'static str,
    kind: String,
    required: bool,
    value: String,
}
pub struct Editor {
    section: Section,
    owner: String,
    id: Option<String>,
    fields: Vec<Field>,
    confirm: bool,
}
impl Editor {
    fn load(db: &Connection, s: Section, owner: &str, id: Option<String>) -> Result<Self> {
        let mut fields = vec![];
        for name in s.fields.split_whitespace() {
            let (kind, required): (String, bool) = db.query_row(
                "SELECT upper(type),[notnull] FROM pragma_table_info(?) WHERE name=?",
                [s.table, name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let value = if let Some(key) = &id {
                db.query_row(
                    &format!(
                        "SELECT coalesce(cast({name} AS TEXT),'') FROM {} WHERE id=? AND {}=?",
                        s.table, s.owner
                    ),
                    [key.as_str(), owner],
                    |r| r.get(0),
                )?
            } else {
                match name {
                    "confidence_score" | "priority_score" => "1",
                    "answer_type" => "text",
                    "source" => "USER_VERIFIED",
                    _ if kind == "JSON" => "[]",
                    _ if kind == "BOOLEAN" => "0",
                    _ => "",
                }
                .to_string()
            };
            fields.push(Field {
                name,
                kind,
                required,
                value,
            });
        }
        Ok(Self {
            section: s,
            owner: owner.into(),
            id,
            fields,
            confirm: false,
        })
    }
    fn save(&self, db: &Connection) -> Result<()> {
        let mut values = vec![];
        let mut names = vec![];
        for field in &self.fields {
            let v = field.value.trim();
            names.push(field.name);
            ensure!(
                !field.required || !v.is_empty() || field.name == "action_verb",
                "Complete {}",
                field.name
            );
            values.push(if !field.required && v.is_empty() {
                Value::Null
            } else {
                match field.kind.as_str() {
                    "JSON" => {
                        let list: Vec<String> = serde_json::from_str(v)?;
                        Value::Text(serde_json::to_string(&list)?)
                    }
                    "BOOLEAN" | "INTEGER" => Value::Integer(v.parse()?),
                    "FLOAT" => {
                        let n: f64 = v.parse()?;
                        ensure!(n.is_finite() && n >= 0., "Invalid {}", field.name);
                        Value::Real(n)
                    }
                    _ => Value::Text(v.to_string()),
                }
            });
        }
        let Section { table, owner, .. } = self.section;
        values.push(Value::Text(
            self.id
                .clone()
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
        ));
        values.push(Value::Text(self.owner.clone()));
        let sql = if self.id.is_some() {
            let assignments = names
                .iter()
                .map(|s| format!("{s}=?"))
                .collect::<Vec<_>>()
                .join(",");
            format!("UPDATE {table} SET {assignments} WHERE id=? AND {owner}=?")
        } else {
            format!(
                "INSERT INTO {table} ({},id,{owner}) VALUES ({})",
                names.join(","),
                vec!["?"; values.len()].join(",")
            )
        };
        ensure!(
            db.execute(&sql, params_from_iter(values))? == 1,
            "Record missing"
        );
        Ok(())
    }
    fn form(&mut self, ui: &mut Ui, db: &Connection) -> Result<bool> {
        ui.heading(self.section.table.replace('_', " "));
        egui::Grid::new("record").show(ui, |ui| {
            for f in &mut self.fields {
                ui.label(f.name.replace('_', " "));
                if f.kind == "BOOLEAN" {
                    let mut checked = f.value == "1";
                    ui.checkbox(&mut checked, "Yes");
                    f.value = (checked as u8).to_string();
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut f.value).min_size(egui::vec2(255., 24.)),
                    );
                    if f.kind == "JSON" {
                        ui.small(r#"List like ["Rust","SQL"]"#);
                    }
                }
                ui.end_row();
            }
        });
        if ui.button("Save record").clicked() {
            self.save(db)?;
            return Ok(true);
        }
        if ui.button("Cancel").clicked() {
            return Ok(true);
        }
        if let Some(id) = self
            .id
            .as_ref()
            .filter(|_| self.section.table != "candidate_profiles")
        {
            ui.checkbox(&mut self.confirm, "Delete this record and its bullets");
            if self.confirm && ui.button("Confirm deletion").clicked() {
                db.execute(
                    &format!(
                        "DELETE FROM {} WHERE id=? AND {}=?",
                        self.section.table, self.section.owner
                    ),
                    [id, &self.owner],
                )?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}
pub fn show(ui: &mut Ui, db: &Connection, owner: &str, editor: &mut Option<Editor>) -> Result<()> {
    if let Some(edit) = editor {
        if edit.form(ui, db)? {
            *editor = None
        }
        return Ok(());
    }
    if ui
        .button("Edit citizenship, salary and notice period")
        .clicked()
    {
        *editor = Some(Editor::load(db, ADVANCED, owner, Some(owner.into()))?);
    }
    for s in SECTIONS {
        ui.collapsing(s.table.replace('_', " "), |ui| {
            list(ui, db, s, owner, editor)
        })
        .body_returned
        .transpose()?;
    }
    Ok(())
}
fn list(
    ui: &mut Ui,
    db: &Connection,
    s: Section,
    owner: &str,
    editor: &mut Option<Editor>,
) -> Result<()> {
    let label = s.fields.split_whitespace().next().unwrap();
    let mut stmt = db.prepare(&format!(
        "SELECT id,{label} FROM {} WHERE {}=? ORDER BY rowid",
        s.table, s.owner
    ))?;
    let mut rows = stmt.query([owner])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let text: String = row.get(1)?;
        ui.push_id(&id, |ui| -> Result<()> {
            if ui.button(format!("Edit   {text}")).clicked() {
                *editor = Some(Editor::load(db, s, owner, Some(id.clone()))?);
            }
            if matches!(s.table, "work_experiences" | "projects") {
                let parent = if s.table == "projects" {
                    "project_id"
                } else {
                    "experience_id"
                };
                ui.collapsing("Bullets", |ui| list(ui, db, bullets(parent), &id, editor))
                    .body_returned
                    .transpose()?;
            }
            Ok(())
        })
        .inner?;
    }
    if ui.button("Add record").clicked() {
        *editor = Some(Editor::load(db, s, owner, None)?);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_sections_and_bullets_round_trip() -> Result<()> {
        let db = crate::store::open(std::path::Path::new(":memory:"))?;
        let mut p = crate::store::Profile::default();
        p.fields = [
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
        p.save(&db)?;
        Editor::load(&db, ADVANCED, &p.id, Some(p.id.clone()))?.save(&db)?;
        for s in SECTIONS {
            let id = insert(&db, s, &p.id)?;
            if s.table == "work_experiences" {
                insert(&db, bullets("experience_id"), &id)?;
            }
            if s.table == "projects" {
                insert(&db, bullets("project_id"), &id)?;
            }
        }
        db.execute("DELETE FROM candidate_profiles WHERE id=?", [p.id])?;
        assert_eq!(
            db.query_row("SELECT count(*) FROM experience_bullets", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
    fn insert(db: &Connection, s: Section, owner: &str) -> Result<String> {
        let mut edit = Editor::load(db, s, owner, None)?;
        for f in &mut edit.fields {
            if f.required && f.value.is_empty() {
                f.value = "1".into();
            }
        }
        edit.save(db)?;
        let key: String = db.query_row(
            &format!("SELECT id FROM {} WHERE {}=?", s.table, s.owner),
            [owner],
            |r| r.get(0),
        )?;
        Editor::load(db, s, owner, Some(key.clone()))?.save(db)?;
        Ok(key)
    }
}
