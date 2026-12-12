# JobSeeker v0.1.0 — Windows beta

**Released:** 2026-12-12 · **Platform:** Windows 10/11 x64 · **Status:** unsigned beta

Local, single-user job-application desktop app. It finds jobs, scores them against your
verified resume, builds truthful tailored resumes and cover letters, fills application
forms in a visible automation browser, and **stops before Submit** so you make the final call.

No cloud account. Everything runs on your machine: the UI is a Tauri shell, the engine is a
bundled FastAPI sidecar, and data lives in `%LOCALAPPDATA%\JobSeeker\data`.

---

## Install

1. Download `JobSeeker_0.1.0_x64-setup.exe` from the release assets.
2. Run it. Windows SmartScreen will warn because this build is **not code-signed** —
   choose *More info → Run anyway*.
3. The installer needs WebView2; if it is missing, the installer downloads it.
4. Launch **JobSeeker** from the Start menu.

The app starts its own backend on an OS-assigned loopback port and shuts it down when the
window closes. No ports, no services, no manual setup.

---

## What works in this build

**Discovery**
- Greenhouse, Lever and Ashby boards via the built-in company registry (115 verified companies).
- Automatic crawl every 5 minutes, capped at 50 companies per day (both configurable in Settings).
- Deduplication and pre-filtering before scoring.

**Scoring**
- 0–100 match score with a five-component breakdown, matched/missing skills, and a
  deterministic fact-checked pipeline. Works without an LLM key in degraded mode; adding an
  API key in Settings enables richer extraction and tailoring.

**Artifacts**
- Tailored resume generated as a real PDF (Typst), ATS round-trip verified with pypdf.
- Cover letter text passed with the application.

**Applying**
- Visible Chrome window, persistent profile, human-in-the-loop pause before Submit.
- QA audit rows per application, confirmation receipt, screenshot of the submitted page.
- Assisted mode by default; autonomous mode requires an explicit opt-in.

**Dashboard**
- 9 screens: dashboard, jobs, job detail, review, runs, applications, settings, profile, onboarding.
- Live WebSocket telemetry, application CSV export, collapsible sidebar, dark/light themes.

---

## Known limitations (v0.1.0)

| Limitation | Detail |
|---|---|
| Unsigned build | SmartScreen warns on first run. Code-signing certificate is pending. |
| Automation browser | The installed app expects Playwright's Chromium under `%LOCALAPPDATA%\ms-playwright`. On a machine that has never run Playwright, install it once with the bundled driver (see *Automation setup* below). |
| No LLM key by default | Scoring/tailoring run deterministic. Paste an OpenAI/Gemini key in Settings for full mode. Keys are stored in the Windows Credential Manager. |
| Mock ATS proof only | The end-to-end submit has been proven against the bundled mock ATS, not yet against a live employer form. |
| LinkedIn lane off | Deliberately disabled (`linkedin_opt_in: false`) pending an explicit opt-in decision. |
| No auto-update | Updater manifest and signing keys are not configured; upgrade by installing the next build. |
| Profile | Ship builds start empty — complete onboarding with your real data before running a sweep. |

### Automation setup (one time, only if applying fails to launch the browser)

The sidecar bundles the Playwright driver but not the browser binaries. The app installs to
`%LOCALAPPDATA%\JobSeeker`, so run once:

```powershell
& "$env:LOCALAPPDATA\JobSeeker\autojob-core\_internal\playwright\driver\node.exe" `
  "$env:LOCALAPPDATA\JobSeeker\autojob-core\_internal\playwright\driver\package\cli.js" `
  install chromium
```

(If you installed to a custom directory, substitute it for `%LOCALAPPDATA%\JobSeeker`.)

---

## Verification performed for this build

- Backend suite: 88 passed / 1 skipped (the only skip is an environment-gated live-API check).
- Packaged sidecar smoke test: `AUTOJOB_READY` handshake on an OS-assigned port, `/api/v1/health` 200 with the bearer token, 401 without it.
- Fresh-install check: booting the sidecar against an empty data directory creates the SQLite schema from the bundled Alembic migrations, then serves `/api/v1/jobs` 200.
- Full pipeline live run: profile → tailor → PDF → visible Chrome → mock ATS → pause →
  approve → SUBMITTED (`MOCK-ATS-2026-0001`), receipt + screenshot + 5 QA rows in 130 s.
- Frontend static export: 9 routes, `tsc --noEmit` clean.

## Data & privacy

- Data directory: `%LOCALAPPDATA%\JobSeeker\data` (SQLite + artifacts + screenshots).
- Browser profile: `%LOCALAPPDATA%\JobSeeker\data\browser_profile`.
- No telemetry leaves the machine. Only crawl/scoring calls go to the job boards and, if
  configured, your LLM provider.

---

**Asset:** `JobSeeker_0.1.0_x64-setup.exe` · 144.89 MiB (151,929,521 bytes)
**SHA256:** `531D685EA57941BFD20BD7C7D469BC2D03FB61D8593ABA67A8888A3987D4241E`
