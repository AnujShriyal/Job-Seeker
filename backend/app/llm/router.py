"""Cheap-first LLM router with budget tracking for JobSeeker (§6.4)."""

from __future__ import annotations

import json
import logging
import os
from datetime import datetime, timezone
from enum import Enum
from typing import Any, Dict, List, Optional, Type, TypeVar
from pydantic import BaseModel

from app.config import get_settings
from app.errors import AppException
from app.secrets import get_secret
from app.system_settings import load_settings, read_system_settings, save_settings

logger = logging.getLogger(__name__)

T = TypeVar("T", bound=BaseModel)


class TaskKind(str, Enum):
    EXTRACTION = "extraction"
    MATCH_JUDGE = "match_judge"
    TAILORING = "tailoring"
    COVER_LETTER = "cover_letter"
    QA_ANSWER = "qa_answer"


async def complete(
    task: TaskKind,
    messages: List[Dict[str, str]],
    response_schema: Optional[Type[T]] = None,
) -> Optional[T]:
    """Route LLM completion through configured provider with schema validation."""
    api_key = get_secret("LLM_API_KEY") or os.environ.get("OPENAI_API_KEY") or os.environ.get("GEMINI_API_KEY")
    if not api_key:
        logger.debug("LLM not configured (missing key)")
        return None

    settings = get_settings()
    stored = read_system_settings()
    llm_cfg = stored.get("llm", {}) if isinstance(stored.get("llm"), dict) else {}
    provider = str(llm_cfg.get("provider") or settings.llm_provider or "openai").strip().lower()
    model = (
        str(llm_cfg.get("model_strong") or settings.llm_model_strong)
        if task in {TaskKind.TAILORING, TaskKind.COVER_LETTER}
        else str(llm_cfg.get("model") or settings.llm_model)
    )
    try:
        monthly_budget = float(llm_cfg.get("monthly_budget_usd", 30.0))
        spent = float(llm_cfg.get("spend_this_month_usd", 0.0))
    except (TypeError, ValueError):
        monthly_budget, spent = 30.0, 0.0
    current_month = _month_key()
    spend_month = str(llm_cfg.get("spend_month") or "")
    if spend_month and spend_month != current_month:
        spent = 0.0
    if spent >= monthly_budget:
        logger.info("LLM budget exhausted (%.2f/%.2f USD); skipping %s", spent, monthly_budget, task)
        return None

    litellm_model = model if provider in ("", "openai") or "/" in model else f"{provider}/{model}"
    try:
        import litellm
        litellm.api_key = api_key
        # Call completion
        response = await litellm.acompletion(
            model=litellm_model,
            messages=messages,
            response_format={"type": "json_object"} if response_schema else None,
            temperature=0.1,
            max_tokens=1500,
        )
        try:
            cost = float(litellm.completion_cost(completion_response=response) or 0.0)
        except Exception:
            cost = 0.0
        if cost > 0:
            _record_spend(cost)
        content = response.choices[0].message.content
        if response_schema and content:
            parsed_json = json.loads(content)
            return response_schema.model_validate(parsed_json)
        return content
    except Exception as exc:
        logger.warning("LLM call failed for task %s: %s", task, exc)
        return None


def _month_key() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m")


def _record_spend(cost: float) -> None:
    """Persist estimated LLM spend into the shared settings row."""
    try:
        from app.db import SessionLocal

        db = SessionLocal()
        try:
            data = load_settings(db, create=False)
            llm = dict(data.get("llm", {}))
            current_month = _month_key()
            if llm.get("spend_month") != current_month:
                llm["spend_this_month_usd"] = 0.0
                llm["spend_month"] = current_month
            llm["spend_this_month_usd"] = round(
                float(llm.get("spend_this_month_usd", 0.0)) + cost, 6
            )
            data["llm"] = llm
            save_settings(db, data)
        finally:
            db.close()
    except Exception as exc:
        logger.debug("Could not persist LLM spend: %s", exc)
