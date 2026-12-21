# Build from a Windows MSVC developer shell with stable Rust and the Tauri 2 CLI.
param([switch]$NoBundle)
$ErrorActionPreference = "Stop"
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    cargo test --locked --workspace
    if ($LASTEXITCODE -ne 0) { throw "Workspace tests failed" }
    if ($NoBundle) {
        cargo build --release --locked -p jobseeker
    } else {
        Set-Location desktop
        cargo tauri build --bundles nsis -- --locked
    }
    if ($LASTEXITCODE -ne 0) { throw "Desktop build failed" }
} finally {
    Pop-Location
}
