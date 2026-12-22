"""Application Orchestration Engine & State Machine (§7, §8, §12).

Manages state machine:
  QUEUED -> STARTING -> AUTOFILLING -> PAUSED_FOR_REVIEW -> SUBMITTED
  or FAILED, BLOCKED, CAPTCHA_BLOCKED, DISCARDED.
Enforces:
  Daily application caps (LinkedIn <= 25, ATS <= 40).
  14-day company cooldown.
  Working window (08:30-18:30 local).
"""

from __future__ import annotations

import asyncio
import logging
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Any

from sqlalchemy import func, select
from sqlalchemy.orm import Session

from app.applier.adapters import get_adapter_for_url
from app.applier.adapters.base import ApplicationSubmissionResult
from app.applier.runtime import get_browser_manager
from app.db import SessionLocal
from app.errors import AppException
from app.models.application import Application, QAAnswerAudit
from app.models.candidate import CandidateProfile
from app.models.job import Job
from app.schemas.profile import CandidateProfileOut
from app.system_settings import read_system_settings
from app.ws.telemetry import telemetry_hub

logger = logging.getLogger(__name__)

# In-memory registry of approval events for paused applications
_APPROVAL_EVENTS: dict[str, asyncio.Event] = {}


def get_approval_event(application_id: str) -> asyncio.Event:
    if application_id not in _APPROVAL_EVENTS:
        _APPROVAL_EVENTS[application_id] = asyncio.Event()
    return _APPROVAL_EVENTS[application_id]


def approve_application(application_id: str) -> bool:
    """Approve a paused application review run."""
    ev = _APPROVAL_EVENTS.get(application_id)
    if ev:
        ev.set()
        return True
    return False


def is_within_working_hours(db: Session | None = None) -> bool:
    """Check local time against the working-hours window from system_settings."""
    if os.getenv("AUTOJOB_TEST_MODE", "").lower() in ("1", "true", "yes"):
        return True

    cfg = read_system_settings(db).get("working_hours", {})
    start_s = str(cfg.get("start", "08:30"))
    end_s = str(cfg.get("end", "18:30"))
    raw_days = cfg.get("days", [0, 1, 2, 3, 4])
    try:
        days = {int(d) for d in raw_days}
    except (TypeError, ValueError):
        days = {0, 1, 2, 3, 4}

    now = datetime.now().astimezone()
    if now.weekday() not in days:
        return False
    return start_s <= now.strftime("%H:%M") <= end_s


class ApplicationEngine:
    """Orchestrates single-application runs with atomic gate checks."""

    def __init__(self, db: Session | None = None) -> None:
        self.db = db or SessionLocal()
        self._owns_session = db is None

    def close(self) -> None:
        if self._owns_session:
            self.db.close()

    def _settings(self) -> dict[str, Any]:
        return read_system_settings(self.db)

    def _autonomous_opt_in(self) -> bool:
        """Owner toggle lives in the system_settings row (UI writes there)."""
        from app.config import get_settings

        return bool(self._settings().get("autonomous_opt_in", False)) or bool(
            get_settings().autonomous_opt_in
        )

    def _linkedin_opt_in(self) -> bool:
        from app.config import get_settings

        return bool(self._settings().get("linkedin_opt_in", False)) or bool(
            get_settings().linkedin_opt_in
        )

    def check_safety_gates(
        self,
        job: Job,
        platform: str,
        override_working_hours: bool = False,
        exclude_application_id: str | None = None,
    ) -> None:
        """Atomically enforce caps, cooldown, working hours, and platform opt-ins."""
        cfg = self._settings()
        is_linkedin = "LINKEDIN" in (platform or "").upper() or "linkedin.com" in (
            job.application_url or job.job_url or ""
        ).lower()

        # 1. Working hours check
        if not override_working_hours and not is_within_working_hours(self.db):
            hours = cfg.get("working_hours", {})
            raise AppException(
                code="OUTSIDE_WORKING_HOURS",
                message=(
                    "Automated submissions only run during working hours "
                    f"({hours.get('start', '08:30')}-{hours.get('end', '18:30')} local)."
                ),
                status_code=400,
            )

        # 2. LinkedIn requires explicit persisted opt-in with typed acknowledgment.
        if is_linkedin and not self._linkedin_opt_in():
            raise AppException(
                code="LINKEDIN_NOT_OPTED_IN",
                message="LinkedIn automation requires explicit opt-in in Settings.",
                status_code=403,
            )

        # 3. Daily caps check (persisted Settings values; 0 means no applications).
        today_start = datetime.now(timezone.utc).replace(hour=0, minute=0, second=0, microsecond=0)
        active_statuses = ["SUBMITTED", "APPLIED", "PAUSED_FOR_REVIEW", "QUEUED", "STARTING", "AUTOFILLING"]
        def _count(lane: str) -> int:
            stmt = select(func.count(Application.id)).where(
                Application.started_at >= today_start,
                Application.status.in_(active_statuses),
            )
            if exclude_application_id:
                stmt = stmt.where(Application.id != exclude_application_id)
            if lane == "linkedin":
                stmt = stmt.where(func.upper(Application.platform).contains("LINKEDIN"))
            elif lane == "ats":
                stmt = stmt.where(~func.upper(Application.platform).contains("LINKEDIN"))
            return self.db.execute(stmt).scalar() or 0

        caps = cfg.get("daily_caps", {})
        global_cap = max(0, int(caps.get("global", 20)))
        if _count("all") >= global_cap:
            raise AppException(
                code="DAILY_CAP_REACHED",
                message=f"Daily application cap of {global_cap} reached.",
                status_code=400,
            )

        if is_linkedin:
            li_cap = max(0, int(caps.get("linkedin", 25)))
            if _count("linkedin") >= li_cap:
                raise AppException(
                    code="LINKEDIN_CAP_REACHED",
                    message=f"LinkedIn daily safety limit of {li_cap} reached.",
                    status_code=400,
                )
        else:
            ats_cap = max(0, int(caps.get("ats", 40)))
            if _count("ats") >= ats_cap:
                raise AppException(
                    code="ATS_CAP_REACHED",
                    message=f"ATS daily safety limit of {ats_cap} reached.",
                    status_code=400,
                )

        # 4. Company cooldown from persisted settings.
        cooldown_days = max(1, int(cfg.get("company_cooldown_days", 14)))
        cutoff = datetime.now(timezone.utc) - timedelta(days=cooldown_days)
        recent_app = self.db.execute(
            select(Application.id).join(Job, Application.job_id == Job.id).where(
                func.lower(Job.company) == (job.company or "").lower(),
                Application.started_at >= cutoff,
                Application.status.in_(["SUBMITTED", "APPLIED", "PAUSED_FOR_REVIEW"]),
            )
        ).first()
        if recent_app:
            raise AppException(
                code="COOLDOWN_ACTIVE",
                message=f"{cooldown_days}-day company cooldown active for {job.company}.",
                status_code=400,
            )

    async def execute_application(
        self,
        application_id: str,
        override_working_hours: bool = False,
        fast_mode: bool = False,
    ) -> ApplicationSubmissionResult:
        """Run the end-to-end automation for an application."""
        app_record = self.db.query(Application).filter(Application.id == application_id).first()
        if not app_record:
            raise AppException(code="APPLICATION_NOT_FOUND", message="Application record not found", status_code=404)
        if app_record.status != "QUEUED":
            raise AppException(
                code="INVALID_STATE",
                message=f"Application {application_id} is {app_record.status}, not QUEUED",
                status_code=409,
            )

        job = self.db.query(Job).filter(Job.id == app_record.job_id).first()
        if not job:
            raise AppException(code="JOB_NOT_FOUND", message="Job not found", status_code=404)

        # Load profile
        profile_db = self.db.query(CandidateProfile).first()
        if not profile_db:
            raise AppException(code="PROFILE_NOT_CONFIGURED", message="Candidate profile not configured", status_code=400)
        profile_out = CandidateProfileOut.model_validate(profile_db)

        # Enforce safety gates. A gate refusal fails the queued row instead of
        # leaving it in the queue for the scheduler to retry forever.
        try:
            self.check_safety_gates(
                job,
                app_record.platform,
                override_working_hours=override_working_hours,
                exclude_application_id=app_record.id,
            )
        except AppException as exc:
            app_record.status = "FAILED"
            app_record.failure_stage = "SAFETY_GATE"
            app_record.failure_reason = f"{exc.code}: {exc.message}"
            app_record.completed_at = datetime.now(timezone.utc)
            self.db.commit()
            raise

        start_time = datetime.now(timezone.utc)
        app_record.status = "STARTING"
        job.status = "applying"
        self.db.commit()

        await telemetry_hub.broadcast({
            "event": "APPLICATION_STATUS_CHANGED",
            "application_id": app_record.id,
            "job_id": job.id,
            "status": "STARTING",
            "stage": "INITIAL_LOAD",
        })

        browser_manager = get_browser_manager()
        page = None
        try:
            page = await browser_manager.new_page()
            app_url = job.application_url or job.job_url or "http://localhost:8000/mock_ats/index.html"
            logger.info("ApplicationEngine: Navigating to %s", app_url)
            await page.goto(app_url, timeout=30000)

            app_record.status = "AUTOFILLING"
            self.db.commit()
            await telemetry_hub.broadcast({
                "event": "APPLICATION_STATUS_CHANGED",
                "application_id": app_record.id,
                "job_id": job.id,
                "status": "AUTOFILLING",
                "stage": "CONTACT_FIELDS",
            })

            # Select adapter
            html_content = await page.content()
            adapter = get_adapter_for_url(app_url, html_content)
            logger.info("Using adapter: %s for %s", adapter.platform_name, app_url)

            # Autonomous Mode Gate (§7.2)
            # Requires: non-LinkedIn ATS + score >= 95 + explicit opt-in + 100% deterministic QA
            effective_mode = "ASSISTED_REVIEW"
            if (
                app_record.submission_mode == "AUTONOMOUS"
                and self._autonomous_opt_in()
                and adapter.platform_name != "LINKEDIN"
                and (job.match_score or 0) >= 95
            ):
                effective_mode = "AUTONOMOUS"
                logger.info("Application %s qualified for AUTONOMOUS submission mode.", app_record.id)
            else:
                effective_mode = "ASSISTED_REVIEW"

            # Tailored resume path: use the job's latest tailored artifact (D1/D3)
            resume_path = None
            cover_letter_text = None
            latest_resume = None
            for tr in sorted(
                job.tailored_resumes, key=lambda t: t.created_at or datetime.min, reverse=True
            ):
                latest_resume = tr
                break
            if latest_resume is not None and latest_resume.resume_pdf_path:
                candidate_path = Path(latest_resume.resume_pdf_path)
                if not candidate_path.is_absolute():
                    candidate_path = Path.cwd() / candidate_path
                if candidate_path.is_file():
                    resume_path = candidate_path
                    logger.info("Application %s: using tailored resume %s", app_record.id, candidate_path)
            if latest_resume is not None:
                cover_letter_text = latest_resume.cover_letter_text

            approval_event = get_approval_event(app_record.id) if effective_mode == "ASSISTED_REVIEW" else None

            # Callback for QA answering telemetry + autonomous safety check
            def on_qa(qa_data: dict[str, Any]) -> None:
                nonlocal effective_mode, approval_event
                # Autonomous mode requires 100% deterministic answers with 1.0 confidence
                if effective_mode == "AUTONOMOUS":
                    if qa_data.get("resolution_tier") != "DETERMINISTIC" or qa_data.get("confidence_score", 0.0) < 1.0:
                        logger.warning("Downgrading to ASSISTED_REVIEW: non-deterministic QA answer encountered.")
                        effective_mode = "ASSISTED_REVIEW"
                        approval_event = get_approval_event(app_record.id)

                asyncio.create_task(
                    telemetry_hub.broadcast({
                        "event": "QA_ANSWERED",
                        "application_id": app_record.id,
                        "question": qa_data["question_text"],
                        "answer": qa_data["answer_value"],
                        "tier": qa_data["resolution_tier"],
                        "confidence": qa_data["confidence_score"],
                    })
                )

            # If Assisted Review, prepare HITL notification task when review step is reached
            if effective_mode == "ASSISTED_REVIEW":
                async def notify_hitl_pause() -> None:
                    # Polling page to see if review step is reached
                    for _ in range(60):
                        await asyncio.sleep(0.5)
                        if effective_mode != "ASSISTED_REVIEW":
                            return
                        if await page.locator("#step-review, .review-step, [data-test='step-review']").count() > 0:
                            app_record.status = "PAUSED_FOR_REVIEW"
                            self.db.commit()
                            await telemetry_hub.broadcast({
                                "event": "APPLICATION_STATUS_CHANGED",
                                "application_id": app_record.id,
                                "job_id": job.id,
                                "status": "PAUSED_FOR_REVIEW",
                                "stage": "REVIEW_STEP",
                            })
                            await telemetry_hub.broadcast({
                                "event": "HITL_REVIEW_REQUIRED",
                                "application_id": app_record.id,
                                "job_id": job.id,
                                "company": job.company,
                                "title": job.title,
                            })
                            break
                asyncio.create_task(notify_hitl_pause())

            result = await adapter.fill_and_submit(
                page=page,
                profile=profile_out,
                resume_pdf_path=resume_path,
                cover_letter=cover_letter_text,
                submission_mode=effective_mode,
                approval_event=approval_event,
                on_qa_answered=on_qa,
                fast_mode=fast_mode,
            )

            # Update DB with result
            end_time = datetime.now(timezone.utc)
            duration = int((end_time - start_time).total_seconds())

            app_record.status = result.status
            app_record.completed_at = end_time if result.status in ("SUBMITTED", "FAILED", "DISCARDED") else None
            app_record.duration_seconds = duration
            app_record.confirmation_receipt = result.confirmation_receipt
            app_record.screenshot_path = result.screenshot_path
            app_record.failure_stage = result.failure_stage
            app_record.failure_reason = result.failure_reason

            if result.status == "SUBMITTED":
                job.status = "applied"
            elif result.status == "FAILED":
                job.status = "failed"

            # Save QA audit records
            for rec in result.qa_audit_records:
                audit = QAAnswerAudit(
                    application_id=app_record.id,
                    question_text=rec["question_text"],
                    answer_value=str(rec["answer_value"]),
                    resolution_tier=rec["resolution_tier"],
                    confidence_score=rec["confidence_score"],
                    user_verified=rec.get("user_verified", False),
                )
                self.db.add(audit)

            self.db.commit()

            await telemetry_hub.broadcast({
                "event": "APPLICATION_STATUS_CHANGED",
                "application_id": app_record.id,
                "job_id": job.id,
                "status": result.status,
                "receipt": result.confirmation_receipt,
            })

            return result

        except Exception as e:
            logger.error("Application execution crashed: %s", e)
            app_record.status = "FAILED"
            app_record.failure_stage = "FINAL_SUBMIT"
            app_record.failure_reason = str(e)
            job.status = "failed"
            self.db.commit()
            return ApplicationSubmissionResult(
                status="FAILED",
                failure_stage="FINAL_SUBMIT",
                failure_reason=str(e),
            )
        finally:
            if page:
                try:
                    await page.close()
                except Exception:
                    pass
