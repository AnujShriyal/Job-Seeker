use crate::{val, Form};
use anyhow::Context;
use anyhow::{ensure, Result};
use maud::{html, Markup};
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

    fn markup(&self) -> Markup {
        html! {
            form.record-form data-action="record" {
                input type="hidden" name="table" value=(self.section.table);
                input type="hidden" name="owner" value=(self.owner);
                input type="hidden" name="id" value=(self.id.as_deref().unwrap_or(""));
                div.form-grid {
                    @for field in &self.fields {
                        @let label = field.name.replace('_', " ");
                        @if field.kind == "BOOLEAN" {
                            label.field-group.field-toggle {
                                span.field-label{(label)}
                                span.check-row {
                                    input type="checkbox" name=(field.name) value="1" checked[field.value == "1"];
                                    span{"Enabled"}
                                }
                            }
                        } @else if field.kind == "JSON" {
                            label.field-group {
                                span.field-label{(label)}
                                input.field name=(field.name) value=(field.value) required;
                                small.field-hint{"JSON list of strings, e.g. [\"Rust\", \"SQL\"]"}
                            }
                        } @else if field.kind == "TEXT" {
                            label.field-group.span-2 {
                                span.field-label{(label)}
                                textarea.field name=(field.name) rows="3"{(field.value)}
                            }
                        } @else {
                            label.field-group {
                                span.field-label{(label)}
                                input.field name=(field.name) value=(field.value) required[field.required && field.name != "action_verb"];
                            }
                        }
                    }
                }
                div.form-actions.record-actions {
                    button.btn.btn-primary.btn-sm type="submit" {
                        (crate::ui::icon("save", "icon icon-xs"))
                        " Save record"
                    }
                    @if self.id.is_some() && self.section.table != ADVANCED.table {
                        button.btn.btn-danger.btn-sm type="submit" data-command="delete" formnovalidate data-confirm="Delete this record and any linked bullets?" {
                            (crate::ui::icon("x", "icon icon-xs"))
                            " Delete"
                        }
                    }
                }
            }
        }
    }
}
pub fn update(db: &Connection, f: &Form, delete: bool) -> Result<()> {
    let profile = crate::store::Profile::load(db)?;
    ensure!(!profile.id.is_empty(), "Save a profile first");
    let owner = val(f, "owner");
    let table = val(f, "table");
    let section = if table == "experience_bullets" {
        if db
            .prepare("SELECT 1 FROM work_experiences WHERE id=? AND candidate_id=?")?
            .exists([owner, &profile.id])?
        {
            bullets("experience_id")
        } else {
            ensure!(
                db.prepare("SELECT 1 FROM projects WHERE id=? AND candidate_id=?")?
                    .exists([owner, &profile.id])?,
                "Invalid parent"
            );
            bullets("project_id")
        }
    } else {
        ensure!(owner == profile.id, "Invalid profile");
        SECTIONS
            .into_iter()
            .chain([ADVANCED])
            .find(|s| s.table == table)
            .context("Invalid section")?
    };
    let id = val(f, "id");
    ensure!(
        table != ADVANCED.table || (!delete && id == owner),
        "Invalid operation"
    );
    if delete {
        ensure!(
            !id.is_empty()
                && db.execute(
                    &format!(
                        "DELETE FROM {} WHERE id=? AND {}=?",
                        section.table, section.owner
                    ),
                    [id, owner]
                )? == 1,
            "Record missing"
        );
        return Ok(());
    }
    let mut editor = Editor::load(db, section, owner, (!id.is_empty()).then(|| id.to_owned()))?;
    for field in &mut editor.fields {
        field.value = if field.kind == "BOOLEAN" {
            if f.contains_key(field.name) {
                "1"
            } else {
                "0"
            }
        } else {
            val(f, field.name)
        }
        .to_owned();
    }
    editor.save(db)
}
pub fn show(db: &Connection, owner: &str) -> Result<Markup> {
    Ok(html! {
        div.records-list {
            details.record-section {
                summary.record-summary {
                    span.record-summary-title{"Citizenship, salary and notice period"}
                    (crate::ui::icon("chevron-down", "icon icon-sm record-chevron"))
                }
                div.record-body {
                    (Editor::load(db, ADVANCED, owner, Some(owner.into()))?.markup())
                }
            }
            @for s in SECTIONS {
                details.record-section {
                    summary.record-summary {
                        span.record-summary-title{(s.table.replace('_', " "))}
                        (crate::ui::icon("chevron-down", "icon icon-sm record-chevron"))
                    }
                    div.record-body {
                        (list(db, s, owner)?)
                    }
                }
            }
        }
    })
}
fn list(db: &Connection, s: Section, owner: &str) -> Result<Markup> {
    let label = s.fields.split_whitespace().next().unwrap();
    let mut stmt = db.prepare(&format!(
        "SELECT id,{label} FROM {} WHERE {}=? ORDER BY rowid",
        s.table, s.owner
    ))?;
    let mut rows = stmt.query([owner])?;
    let mut items = Vec::new();
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let title: String = r.get(1)?;
        items.push(html! {
            details.record-item {
                summary.record-item-summary {
                    span.record-item-title{(title)}
                    (crate::ui::icon("chevron-down", "icon icon-sm record-chevron"))
                }
                div.record-item-body {
                    (Editor::load(db, s, owner, Some(id.clone()))?.markup())
                    @if matches!(s.table, "projects" | "work_experiences") {
                        div.record-subsection {
                            h3.record-subtitle{"Bullets"}
                            (list(db, bullets(if s.table == "projects" { "project_id" } else { "experience_id" }), &id)?)
                        }
                    }
                }
            }
        });
    }
    Ok(html! {
        div.record-items {
            @for item in items {
                (item)
            }
        }
        details.record-add {
            summary.record-add-summary {
                (crate::ui::icon("sparkles", "icon icon-xs"))
                span{"Add record"}
            }
            div.record-item-body {
                (Editor::load(db, s, owner, None)?.markup())
            }
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_sections_and_bullets_round_trip() -> Result<()> {
        let db = crate::store::open(std::path::Path::new(":memory:"))?;
        let mut p = crate::store::Profile {
            fields: [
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
            .map(String::from),
            ..Default::default()
        };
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
