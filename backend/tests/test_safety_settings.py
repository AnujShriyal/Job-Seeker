"""Safety gates, persisted settings, and worker wiring tests."""

from __future__ import annotations

import asyncio
import sys
import uuid
from datetime import datetime, timezone
from pathlib import Path
from types import SimpleNamespace

import pytest
from starlette.background import BackgroundTasks

from app.api.routes.applications import start_application
from app.api.routes.health import get_health
from app.api.routes.settings import update_settings
from app.applier.adapters.linkedin import LinkedInAdapter
from app.applier.engine import ApplicationEngine
from app.config import get_settings
from app.errors import AppException
from app.llm import router as llm_router
from app.models.application import Application
from app.models.job import Job
from app.models.settings import AppSetting
from app.schemas.profile import CandidateProfileOut
from app.schemas.settings import DailyCaps, LLMSettings, SettingsUpdate, WorkingHours
from app.system_settings import DEFAULT_SETTINGS, load_settings, save_settings


def _clear_settings(db) -> None:
    db.query(AppSetting).filter(AppSetting.key == "system_settings").delete()
    db.commit()


@pytest.fixture
def isolated_settings(db_session):
    _clear_settings(db_session)
    try:
        yield db_session
    finally:
        _clear_settings(db_session)


def _job(db, company: str = "SafetyCo", url: str = "https://boards.greenhouse.io/acme/jobs/1") -> Job:
    job = Job(
        id=str(uuid.uuid4()),
        fingerprint=str(uuid.uuid4()),
        source="greenhouse",
        source_url=url,
        canonical_url=url,
        title="Backend Engineer",
        company=company,
        location="Remote",
        description_clean="Build Rust and Python services.",
        application_type="ats_direct",
        ats_provider="GREENHOUSE",
        application_url=url,
        status="ready_to_apply",
    )
    db.add(job)
    db.flush()
    return job


def _application(db, job: Job, status: str = "SUBMITTED", platform: str = "GREENHOUSE", app_id: str | None = None) -> Application:
    app = Application(
        id=app_id or str(uuid.uuid4()),
        job_id=job.id,
        platform=platform,
        submission_mode="ASSISTED_REVIEW",
        status=status,
        started_at=datetime.now(timezone.utc),
    )
    db.add(app)
    db.flush()
    return app


def test_health_uses_persisted_caps_and_schema_version(isolated_settings):
    db = isolated_settings
    data = dict(DEFAULT_SETTINGS)
    data["daily_caps"] = {"linkedin": 7, "ats": 9, "global": 11}
    save_settings(db, data)

    health = get_health(db)
    assert health.explicit_submission_mode
    assert health.version == "2.0.1"
    assert health.runtime is not None
    assert health.runtime.schema_version == "3a832ea95481"
    assert health.caps_today.linkedin.limit == 7
    assert health.caps_today.ats.limit == 9
    assert health.browser.running is False

    # Lane matching is case-insensitive and includes queued runs.
    job = _job(db, company="HealthCo")
    app = _application(db, job, status="QUEUED", platform="linkedin")
    db.commit()
    try:
        health = get_health(db)
        assert health.caps_today.linkedin.used == 1
        assert health.caps_today.ats.used == 0
    finally:
        db.delete(app)
        db.delete(job)
        db.commit()


def test_settings_update_persists_all_fields_and_validates(isolated_settings):
    db = isolated_settings
    result = update_settings(
        SettingsUpdate(
            mode="autonomous",
            autonomous_opt_in=True,
            linkedin_opt_in=True,
            linkedin_acknowledgment="I UNDERSTAND THE RISK",
            daily_caps=DailyCaps(linkedin=5, ats=8, global_=10),
            working_hours=WorkingHours(start="09:00", end="17:30", days=[0, 1, 2, 3, 4]),
            company_cooldown_days=21,
            crawl_interval_minutes=15,
            crawl_max_companies_per_day=33,
            native_schedule=True,
            llm=LLMSettings(
                provider="gemini",
                model="gemini-2.0-flash",
                model_strong="gemini-2.5-pro",
                monthly_budget_usd=20.0,
            ),
            inter_application_cooldown_min=[4, 9],
        ),
        db=db,
    )
    assert result.mode == "autonomous"
    assert result.autonomous_opt_in is True
    assert result.linkedin_opt_in is True
    assert result.daily_caps.linkedin == 5
    assert result.daily_caps.global_ == 10
    assert result.crawl_max_companies_per_day == 33
    assert result.llm.provider == "gemini"
    assert result.llm.model_strong == "gemini-2.5-pro"
    assert result.inter_application_cooldown_min == [4, 9]

    # Removing the autonomous opt-in downgrades the persisted mode.
    downgraded = update_settings(
        SettingsUpdate(autonomous_opt_in=False), db=db
    )
    assert downgraded.mode == "assisted"
    assert downgraded.autonomous_opt_in is False

    with pytest.raises(AppException) as exc:
        update_settings(
            SettingsUpdate(linkedin_opt_in=True, linkedin_acknowledgment="nope"),
            db=db,
        )
    assert exc.value.code == "linkedin_not_opted_in"

    with pytest.raises(AppException) as exc:
        update_settings(
            SettingsUpdate(working_hours=WorkingHours(start="18:00", end="09:00")),
            db=db,
        )
    assert exc.value.code == "validation_error"


def test_start_application_honors_persisted_mode(isolated_settings):
    db = isolated_settings
    data = dict(DEFAULT_SETTINGS)
    data["mode"] = "autonomous"
    data["autonomous_opt_in"] = True
    save_settings(db, data)

    job = _job(db, company="StartCo")
    linkedin_job = _job(
        db,
        company="LinkedInCo",
        url="https://www.linkedin.com/jobs/view/987654",
    )
    db.commit()
    ats = start_application(job.id, BackgroundTasks(), db=db)
    li = start_application(linkedin_job.id, BackgroundTasks(), db=db)
    try:
        ats_app = db.query(Application).filter(Application.id == ats.application_id).one()
        assert ats_app.submission_mode == "AUTONOMOUS"
        assert ats_app.platform == "GREENHOUSE"
        li_app = db.query(Application).filter(Application.id == li.application_id).one()
        assert li_app.platform == "LINKEDIN"
        assert li_app.submission_mode == "ASSISTED_REVIEW"
    finally:
        db.query(Application).filter(
            Application.id.in_([ats.application_id, li.application_id])
        ).delete(synchronize_session=False)
        db.query(Job).filter(Job.id.in_([job.id, linkedin_job.id])).delete(
            synchronize_session=False
        )
        db.commit()


@pytest.mark.asyncio
async def test_engine_safety_gates_follow_persisted_settings(isolated_settings, monkeypatch):
    db = isolated_settings
    monkeypatch.setenv("AUTOJOB_TEST_MODE", "1")
    engine = ApplicationEngine(db=db)
    settings = dict(DEFAULT_SETTINGS)
    settings["daily_caps"] = {"linkedin": 1, "ats": 1, "global": 2}
    settings["company_cooldown_days"] = 14
    settings["linkedin_opt_in"] = False
    settings["autonomous_opt_in"] = False
    save_settings(db, settings)

    job = _job(db)
    other_job = _job(db, company="OtherCo")
    db.commit()

    # Clean slate passes.
    engine.check_safety_gates(job, "GREENHOUSE")

    # ATS cap (1) is enforced from persisted settings.
    first_app = _application(db, other_job, status="SUBMITTED")
    db.commit()
    with pytest.raises(AppException) as exc:
        engine.check_safety_gates(job, "GREENHOUSE")
    assert exc.value.code == "ATS_CAP_REACHED"

    # Raising the ATS cap reveals the global cap (2).
    settings["daily_caps"]["ats"] = 5
    save_settings(db, settings)
    second_job = _job(db, company="ThirdCo")
    _application(db, second_job, status="SUBMITTED")
    db.commit()
    with pytest.raises(AppException) as exc:
        engine.check_safety_gates(job, "GREENHOUSE")
    assert exc.value.code == "DAILY_CAP_REACHED"

    # The current queued application is excluded from the cap count.
    db.query(Application).filter(
        Application.id.in_([first_app.id, *[a.id for a in db.query(Application).filter(Application.job_id == second_job.id).all()]])
    ).delete(synchronize_session=False)
    db.commit()
    settings["daily_caps"] = {"linkedin": 5, "ats": 5, "global": 1}
    save_settings(db, settings)
    current_id = str(uuid.uuid4())
    app = Application(
        id=current_id,
        job_id=job.id,
        platform="GREENHOUSE",
        submission_mode="ASSISTED_REVIEW",
        status="QUEUED",
    )
    db.add(app)
    db.commit()
    engine.check_safety_gates(job, "GREENHOUSE", exclude_application_id=current_id)
    with pytest.raises(AppException) as exc:
        engine.check_safety_gates(job, "GREENHOUSE")
    assert exc.value.code == "DAILY_CAP_REACHED"

    # Cooldown is enforced case-insensitively for the same company.
    settings["daily_caps"] = {"linkedin": 5, "ats": 5, "global": 50}
    save_settings(db, settings)
    same_company = _job(db, company="safetyco")
    _application(db, same_company, status="SUBMITTED")
    db.commit()
    with pytest.raises(AppException) as exc:
        engine.check_safety_gates(job, "GREENHOUSE")
    assert exc.value.code == "COOLDOWN_ACTIVE"

    # LinkedIn lane requires persisted opt-in, including URL detection.
    linkedin_job = _job(db, company="LinkedInCo", url="https://www.linkedin.com/jobs/view/123")
    settings["company_cooldown_days"] = 1
    save_settings(db, settings)
    with pytest.raises(AppException) as exc:
        engine.check_safety_gates(linkedin_job, "GREENHOUSE")
    assert exc.value.code == "LINKEDIN_NOT_OPTED_IN"
    settings["linkedin_opt_in"] = True
    save_settings(db, settings)
    engine.check_safety_gates(linkedin_job, "GREENHOUSE")

    # Working hours can be overridden and are read before submitting.
    monkeypatch.setattr("app.applier.engine.is_within_working_hours", lambda _db=None: False)
    with pytest.raises(AppException) as exc:
        engine.check_safety_gates(other_job, "GREENHOUSE")
    assert exc.value.code == "OUTSIDE_WORKING_HOURS"
    engine.check_safety_gates(other_job, "GREENHOUSE", override_working_hours=True)

    # Autonomous mode still requires the persisted opt-in.
    settings["autonomous_opt_in"] = False
    save_settings(db, settings)
    assert engine._autonomous_opt_in() is False
    settings["autonomous_opt_in"] = True
    settings["mode"] = "autonomous"
    save_settings(db, settings)
    assert engine._autonomous_opt_in() is True

    # Clean up this test's rows (teardown helper clears settings).
    db.query(Application).filter(Application.job_id.in_([
        job.id, other_job.id, second_job.id, same_company.id, linkedin_job.id
    ])).delete(synchronize_session=False)
    db.query(Job).filter(Job.id.in_([
        job.id, other_job.id, second_job.id, same_company.id, linkedin_job.id
    ])).delete(synchronize_session=False)
    db.commit()


@pytest.mark.asyncio
async def test_linkedin_adapter_accepts_persisted_opt_in(monkeypatch):
    settings = get_settings()
    monkeypatch.setattr(settings, "linkedin_opt_in", False)
    monkeypatch.setattr(
        "app.applier.adapters.linkedin.read_system_settings",
        lambda: {"linkedin_opt_in": True},
    )

    class FakePage:
        pass

    profile = CandidateProfileOut(
        id="cand-test",
        full_name="Ada Lovelace",
        email="ada@example.com",
        phone="+1 555-0100",
        city="London",
        state="UK",
        country="UK",
        work_authorization="U.S. Citizen",
        requires_sponsorship=False,
        requires_future_sponsorship=False,
        notice_period_weeks=2,
        willing_to_relocate=False,
        summary_baseline="Pioneer computer scientist.",
        skills=[],
        work_experiences=[],
        education=[],
        projects=[],
        certifications=[],
        qa=[],
    )
    result = await LinkedInAdapter().fill_and_submit(
        page=FakePage(),  # type: ignore[arg-type]
        profile=profile,
        resume_pdf_path=Path("data/resumes/default.pdf"),
    )
    assert result.status == "FAILED"
    assert "opt-in" not in (result.failure_reason or "").lower()


@pytest.mark.asyncio
async def test_llm_router_uses_persisted_model_and_budget(monkeypatch):
    seen = []

    from types import ModuleType

    FakeLiteLLM = ModuleType("litellm")
    FakeLiteLLM.api_key = None

    async def acompletion(**kwargs):
        seen.append(kwargs["model"])
        return SimpleNamespace(
            choices=[SimpleNamespace(message=SimpleNamespace(content="ok"))]
        )

    FakeLiteLLM.acompletion = acompletion
    FakeLiteLLM.completion_cost = lambda completion_response=None: 0.25

    monkeypatch.setitem(sys.modules, "litellm", FakeLiteLLM)
    monkeypatch.setattr(llm_router, "get_secret", lambda key: "test-key")
    monkeypatch.setattr(llm_router, "read_system_settings", lambda: {
        "llm": {
            "provider": "gemini",
            "model": "gemini-2.0-flash",
            "model_strong": "gemini-2.5-pro",
            "monthly_budget_usd": 5.0,
            "spend_this_month_usd": 1.0,
        }
    })
    spent = []
    monkeypatch.setattr(llm_router, "_record_spend", lambda cost: spent.append(cost))

    result = await llm_router.complete(llm_router.TaskKind.QA_ANSWER, [{"role": "user", "content": "hi"}])
    assert result == "ok"
    assert seen == ["gemini/gemini-2.0-flash"]
    assert spent == [0.25]

    monkeypatch.setattr(llm_router, "read_system_settings", lambda: {
        "llm": {
            "provider": "gemini",
            "model": "gemini-2.0-flash",
            "monthly_budget_usd": 5.0,
            "spend_this_month_usd": 5.0,
        }
    })
    assert await llm_router.complete(llm_router.TaskKind.QA_ANSWER, []) is None

    # A new month resets the persisted spend counter.
    monkeypatch.setattr(llm_router, "read_system_settings", lambda: {
        "llm": {
            "provider": "gemini",
            "model": "gemini-2.0-flash",
            "monthly_budget_usd": 5.0,
            "spend_this_month_usd": 5.0,
            "spend_month": "2000-01",
        }
    })
    assert await llm_router.complete(llm_router.TaskKind.QA_ANSWER, []) == "ok"
    assert len(seen) == 2


def test_explicit_assisted_request_overrides_autonomous_settings(isolated_settings):
    db = isolated_settings
    save_settings(db, dict(DEFAULT_SETTINGS, mode="autonomous", autonomous_opt_in=True))
    job = _job(db)
    job.match_score = 80
    db.commit()
    try:
        with pytest.raises(AppException):
            start_application(job.id, BackgroundTasks(), db=db, requested_mode="autonomous")
        job.match_score = 98
        db.commit()
        result = start_application(job.id, BackgroundTasks(), db=db, requested_mode="assisted")
        assert db.get(Application, result.application_id).submission_mode == "ASSISTED_REVIEW"
    finally:
        db.query(Application).filter(Application.job_id == job.id).delete()
        db.delete(job)
        db.commit()


@pytest.mark.asyncio
async def test_crawler_requires_explicit_worker_ownership(monkeypatch):
    from app import scheduler

    async def idle(*args):
        await asyncio.sleep(60)

    for name in ("crawl_loop", "match_loop", "apply_loop"):
        monkeypatch.setattr(scheduler, name, idle)
    monkeypatch.delenv("AUTOJOB_WORKER_DISCOVERY", raising=False)
    for expected in ("idle", "running"):
        try:
            scheduler.start_schedulers()
            assert scheduler.scheduler_state() == {
                "crawl": expected, "match": "running", "apply": "running"
            }
        finally:
            scheduler.stop_schedulers()
            await asyncio.sleep(0)
        monkeypatch.setenv("AUTOJOB_WORKER_DISCOVERY", "1")
