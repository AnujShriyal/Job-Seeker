# JobSeeker release packaging
#   sidecar (PyInstaller, onedir) -> staged Tauri resources -> Next static export -> NSIS installer
#
# Usage:  powershell -ExecutionPolicy Bypass -File scripts\package.ps1
#         powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -SkipFrontend -SkipTauri
param(
    [switch]$SkipSidecar,
    [switch]$SkipFrontend,
    [switch]$SkipTauri
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$py = Join-Path $root "backend\.venv\Scripts\python.exe"

if (-not (Test-Path $py)) {
    throw "backend venv python not found at $py"
}

if (-not $SkipSidecar) {
    Write-Host "[1/4] Building PyInstaller sidecar (backend\packaging\dist\autojob-core)..." -ForegroundColor Cyan
    Push-Location (Join-Path $root "backend")
    try {
        & $py -m PyInstaller packaging\autojob-core.spec --noconfirm `
            --distpath packaging\dist --workpath packaging\build
        if ($LASTEXITCODE -ne 0) { throw "PyInstaller failed with exit code $LASTEXITCODE" }
    }
    finally { Pop-Location }
}

Write-Host "[2/4] Staging sidecar into desktop\src-tauri\resources ..." -ForegroundColor Cyan
$src = Join-Path $root "backend\packaging\dist\autojob-core"
if (-not (Test-Path $src)) { throw "sidecar dist not found: $src" }
$resRoot = Join-Path $root "desktop\src-tauri\resources"
if (Test-Path $resRoot) { Remove-Item $resRoot -Recurse -Force }
New-Item -ItemType Directory -Path $resRoot | Out-Null
Copy-Item $src (Join-Path $resRoot "autojob-core") -Recurse

if (-not $SkipFrontend) {
    Write-Host "[3/4] Building frontend static export (frontend\out)..." -ForegroundColor Cyan
    Push-Location (Join-Path $root "frontend")
    try {
        npm run build
        if ($LASTEXITCODE -ne 0) { throw "frontend build failed with exit code $LASTEXITCODE" }
    }
    finally { Pop-Location }
}

if (-not $SkipTauri) {
    Write-Host "[4/4] Building Tauri release app + NSIS installer..." -ForegroundColor Cyan
    Push-Location (Join-Path $root "desktop")
    try {
        if (-not (Test-Path "node_modules")) { npm install; if ($LASTEXITCODE -ne 0) { throw "npm install failed" } }
        npx --no-install tauri build
        if ($LASTEXITCODE -ne 0) { throw "tauri build failed with exit code $LASTEXITCODE" }
    }
    finally { Pop-Location }
    Write-Host "Installer: desktop\src-tauri\target\release\bundle\nsis\" -ForegroundColor Green
}
