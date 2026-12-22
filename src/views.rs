use crate::{discovery, partner, records, settings, store, val, Form};
use anyhow::{bail, Result};
use maud::{html, Markup};
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

fn input(key: &str, label: &str, value: impl ToString, kind: &str) -> Markup {
    html! {label{(label) input name=(key) type=(kind) value=(value.to_string());}}
}
fn check(key: &str, label: &str, on: bool) -> Markup {
    html! {label.check{input type="checkbox" name=(key) checked[on];(label)}}
}
fn hidden(key: &str, value: &str) -> Markup {
    html! {input type="hidden" name=(key) value=(value);}
}
fn button(action: &str, label: &str, id: &str) -> Markup {
    html! {button type="button" data-action=(action) data-id=(id){(label)}}
}
fn worker(op: &str, label: &str, id: &str) -> Markup {
    html! {button type="button" data-action="partner" data-op=(op) data-id=(id) data-confirm=[match op{"approve"=>Some("Submit this application through the connected worker?"),"start"=>Some("Start assisted form filling in the connected browser?"),"abort"=>Some("Abort this application?"),_=>None}]{(label)}}
}
fn file(kind: &str, label: &str, id: &str) -> Markup {
    html! {button type="button" data-action="artifact" data-kind=(kind) data-id=(id){(label)}}
}
fn page(f: &Form) -> i64 {
    val(f, "page")
        .parse::<i64>()
        .unwrap_or(0)
        .clamp(0, 1_000_000)
}
fn pager(n: i64, more: bool) -> Markup {
    html! {div.pager{button data-page=(n-1) disabled[n==0]{"Previous"}span{"Page "(n+1)}button data-page=(n+1) disabled[!more]{"Next"}}}
}
pub fn screen(db: &Connection, path: &Path, name: &str, f: &Form) -> Result<Markup> {
    let profile = store::Profile::load(db)?;
    let name = if name == "home" {
        if profile.id.is_empty() {
            "onboarding"
        } else {
            "dashboard"
        }
    } else {
        name
    };
    let (title, body) = match name {
        "dashboard" => ("Dashboard", dashboard(db)?),
        "jobs" => ("Jobs", jobs(db, f, false)?),
        "review" => (
            "Review",
            html! {h2{"Waiting for approval"}(history(db,f,"paused")?) h2{"Shortlisted jobs"}(jobs(db,f,true)?)},
        ),
        "applications" => ("Applications", history(db, f, "applications")?),
        "runs" => (
            "Runs",
            html! {div.actions{button data-view="runs"{"Refresh"} @if partner::enabled(){(worker("status","Browser status",""))(worker("launch","Launch browser",""))(worker("close","Close browser",""))}} (history(db,f,"runs")?)},
        ),
        "profile" | "onboarding" => (
            if profile.id.is_empty() {
                "Set up your profile"
            } else {
                "Profile"
            },
            profile_view(db, &profile)?,
        ),
        "settings" => ("Settings", preferences(db, path)?),
        _ => bail!("Unknown page"),
    };
    Ok(html! {section data-screen=(name){
    header{div{small.eyebrow{"PERSONAL WORKSPACE"}h1{(title)}}div.actions{button data-view="jobs" class="secondary"{"Search jobs"}button.primary data-action="discover"{"Discover jobs"}}}
    (body)
    }})
}
fn dashboard(db: &Connection) -> Result<Markup> {
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
    let jobs = count("SELECT count(*) FROM jobs")?;
    let ready = count("SELECT count(*) FROM jobs WHERE status='ready_to_apply'")?;
    let submitted =
        count("SELECT count(*) FROM applications WHERE status IN ('SUBMITTED','APPLIED')")?;
    let paused = count("SELECT count(*) FROM applications WHERE status='PAUSED_FOR_REVIEW'")?;
    let mut stmt =
        db.prepare("SELECT status,count(*) FROM jobs GROUP BY status ORDER BY count(*) DESC")?;
    let stages = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = db.prepare(
        "SELECT platform,count(*) FROM applications GROUP BY platform ORDER BY count(*) DESC",
    )?;
    let platforms = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let avg: f64 = db.query_row(
        "SELECT coalesce(avg(duration_seconds),0) FROM applications WHERE duration_seconds>0",
        [],
        |r| r.get(0),
    )?;
    let recent = store::jobs(
        db,
        &store::Filter {
            recent: true,
            ..Default::default()
        },
    )?;
    Ok(html! {
    div.metrics{
    @for (label,value,target) in [("Jobs found",jobs,"jobs"),("Shortlisted",ready,"review"),("Needs approval",paused,"review"),("Submitted",submitted,"applications")]{
    button.metric data-view=(target){span{(label)}strong{(value)}}
    }}
    div.columns{
    article.card{h2{"Recently discovered"}
    @if recent.is_empty(){div.empty{h3{"Your inbox is ready"}p{"Choose company boards in Settings, then select Discover jobs."}button data-view="settings"{"Choose boards"}}}
    @for j in recent.iter().take(6){button.row data-view="jobs" data-id=(j.id){strong{(j.title)} small{(j.company)" · "(j.location)}}}}
    div{article.card{h2{"Job stages"}
    @if stages.is_empty(){p{"No jobs yet."}}
    @for (name,n) in stages{div.line{span{(name.replace('_'," "))}b{(n)}}progress max=(jobs) value=(n){}}}
    article.card{h2{"Application activity"}
    @for (platform,n) in platforms{div.line{span{(platform)}b{(n)}}}
    p{(count("SELECT count(*) FROM applications WHERE status='FAILED'")?)" failed · "(count("SELECT count(*) FROM applications WHERE status IN ('BLOCKED','CAPTCHA_BLOCKED')")?)" blocked"}
    small{(format!("{avg:.0} seconds average duration"))}}}
    }
    })
}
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
    Ok(html! {
    form.toolbar data-action="filter"{
    input type="search" name="search" placeholder="Role, company or location" aria-label="Search jobs" value=(filter.search);
    @if !review{select name="status" aria-label="Job stage"{option value=""{"All stages"}@for s in ["discovered","filtered_out","scored","ready_to_apply","skipped","archived","applied","tailoring","applying"]{option value=(s) selected[filter.status==s]{(s.replace('_'," "))}}}}
    select name="source" aria-label="Source"{option value=""{"All boards"}@for p in discovery::PROVIDERS{option selected[filter.source==p]{(p)}}}
    input type="number" name="min" min="0" max="100" placeholder="Min score" aria-label="Minimum score" value=[(filter.min>0).then_some(filter.min)];
    (check("remote","Remote",filter.remote))(check("recent","Newest first",filter.recent))button.primary{"Filter"}
    }
    @if !id.is_empty(){(detail(db,id)?)}
    article.card.list{
    @if rows.is_empty(){div.empty{"No matching jobs."}}
    @for job in rows.iter().take(25){
    button.row data-detail=(job.id){
    div{strong{(job.title)}small{(job.company)" · "(job.location)" · "(job.source)" · "(job.date)}}
    span.badge{(job.status.replace('_'," "))}@if let Some(score)=job.score{b{(format!("{score:.0}%"))}}
    }}
    (pager(filter.page,rows.len()>25))
    }
    })
}
fn detail(db: &Connection, id: &str) -> Result<Markup> {
    let mut s=db.prepare("SELECT title,company,location,status,description_clean,match_reasons,salary_info FROM jobs WHERE id=?")?;
    let mut rows = s.query([id])?;
    let Some(r) = rows.next()? else {
        return Ok(html! {p{"Job no longer available"}});
    };
    let get = |i| r.get::<usize, String>(i);
    let status = get(3)?;
    let artifact=db.query_row("SELECT fact_check_status,cover_letter_text,cover_letter_pdf_path FROM tailored_resumes WHERE job_id=? ORDER BY created_at DESC LIMIT 1",[id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).optional()?;
    Ok(html! {
    article.card.detail{div.line{h2{(get(0)?)}button data-detail=""{"Close"}}p{(get(1)?)" · "(get(2)?)" · "(status.replace('_'," "))}
    @if let Some(salary)=r.get::<_,Option<String>>(6)?{p{(salary)}}
    div.actions{(button("open","Open posting",id))
    @if !matches!(status.as_str(),"applied"|"applying"|"tailoring"){
    @for (name,new) in [("Shortlist","ready_to_apply"),("Skip","skipped"),("Archive","archived"),("Restore","discovered"),("Record manual application","applied")]{
    @if status!=new&&(new!="applied"||status=="ready_to_apply"){
    button data-action="job" data-id=(id) data-old=(status) data-new=(new) data-confirm=[(new=="applied").then_some("Confirm that you already applied. This only changes local history.")]{(name)}
    }}
    @if partner::enabled(){(worker("tailor","Tailor résumé",id))@if status=="ready_to_apply"{(worker("start","Start assisted review",id))}}
    }}
    @if let Some((fact,letter,pdf))=artifact{p{"Fact check · "(fact)}div.actions{(file("resume","View résumé",id))@if pdf.is_some(){(file("letter","View letter",id))}}details{summary{"Cover letter"}pre{(letter)}}}
    @if get(5)?!="[]"{p{(get(5)?)}}
    pre.description{(get(4)?)}
    }
    })
}
fn history(db: &Connection, f: &Form, mode: &str) -> Result<Markup> {
    let audit = mode == "runs";
    let paused = mode == "paused";
    let n = if paused {
        val(f, "paused")
            .parse::<i64>()
            .unwrap_or_default()
            .clamp(0, 1_000_000)
    } else {
        page(f)
    };
    let sql = if audit {
        "SELECT id,event_type,severity,timestamp,message,entity_type,NULL,NULL FROM audit_logs ORDER BY timestamp DESC,rowid DESC LIMIT 26 OFFSET ?1"
    } else {
        "SELECT a.id,j.title||' · '||j.company,a.status,a.started_at,coalesce(a.failure_reason,a.confirmation_receipt,''),a.platform,a.screenshot_path,j.id FROM applications a JOIN jobs j ON j.id=a.job_id WHERE (?2='' OR a.status=?2) ORDER BY a.started_at DESC,a.rowid DESC LIMIT 26 OFFSET ?1"
    };
    let mut stmt = db.prepare(sql)?;
    let status = if paused {
        "PAUSED_FOR_REVIEW"
    } else {
        val(f, "status")
    };
    let mut rows = if audit {
        stmt.query([n * 25])?
    } else {
        stmt.query(rusqlite::params![n * 25, status])?
    };
    let mut count = 0;
    let mut parts = vec![];
    while let Some(row) = rows.next()? {
        count += 1;
        if count > 25 {
            break;
        }
        let col = |i| row.get::<usize, String>(i);
        let id = col(0)?;
        let state = col(2)?;
        let mut answers = vec![];
        if !audit {
            let mut q=db.prepare("SELECT question_text,answer_value,resolution_tier,confidence_score FROM qa_answers_audit WHERE application_id=? ORDER BY timestamp")?;
            answers = q
                .query_map([&id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, f64>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }
        let mut events = Vec::new();
        if !audit {
            let mut query = db.prepare(
                "SELECT timestamp, event_type, message FROM audit_logs
                 WHERE entity_type='application' AND entity_id=? ORDER BY timestamp, rowid",
            )?;
            events = query
                .query_map([&id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }
        parts.push(html!{
 details data-key=(id){summary{span.badge{(state)} " " (col(1)?) small{(col(3)?)" · "(col(5)?)}}
 p{(col(4)?)}
 @if !audit{
 @if !events.is_empty(){
 h3{"Timeline"}
 @for (time,stage,message) in events{
 div.answer{small{(time)" · "(stage)}p{(message)}}
 }}
 @for (question,answer,tier,score) in answers{div.answer{strong{(question)}p{(answer)}small{(tier)" · "(format!("{:.0}%",score*100.))}}}
 div.actions{button data-view="jobs" data-id=(col(7)?){"View job"}
 @if row.get::<_,Option<String>>(6)?.is_some(){(file("screenshot","View screenshot",&id))}
 @if state=="PAUSED_FOR_REVIEW"{
 @if partner::enabled(){(worker("approve","Approve and submit",&id))(worker("abort","Abort",&id))}
 @else{small{"Connect the application worker to approve or abort."}}
 }}
 }
 }});
    }
    Ok(html! {
    @if !paused&&!audit{
    div.actions{form.toolbar data-action="filter"{select name="status" aria-label="Status"{option value=""{"All applications"}@for s in ["SUBMITTED","APPLIED","QUEUED","PAUSED_FOR_REVIEW","FAILED","BLOCKED","CAPTCHA_BLOCKED","DISCARDED"]{option selected[status==s]{(s)}}}button{"Filter"}}(button("export","Export CSV",""))}}
    article.card{
    @if count==0{p{"No records in this view."}}
    @for p in parts{(p)}
    @if paused{ @if n>0{button data-paused=(n-1){"Previous reviews"}} @if count>25{button data-paused=(n+1){"More reviews"}} }
    @else{(pager(n,count>25))}
    }
    })
}
fn profile_view(db: &Connection, p: &store::Profile) -> Result<Markup> {
    Ok(html! {
    article.card{h2{"Personal information"}
    p{"Complete the first seven fields. Review imported text before saving."}
    form.grid data-action="profile"{
    @for (i,name) in store::PROFILE_FIELDS.iter().enumerate(){
    @if i==10{label.wide{"Summary" textarea name="f10" rows="5"{(p.fields[i])}}}
    @else{label{(name) input name=(format!("f{i}")) type=(if i==1{"email"}else{"text"}) value=(p.fields[i]) required[i<7];}}
    }
    label.wide{"Import résumé text into summary" input id="resume" type="file" accept=".pdf,.txt"; }
    (check("sponsor","Sponsorship needed",p.sponsor))(check("relocate","Willing to relocate",p.relocate))(check("remote","Remote only",p.remote))
    div.wide{button.primary{"Save profile"}}
    }}
    @if !p.id.is_empty(){h2{"Résumé and answers"}(records::show(db,&p.id)?)}
    })
}
fn preferences(db: &Connection, path: &Path) -> Result<Markup> {
    let s = settings::load(db)?;
    let boards = discovery::registry(db)?;
    Ok(html! {
    article.card{h2{"Discovery schedule"}
    form.grid data-action="settings"{
    (check("native_schedule","Check while open",s["native_schedule"]==true))
    (input("crawl_interval_minutes","Interval in minutes",&s["crawl_interval_minutes"],"number"))
    (input("crawl_max_companies_per_day","Companies per day",&s["crawl_max_companies_per_day"],"number"))
    h3.wide{"Application preferences"}
    @for (name,label) in [("global","Overall daily limit"),("ats","ATS daily limit"),("linkedin","LinkedIn daily limit")]{
    (input(name,label,&s["daily_caps"][name],"number"))}
    (input("company_cooldown_days","Company cooldown in days",&s["company_cooldown_days"],"number"))
    (input("start","Working day starts",s["working_hours"]["start"].as_str().unwrap_or("08:30"),"time"))
    (input("end","Working day ends",s["working_hours"]["end"].as_str().unwrap_or("18:30"),"time"))
    div.actions.wide{@for (i,day) in ["Mon","Tue","Wed","Thu","Fri","Sat","Sun"].iter().enumerate(){
    (check(&format!("day{i}"),day,s["working_hours"]["days"].as_array().is_some_and(|a|a.contains(&serde_json::json!(i)))))
    }}
    div.wide{button.primary{"Save preferences"}}}}
    article.card{h2{"Local data"}p{(path.display())}div.actions{(button("backup","Create database backup","")) (button("export","Export applications",""))}
    p{(if partner::enabled(){"Local worker configured. Confirm its status on Runs."}else{"Worker offline. Manual tracking and discovery are available."})}}
    article.card{h2{"Company boards · "(boards.len())}
    form.toolbar data-action="board"{
    input name="company" placeholder="Company" required;
    select name="provider" aria-label="Provider"{@for p in discovery::PROVIDERS{option{(p)}}}
    input name="token" placeholder="Board token" required;
    button.primary{"Add or update"}}
    input id="board-search" placeholder="Filter companies" type="search";
    @for b in boards{
    form.line data-action="board"{
    (hidden("company",b["company"].as_str().unwrap_or("")))
    strong{(b["company"].as_str().unwrap_or(""))}
    small{@for p in discovery::PROVIDERS{@if let Some(t)=b[discovery::token_key(p)].as_str(){(p)" / "(t)" "}}}
    button{(if b["enabled"]==false{"Enable"}else{"Disable"})}
    }}
    }
    })
}
