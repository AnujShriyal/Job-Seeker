"""Persisted system settings shared with the Rust desktop app.

The ``system_settings`` row in ``app_settings`` may be written either by
SQLAlchemy (a JSON string) or by the Rust desktop (a JSON string containing a
JSON string because SQLAlchemy's JSON column double-encodes legacy values).
This module normalizes both layouts and merges defaults for missing keys.
"""

from __future__ import annotations

import copy
import json
from typing import Any, Optional

from sqlalchemy.orm import Session

DEFAULT_SETTINGS: dict[str, Any] = {
    "native_schedule": False,
    "mode": "assisted",
    "autonomous_opt_in": False,
    "linkedin_opt_in": False,
    "daily_caps": {"linkedin": 25, "ats": 40, "global": 20},
    "working_hours": {"start": "08:30", "end": "18:30", "days": [0, 1, 2, 3, 4]},
    "company_cooldown_days": 14,
    "crawl_interval_minutes": 5,
    "crawl_max_companies_per_day": 50,
    "llm": {
        "provider": "openai",
        "model": "gpt-4o-mini",
        "model_strong": "gpt-4o",
        "monthly_budget_usd": 30.0,
        "spend_this_month_usd": 0.0,
        "spend_month": "",
    },
    "inter_application_cooldown_min": [3, 8],
}


def _decode(value: Any) -> dict[str, Any]:
    """Decode the raw JSON column value, unwrapping the Rust double encoding."""
    current = value
    for _ in range(2):
        if isinstance(current, str):
            try:
                current = json.loads(current)
            except (TypeError, ValueError):
                return {}
        else:
            break
    return current if isinstance(current, dict) else {}


def _merge(defaults: dict[str, Any], data: dict[str, Any]) -> dict[str, Any]:
    merged = copy.deepcopy(defaults)
    for key, value in data.items():
        if isinstance(value, dict) and isinstance(merged.get(key), dict):
            merged[key].update(value)
        else:
            merged[key] = value
    return merged


def load_settings(db: Session, *, create: bool = False) -> dict[str, Any]:
    """Return merged settings. Optionally materialize the default row."""
    from app.models.settings import AppSetting

    row = db.query(AppSetting).filter(AppSetting.key == "system_settings").first()
    if not row:
        data = copy.deepcopy(DEFAULT_SETTINGS)
        if create:
            row = AppSetting(key="system_settings", value=json.dumps(data))
            db.add(row)
            db.commit()
            db.refresh(row)
        return data
    return _merge(DEFAULT_SETTINGS, _decode(row.value))


def save_settings(db: Session, data: dict[str, Any]) -> None:
    from app.models.settings import AppSetting

    row = db.query(AppSetting).filter(AppSetting.key == "system_settings").first()
    encoded = json.dumps(data)
    if not row:
        row = AppSetting(key="system_settings", value=encoded)
        db.add(row)
    else:
        row.value = encoded
    db.commit()


def read_system_settings(db: Optional[Session] = None) -> dict[str, Any]:
    """Best-effort read used by background safety gates and adapters."""
    own = db is None
    session = db
    if session is None:
        from app.db import SessionLocal

        session = SessionLocal()
    try:
        return load_settings(session, create=False)
    except Exception:
        return copy.deepcopy(DEFAULT_SETTINGS)
    finally:
        if own and session is not None:
            session.close()
