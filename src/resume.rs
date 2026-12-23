//! Conservative, local suggestions. Only the reviewed profile form writes to SQLite.
use crate::Form;
use regex::Regex;
use std::collections::BTreeSet;

pub fn draft(text: &str) -> Form {
    let mut fields = Form::new();
    let email = Regex::new(r"(?i)[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}").unwrap();
    let phone = Regex::new(r"(?:\+?\d|\(\d)[0-9 ().-]{7,25}\d").unwrap();
    let links =
        Regex::new(r"(?i)(?:https?://)?(?:www\.)?(?:linkedin\.com/in/|github\.com/)[^\s|,;]+")
            .unwrap();
    if let Some(m) = email.find(text) {
        fields.insert("f1".into(), m.as_str().into());
    }
    for m in links.find_iter(text) {
        let link = m.as_str().trim_end_matches(['.', ')']);
        let key = if link.to_ascii_lowercase().contains("linkedin.com/") {
            "f7"
        } else {
            "f8"
        };
        let url = if link.contains("://") {
            link.into()
        } else {
            format!("https://{link}")
        };
        fields.entry(key.into()).or_insert(url);
    }
    let mut section = "";
    let mut summary = Vec::new();
    let mut skills = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, line) in text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
    {
        let (label, value) = line
            .split_once(':')
            .map(|(k, v)| (k.trim(), v.trim()))
            .unwrap_or((line, ""));
        let lower = label.to_lowercase();
        let mut content = line;
        match lower.as_str() {
            "summary" | "professional summary" | "profile" | "about me" | "objective" => {
                section = "summary";
                content = value;
            }
            "skills" | "technical skills" | "technologies" | "core competencies" => {
                section = "skills";
                content = value;
            }
            "experience"
            | "professional experience"
            | "work experience"
            | "work history"
            | "employment"
            | "education"
            | "projects"
            | "certifications"
            | "languages"
            | "references"
            | "awards" => {
                section = "other";
                continue;
            }
            "name" | "full name" | "city" | "state" | "country" | "portfolio" | "website"
                if !value.is_empty() && section.is_empty() =>
            {
                let key = match lower.as_str() {
                    "city" => "f3",
                    "state" => "f4",
                    "country" => "f5",
                    "portfolio" | "website" => "f9",
                    _ => "f0",
                };
                if key != "f9" || value.starts_with("https://") {
                    fields.insert(key.into(), value.into());
                }
                continue;
            }
            _ => {}
        }
        if i == 0
            && section.is_empty()
            && (2..=5).contains(&line.split_whitespace().count())
            && line
                .chars()
                .all(|c| c.is_alphabetic() || " '-.‐’".contains(c))
            && !matches!(lower.as_str(), "curriculum vitae" | "resume" | "résumé")
        {
            fields.insert("f0".into(), line.to_owned());
        }
        if section.is_empty() && i < 12 && !fields.contains_key("f2") {
            for m in phone.find_iter(line) {
                let n = m.as_str();
                if (10..=15).contains(&n.bytes().filter(u8::is_ascii_digit).count()) {
                    fields.insert("f2".into(), n.into());
                    break;
                }
            }
        }
        if content.is_empty() {
            continue;
        }
        if section == "summary" {
            summary.push(content);
        }
        if section == "skills" {
            let items = content.split_once(':').map_or(content, |(_, v)| v);
            for item in items.split([',', ';', '|', '•']) {
                let skill = item.trim().trim_start_matches("- ").trim();
                if !skill.is_empty()
                    && skill.len() <= 60
                    && skills.len() < 100
                    && seen.insert(skill.to_lowercase())
                {
                    skills.push(skill);
                }
            }
        }
    }
    if !skills.is_empty() {
        fields.insert("resume_keywords".into(), skills.join(", "));
    }
    if !summary.is_empty() {
        fields.insert("f10".into(), summary.join("\n"));
    }
    fields.insert("raw".into(), text.into());
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_only_reviewable_fields() {
        let fields=draft("Zoë Li\nzoe@example.com | +1 (555) 333-1234\nCity: Austin\nlinkedin.com/in/zoe | github.com/zoe\nSummary\nSystems engineer\nTechnical Skills: Rust, SQL, rust\nTools: Git | Docker\nExperience\n2019 - 2024");
        assert_eq!(fields["f0"], "Zoë Li");
        assert_eq!(fields["f1"], "zoe@example.com");
        assert_eq!(fields["f2"], "+1 (555) 333-1234");
        assert_eq!(fields["f3"], "Austin");
        assert_eq!(fields["f7"], "https://linkedin.com/in/zoe");
        assert_eq!(fields["f8"], "https://github.com/zoe");
        assert_eq!(fields["f10"], "Systems engineer");
        assert_eq!(fields["resume_keywords"], "Rust, SQL, Git, Docker");
        assert!(!fields.contains_key("f6"));
        assert_eq!(draft("Experience\n2020 - 2024").len(), 1);
    }
}
