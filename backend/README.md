# JobSeeker Python worker (`autojob-core`)

Optional Python worker for **JobSeeker**. The desktop app is Rust + Tauri 2; this worker is retained only for features where Python is essential:

- Matching and résumé tailoring (LLM extraction/scoring, selection-only tailoring, fact-checking, Typst PDFs, cover letters)
- LLM routing and key handling
- Playwright visible browser automation (form filling, Q&A resolution, CAPTCHA handoff)
- JobSpy aggregator lane

The desktop runs independently for discovery, profile management, shortlisting, manual application tracking, export, and backups.

## Architecture

```text
+-----------------------------------------------------------------------------+
| Tauri 2 Desktop Shell (Rust)                                                |
|   - Native SQLite workspace, discovery, profile, records, history           |
|   - Embedded UI (desktop/ui) — no Node build step                           |
+------------------------------------+----------------------------------------+
                                     | Optional local HTTP / WebSocket
                                     | (AUTOJOB_PORT + AUTOJOB_TOKEN)
                                     v
+-----------------------------------------------------------------------------+
| JobSeeker Python worker (FastAPI)                                           |
|   - app/runtime/ : Token guard, Host header validation, Watchdog, Shutdown  |
|   - app/crawler/ : Greenhouse, Lever, Ashby, JobSpy crawler pipeline        |
|   - app/matcher/ : LLM extraction, hard gates, composite scoring, Typst PDF |
|   - app/applier/ : Playwright persistent browser, Q&A resolver,             |
|                    adapters (MockATS, GH, Lever, Ashby, LinkedIn, Workday)  |
|   - app/ws/      : WebSocket telemetry ring buffer                          |
|   - SQLite DB    : WAL mode, Alembic schema revision 3a832ea95481           |
+-----------------------------------------------------------------------------+
                                     | Playwright persistent context (headed)
                                     v
+-----------------------------------------------------------------------------+
| Dedicated Visible Automation Chrome (app-managed --user-data-dir)           |
+-----------------------------------------------------------------------------+
```

## Directory layout

- `app/`
  - `main.py` — FastAPI application root, middlewares, CORS, exception handlers
  - `cli.py` — sidecar CLI entrypoint (`--port 0`, `--token`, `--parent-pid`)
  - `config.py` — Pydantic settings (`AUTOJOB_*` environment variables)
  - `db.py` / `db_backup.py` — SQLite engine, WAL pragma, safe backups
  - `errors.py` — standardized JSON error envelope
  - `runtime/` — security middleware, bearer token check, Host guard, handshake, watchdog, `/internal/shutdown`
  - `schemas/` / `models/` — Pydantic contracts and SQLAlchemy ORM models (15 tables)
  - `crawler/` — ATS crawler, canonicalizer, sanitizer, dedup, prefilter, JobSpy worker
  - `matcher/` — JD extractor, hard gates, scoring, Typst renderer, fact-check, tailor, cover letter
  - `applier/` — Playwright browser manager, humanizer, Q&A resolver, CAPTCHA handler, ATS adapters, engine
  - `ws/` — `/ws/telemetry` WebSocket hub
  - `api/routes/` — REST routes under `/api/v1`
- `packaging/autojob-core.spec` — PyInstaller one-folder console build
- `fixtures/` — offline test fixtures, company registry seed, synthetic `mock_ats/index.html`
- `templates/` — Typst résumé templates (`ats_classic.typ`, `modern_clean.typ`)
- `tests/` — worker test suite (M0–M6, fixtures, contract parity, Playwright E2E)

## Running locally

Prerequisites: Python 3.12+ and `uv`.

```bash
cd backend
uv sync
uv run playwright install chromium
uv run uvicorn app.main:app --port 8000
```

Or run the sidecar-style entrypoint with an OS-assigned port:

```bash
cd backend
uv run python -m app.cli --port 0
```

Output starts with:

```json
AUTOJOB_READY {"port": 54321, "token": "...", "pid": 12345, "version": "2.0.1"}
```

To connect the Rust desktop manually, set `AUTOJOB_PORT` and `AUTOJOB_TOKEN` in the desktop process environment to the worker's port and token. Or let the desktop spawn the worker by setting `AUTOJOB_WORKER_PATH` to the built `autojob-core` executable (or placing it beside the desktop executable). The desktop reads `AUTOJOB_READY` itself; `AUTOJOB_DISABLE_WORKER=1` turns auto-spawn off.

Settings saved in the desktop (`system_settings` row) are shared with the worker: submission mode and opt-ins, daily caps, working hours, cooldown, and LLM provider, model names, and monthly budget. Provider API keys remain in the worker's OS keyring (or environment); optional LLM spend is tracked against the persisted monthly budget.

## Building the worker binary

```bash
cd backend
uv run pyinstaller packaging/autojob-core.spec --noconfirm
```

The executable is generated under `backend/dist/autojob-core/`.

## Tests

```bash
cd backend
uv run pytest tests -v
```

Tests run offline against recorded and synthetic fixtures:
- `test_adapter_fixtures.py` — fixture integrity and offline assertions
- `test_contract_parity.py` — schema vocabulary, error envelope, and contract examples
- `test_db_schema.py` — SQLite WAL mode and table existence
- `test_m0_health.py` — health endpoint shape
- `test_runtime_security.py` — Host validation, bearer token, error envelope
- `test_sidecar_handshake.py` — port-0 allocation and `AUTOJOB_READY` line
- `test_m1_crawler.py` — dedup, fingerprinting, prefilter
- `test_m2_matcher.py` — scoring formula, hard gates, triage
- `test_m3_tailor.py` — selection-only tailoring, fact check, Typst compilation
- `test_m4_applier.py` — high-stakes Q&A gates and Playwright Mock ATS E2E
- `test_m5_advanced_applier.py` — LinkedIn opt-in enforcement and CAPTCHA detection
- `test_m6_stats_and_export.py` — stats analytics and CSV export
