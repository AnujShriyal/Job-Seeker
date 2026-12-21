# JobSeeker

## Native Rust desktop app

Run `cargo run --locked` from the repository root with stable Rust and a C compiler.
Use `cargo test --locked` for offline fixture tests once dependencies are cached.
The native app embeds the board registry and SQLite schema. It runs independently
of Node, Python and the Tauri sidecar. See the [native guide](docs/NATIVE.md)
for data locations, verification, and the remaining migration work.

## Original Tauri and Python app

Local, single-user job-application desktop app. Product name: **JobSeeker** (repo codename: `Auto-Job`). *"Apply with proof."*

A private Tauri 2 desktop app that finds jobs, scores them against your **verified** resume, builds truthful tailored resumes/cover letters, fills application forms in a **visible automation browser**, and stops before Submit so you make the final call. No cloud, no accounts, no extension.

## Docs

| Read | For |
|---|---|
| `docs/FINAL_EXECUTION_PLAN.md` | **Authoritative plan** — ownership, schedule, decisions log |
| `docs/STATUS.md` | Living build status board (updated daily by all agents) |
| `docs/BACKEND_IMPLEMENTATION_SPEC.md` | Backend spec — **§7–8 = frozen API contract** |
| `docs/FRONTEND_DASHBOARD_DESIGN.md` | Frontend design — screens, tokens, state |
| `docs/DESKTOP_PACKAGING_SPEC.md` | Tauri shell, sidecar handshake, installer, updater |
| `ARCHITECTURE_PLAN.md` | System architecture (v2.2) |

## Repo layout

```
backend/    FastAPI sidecar (Gemini)        frontend/  Next.js dashboard (ZCode)
desktop/    Tauri 2 Rust shell (ZCode)      scripts/   dev/package/release (ZCode)
core/       frozen reference only           docs/      plans, contract snapshots, reviews
```

## Run it

Full guide: **[docs/RUN_GUIDE.md](docs/RUN_GUIDE.md)** — backend only, frontend fixture mode, real mode, production build, desktop shell, troubleshooting.

## Quick start (Week 0)

```powershell
# frontend (web dev mode)
cd frontend
npm install
npm run msw:init        # one-time: generates public/mockServiceWorker.js
npm run dev             # http://localhost:3000  (NEXT_PUBLIC_MSW=1 for fixture mode)

# desktop shell (needs Rust toolchain: rustup + WebView2)
cd desktop/src-tauri
cargo run               # builds jobseeker.exe + autojob-core-stub.exe (stub handshake)

# backend (Gemini M0+)
cd backend && uvicorn app.main:app   # http://127.0.0.1:8000
```

## Build agents

- **Gemini Antigravity** — backend (`backend/**`)
- **ZCode** — frontend + desktop shell + integration lead/reviewer
- **DeepSeek (OpenCode)** — fixtures, golden JD corpus, contract-parity tests

## Build Tracker — live done/pending

**DONE**
- ✅ Docs v2.2: website→desktop architecture, frozen API contract (§7–8), accelerated plan
- ✅ Backend core loop (M0–M6): 26 contract routes + `/ws/telemetry`, runtime handshake/token/Host guard, crawler (Greenhouse/Lever/Ashby) at 5-minute interval / 50 companies/day with DB-backed settings
- ✅ Matcher + deterministic tailor + Typst PDF resume generation (fact-check pass), mock ATS applier with PAUSED_FOR_REVIEW → approve → SUBMITTED
- ✅ Live DB (2026-12-12): 9,865 jobs · 3,385 scored (avg 79.7, max 97) · 4,832 skipped · 1,646 filtered_out · 1 applied · 1 ready_to_apply · 2 tailored resumes · 1 SUBMITTED (`MOCK-ATS-2026-0001`, 5 QA rows, 130 s)
- ✅ Test suite: 88 passed / 1 skipped (2026-12-12; the last failure was an environmental missing Playwright Chromium, now installed)
- ✅ Frontend (F0–F4): 9 routes, static export GREEN (`frontend/out`), v5 shell with collapsible sidebar, all screens real
- ✅ Desktop D0–D1: Tauri 2 shell, splash → main, real PyInstaller sidecar (`backend/packaging/dist/autojob-core`, onedir, ~380 MB) preferred over the stub, `AUTOJOB_READY` handshake + exit-kill verified, cargo build GREEN (debug)
- ✅ Fixtures & QA: mock ATS (3-state), company registry (115 companies verified), manifest, contract examples, 30-JD corpus, GH/Lever/Ashby/LinkedIn/CAPTCHA fixtures, parity + QA audit passes

**PENDING**
- ⏳ D2 remainder: code signing (`certificateThumbprint: null`), updater manifest, CI release pipeline (installer itself now built + published)
- ⏳ D3 desktop polish + clean-VM QA matrix (not started)
- ⏳ LLM API key in the OS keyring — matcher/tailor currently run deterministic/degraded
- ⏳ Real onboarding — profile is still the seeded test profile "Ada Lovelace"
- ⏳ First live ATS application — only the mock ATS has been exercised end-to-end
- ⏳ CSP locked in the Tauri config — still `null` (dynamic-port decision D26)
- ⏳ LinkedIn lane enablement — intentionally disabled (`linkedin_opt_in: false`) pending owner opt-in

**LATEST (2026-12-12 status reconciliation)**
- ✅ **v0.1.0 Windows installer published** — https://github.com/AryanSingh2k4/Job-Seeker/releases/tag/v0.1.0 · `JobSeeker_0.1.0_x64-setup.exe` · 144.89 MiB · SHA256 `531D685E…4241E` · unsigned
- ✅ Installer verified: silent install → layout ok → installed sidecar handshake + `/api/v1/health` 200 + fresh schema → silent uninstall clean; release `jobseeker.exe` GUI launch spawns the sidecar and creates `%LOCALAPPDATA%\JobSeeker\data`
- ✅ Packaging fixes: frontend path config, `--data-dir` honoured, first-run Alembic migrations, bundled `fixtures/` + `templates/` + `typst`, handshake timeout, `default-run`
- ✅ Full pipeline proven live on 29 Nov 2026: profile → deterministic tailor (fact-check passed) → Typst PDF → visible Chrome → mock ATS filled → PAUSED_FOR_REVIEW → human approve → SUBMITTED
- ✅ Repo verified: HEAD `07d6932`, branch `main`, clean tree, in sync with `origin/main`
- ✅ The 5 FAILED runs from 29 Nov were all `#step-screening` timeouts — since fixed (only the mock ATS run has been submitted since)
- ⏳ D2 in progress — installer configured but not built, unsigned; updater + CI still absent
- ⏳ Owner actions outstanding: LLM key · real onboarding · live ATS run · signing certificate · CSP decision · LinkedIn opt-in
