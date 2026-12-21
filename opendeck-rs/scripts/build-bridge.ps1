# Build crate bridge -> target/bridge/{bridge.js,bridge_bg.wasm} for embedding in app.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$env:CARGO_PROFILE_RELEASE_STRIP = "false"
cargo build -p bridge --release --target wasm32-unknown-unknown
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
wasm-bindgen --target web --no-typescript --out-dir target/bridge target/wasm32-unknown-unknown/release/bridge.wasm
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Get-ChildItem target/bridge
