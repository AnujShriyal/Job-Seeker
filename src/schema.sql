CREATE TABLE alembic_version (version_num VARCHAR(32) NOT NULL PRIMARY KEY);
INSERT INTO alembic_version VALUES ('3a832ea95481');

CREATE TABLE app_settings (
    "key" VARCHAR NOT NULL,
    "value" JSON NOT NULL,
    "updated_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    PRIMARY KEY (key)
);

CREATE TABLE audit_logs (
    "id" VARCHAR NOT NULL,
    "entity_type" VARCHAR NOT NULL,
    "entity_id" VARCHAR,
    "event_type" VARCHAR NOT NULL,
    "severity" VARCHAR NOT NULL,
    "message" TEXT NOT NULL,
    "details" JSON NOT NULL,
    "timestamp" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    PRIMARY KEY (id)
);
CREATE INDEX idx_audit_logs_timestamp ON audit_logs(timestamp);

CREATE TABLE candidate_profiles (
    "id" VARCHAR NOT NULL,
    "full_name" VARCHAR NOT NULL,
    "email" VARCHAR NOT NULL,
    "phone" VARCHAR NOT NULL,
    "city" VARCHAR NOT NULL,
    "state" VARCHAR NOT NULL,
    "country" VARCHAR NOT NULL,
    "postal_code" VARCHAR,
    "linkedin_url" TEXT,
    "github_url" TEXT,
    "portfolio_url" TEXT,
    "citizenship" JSON NOT NULL,
    "work_authorization" VARCHAR NOT NULL,
    "requires_sponsorship" BOOLEAN NOT NULL,
    "requires_future_sponsorship" BOOLEAN NOT NULL,
    "target_salary_min" INTEGER,
    "target_salary_desired" INTEGER,
    "notice_period_weeks" INTEGER NOT NULL,
    "willing_to_relocate" BOOLEAN NOT NULL,
    "summary_baseline" TEXT NOT NULL,
    "target_preferences" JSON NOT NULL,
    "created_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updated_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    PRIMARY KEY (id),
    UNIQUE (email)
);

CREATE TABLE jobs (
    "id" VARCHAR NOT NULL,
    "fingerprint" VARCHAR NOT NULL,
    "source" VARCHAR NOT NULL,
    "source_job_id" VARCHAR,
    "source_url" TEXT NOT NULL,
    "canonical_url" TEXT NOT NULL,
    "title" VARCHAR NOT NULL,
    "company" VARCHAR NOT NULL,
    "company_domain" VARCHAR,
    "company_logo_url" TEXT,
    "location" VARCHAR NOT NULL,
    "workplace_type" VARCHAR NOT NULL,
    "country" VARCHAR,
    "salary_info" TEXT,
    "employment_type" VARCHAR,
    "experience_level" VARCHAR,
    "skills_required" JSON NOT NULL,
    "description_raw" TEXT,
    "description_clean" TEXT NOT NULL,
    "application_type" VARCHAR NOT NULL,
    "ats_provider" VARCHAR NOT NULL,
    "application_url" TEXT NOT NULL,
    "date_posted" DATETIME,
    "date_discovered" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "status" VARCHAR NOT NULL,
    "match_score" FLOAT,
    "match_reasons" JSON NOT NULL,
    "metadata" JSON NOT NULL,
    PRIMARY KEY (id),
    UNIQUE (fingerprint)
);
CREATE INDEX idx_jobs_company ON jobs(company);
CREATE INDEX idx_jobs_fingerprint ON jobs(fingerprint);
CREATE INDEX idx_jobs_match_score ON jobs(match_score);
CREATE INDEX idx_jobs_status ON jobs(status);

CREATE TABLE certifications (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "name" VARCHAR NOT NULL,
    "issuing_organization" VARCHAR NOT NULL,
    "issue_date" VARCHAR NOT NULL,
    "expiration_date" VARCHAR,
    "credential_id" VARCHAR,
    "verification_url" TEXT,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_certifications_candidate ON certifications(candidate_id);

CREATE TABLE education (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "institution" VARCHAR NOT NULL,
    "degree" VARCHAR NOT NULL,
    "field_of_study" VARCHAR NOT NULL,
    "start_date" VARCHAR NOT NULL,
    "end_date" VARCHAR,
    "gpa" VARCHAR,
    "honors" JSON NOT NULL,
    "relevant_coursework" JSON NOT NULL,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_education_candidate ON education(candidate_id);

CREATE TABLE projects (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "name" VARCHAR NOT NULL,
    "role" VARCHAR NOT NULL,
    "repo_url" TEXT,
    "live_url" TEXT,
    "start_date" VARCHAR,
    "end_date" VARCHAR,
    "technologies" JSON NOT NULL,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_projects_candidate ON projects(candidate_id);

CREATE TABLE qa_knowledge_base (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "category" VARCHAR NOT NULL,
    "question_canonical" VARCHAR NOT NULL,
    "question_patterns" JSON NOT NULL,
    "answer_value" TEXT NOT NULL,
    "answer_type" VARCHAR NOT NULL,
    "source" VARCHAR NOT NULL,
    "confidence_score" FLOAT NOT NULL,
    "created_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_qa_candidate ON qa_knowledge_base(candidate_id);

CREATE TABLE resume_import_drafts (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR,
    "file_name" VARCHAR NOT NULL,
    "parsed_json" JSON NOT NULL,
    "status" VARCHAR NOT NULL,
    "created_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "expires_at" DATETIME,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_import_drafts_status ON resume_import_drafts(status);

CREATE TABLE skills (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "canonical_name" VARCHAR NOT NULL,
    "category" VARCHAR NOT NULL,
    "proficiency" VARCHAR NOT NULL,
    "years_of_experience" FLOAT NOT NULL,
    "last_used_year" INTEGER NOT NULL,
    "aliases" JSON NOT NULL,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_skills_candidate ON skills(candidate_id);

CREATE TABLE tailored_resumes (
    "id" VARCHAR NOT NULL,
    "job_id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "selected_bullet_ids" JSON NOT NULL,
    "tailored_summary" TEXT NOT NULL,
    "skills_ordering" JSON NOT NULL,
    "typst_source" TEXT NOT NULL,
    "resume_pdf_path" TEXT NOT NULL,
    "cover_letter_text" TEXT NOT NULL,
    "cover_letter_pdf_path" TEXT,
    "cover_letter_tone" VARCHAR NOT NULL,
    "fact_check_status" VARCHAR NOT NULL,
    "created_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_tailored_job ON tailored_resumes(job_id);

CREATE TABLE work_experiences (
    "id" VARCHAR NOT NULL,
    "candidate_id" VARCHAR NOT NULL,
    "company_name" VARCHAR NOT NULL,
    "company_url" TEXT,
    "role_title" VARCHAR NOT NULL,
    "location" VARCHAR NOT NULL,
    "location_type" VARCHAR NOT NULL,
    "start_date" VARCHAR NOT NULL,
    "end_date" VARCHAR,
    "is_current" BOOLEAN NOT NULL,
    "technologies" JSON NOT NULL,
    FOREIGN KEY (candidate_id) REFERENCES candidate_profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_work_exp_candidate ON work_experiences(candidate_id);

CREATE TABLE applications (
    "id" VARCHAR NOT NULL,
    "job_id" VARCHAR NOT NULL,
    "tailored_resume_id" VARCHAR,
    "platform" VARCHAR NOT NULL,
    "submission_mode" VARCHAR NOT NULL,
    "status" VARCHAR NOT NULL,
    "started_at" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "completed_at" DATETIME,
    "duration_seconds" INTEGER,
    "confirmation_receipt" TEXT,
    "screenshot_path" TEXT,
    "failure_stage" VARCHAR,
    "failure_reason" TEXT,
    FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE,
    FOREIGN KEY (tailored_resume_id) REFERENCES tailored_resumes(id) ON DELETE SET NULL,
    PRIMARY KEY (id)
);
CREATE INDEX idx_applications_job ON applications(job_id);
CREATE INDEX idx_applications_status ON applications(status);

CREATE TABLE experience_bullets (
    "id" VARCHAR NOT NULL,
    "experience_id" VARCHAR,
    "project_id" VARCHAR,
    "raw_text" TEXT NOT NULL,
    "action_verb" VARCHAR NOT NULL,
    "skills_used" JSON NOT NULL,
    "metrics_quantified" JSON NOT NULL,
    "domain_tags" JSON NOT NULL,
    "verified" BOOLEAN NOT NULL,
    "priority_score" FLOAT NOT NULL,
    FOREIGN KEY (experience_id) REFERENCES work_experiences(id) ON DELETE CASCADE,
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_bullets_exp ON experience_bullets(experience_id);
CREATE INDEX idx_bullets_project ON experience_bullets(project_id);

CREATE TABLE qa_answers_audit (
    "id" VARCHAR NOT NULL,
    "application_id" VARCHAR NOT NULL,
    "question_text" TEXT NOT NULL,
    "answer_value" TEXT NOT NULL,
    "resolution_tier" VARCHAR NOT NULL,
    "confidence_score" FLOAT NOT NULL,
    "user_verified" BOOLEAN NOT NULL,
    "timestamp" DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL,
    FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE,
    PRIMARY KEY (id)
);
CREATE INDEX idx_qa_audit_app ON qa_answers_audit(application_id);
