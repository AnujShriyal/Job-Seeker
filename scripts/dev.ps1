# Run the embedded Tauri desktop with the locked Rust workspace.
$ErrorActionPreference = "Stop"
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    cargo run --locked -p jobseeker
    if ($LASTEXITCODE -ne 0) { throw "JobSeeker exited with code $LASTEXITCODE" }
} finally {
    Pop-Location
}
