"""Settings routes for JobSeeker (A7.6)."""

from __future__ import annotations

import re
from fastapi import APIRouter, Depends, status
from sqlalchemy.orm import Session

from app.api.deps import get_db
from app.errors import AppException
from app.schemas.settings import (
    DailyCaps,
    LLMKeyRequest,
    LLMSettings,
    PlatformOptInRequest,
    SettingsOut,
    SettingsUpdate,
    WorkingHours,
)
from app.secrets import set_secret
from app.system_settings import (
    DEFAULT_SETTINGS,
    load_settings as _load_settings,
    save_settings as _save_settings,
)

router = APIRouter(prefix="/settings", tags=["settings"])

# Re-exported for compatibility with modules/tests importing these names.
DEFAULT_SETTINGS = DEFAULT_SETTINGS


def load_settings(db: Session) -> dict:
    return _load_settings(db, create=True)


def save_settings(db: Session, data: dict) -> None:
    _save_settings(db, data)


def _to_out(data: dict) -> SettingsOut:
    return SettingsOut(
        mode=data.get("mode", "assisted"),
        autonomous_opt_in=bool(data.get("autonomous_opt_in", False)),
        linkedin_opt_in=bool(data.get("linkedin_opt_in", False)),
        daily_caps=DailyCaps(**data.get("daily_caps", {})),
        working_hours=WorkingHours(**data.get("working_hours", {})),
        company_cooldown_days=int(data.get("company_cooldown_days", 14)),
        crawl_interval_minutes=int(data.get("crawl_interval_minutes", 5)),
        crawl_max_companies_per_day=int(data.get("crawl_max_companies_per_day", 50)),
        native_schedule=bool(data.get("native_schedule", False)),
        llm=LLMSettings(**data.get("llm", {})),
        inter_application_cooldown_min=data.get("inter_application_cooldown_min", [3, 8]),
    )


@router.get("", response_model=SettingsOut)
def get_settings(db: Session = Depends(get_db)) -> SettingsOut:
    return _to_out(load_settings(db))


@router.post("", response_model=SettingsOut)
def update_settings(payload: SettingsUpdate, db: Session = Depends(get_db)) -> SettingsOut:
    data = load_settings(db)
    if payload.mode is not None:
        mode = payload.mode.lower().strip()
        if mode not in {"assisted", "autonomous"}:
            raise AppException(
                code="validation_error",
                message="mode must be 'assisted' or 'autonomous'",
                status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            )
        data["mode"] = mode
    if payload.autonomous_opt_in is not None:
        data["autonomous_opt_in"] = payload.autonomous_opt_in
    if payload.linkedin_opt_in is not None:
        if payload.linkedin_opt_in:
            if payload.linkedin_acknowledgment != "I UNDERSTAND THE RISK":
                raise AppException(
                    code="linkedin_not_opted_in",
                    message="Must provide exact acknowledgment phrase 'I UNDERSTAND THE RISK'",
                    status_code=status.HTTP_403_FORBIDDEN,
                )
            data["linkedin_opt_in"] = True
        else:
            data["linkedin_opt_in"] = False
    if payload.daily_caps is not None:
        data["daily_caps"] = payload.daily_caps.model_dump(by_alias=True)
    if payload.working_hours is not None:
        hours = payload.working_hours.model_dump()
        hhmm = re.compile(r"^([01][0-9]|2[0-3]):[0-5][0-9]$")
        if not hhmm.match(str(hours.get("start", ""))) or not hhmm.match(str(hours.get("end", ""))):
            raise AppException(
                code="validation_error",
                message="working_hours.start/end must be HH:MM",
                status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            )
        if hours["start"] >= hours["end"]:
            raise AppException(
                code="validation_error",
                message="working_hours.end must be after working_hours.start",
                status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            )
        if any(int(d) not in range(7) for d in hours.get("days", [])):
            raise AppException(
                code="validation_error",
                message="working_hours.days must contain weekday numbers 0-6",
                status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            )
        data["working_hours"] = hours
    if payload.company_cooldown_days is not None:
        data["company_cooldown_days"] = payload.company_cooldown_days
    if payload.crawl_interval_minutes is not None:
        data["crawl_interval_minutes"] = payload.crawl_interval_minutes
    if payload.crawl_max_companies_per_day is not None:
        data["crawl_max_companies_per_day"] = payload.crawl_max_companies_per_day
    if payload.native_schedule is not None:
        data["native_schedule"] = payload.native_schedule
    if payload.llm is not None:
        existing_llm = dict(data.get("llm", {}))
        existing_llm.update(payload.llm.model_dump(exclude_unset=True))
        llm = LLMSettings(**existing_llm)
        if not llm.provider.strip() or not llm.model.strip() or not llm.model_strong.strip():
            raise AppException(
                code="validation_error",
                message="LLM provider and model names cannot be empty",
                status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            )
        llm_data = llm.model_dump()
        # Spend metadata is owned by the LLM router, not the settings form.
        llm_data["spend_month"] = existing_llm.get("spend_month", "")
        data["llm"] = llm_data
    if payload.inter_application_cooldown_min is not None:
        cooldown = [int(v) for v in payload.inter_application_cooldown_min]
        if (
            len(cooldown) != 2
            or min(cooldown) < 0
            or cooldown[0] > cooldown[1]
        ):
            raise AppException(
                code="validation_error",
                message="inter_application_cooldown_min must be [min, max] seconds",
                status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
            )
        data["inter_application_cooldown_min"] = cooldown

    # Autonomous mode cannot be persisted without the explicit owner opt-in.
    if data.get("mode") == "autonomous" and not data.get("autonomous_opt_in", False):
        data["mode"] = "assisted"

    save_settings(db, data)
    return _to_out(load_settings(db))


@router.post("/platform-optin", response_model=SettingsOut)
def platform_optin(payload: PlatformOptInRequest, db: Session = Depends(get_db)) -> SettingsOut:
    if payload.platform.lower() != "linkedin":
        raise AppException(
            code="validation_error",
            message=f"Unknown platform for opt-in: {payload.platform}",
            status_code=status.HTTP_400_BAD_REQUEST,
        )
    if payload.acknowledgment != "I UNDERSTAND THE RISK":
        raise AppException(
            code="linkedin_not_opted_in",
            message="Must provide exact acknowledgment phrase 'I UNDERSTAND THE RISK'",
            status_code=status.HTTP_403_FORBIDDEN,
        )

    data = load_settings(db)
    data["linkedin_opt_in"] = True
    save_settings(db, data)
    return _to_out(load_settings(db))


@router.post("/llm-key", status_code=status.HTTP_200_OK)
def set_llm_key(payload: LLMKeyRequest) -> dict:
    if not payload.api_key or not payload.api_key.strip():
        raise AppException(
            code="validation_error",
            message="API key cannot be empty",
            status_code=status.HTTP_422_UNPROCESSABLE_ENTITY,
        )
    set_secret("LLM_API_KEY", payload.api_key.strip())
    return {"status": "ok"}
