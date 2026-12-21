$ErrorActionPreference = "Stop"
Push-Location (Join-Path $PSScriptRoot "..")
try {
    cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) { throw "rustfmt failed" }
    cargo clippy --workspace --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "clippy failed" }
    cargo test --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw "tests failed" }
    cargo build --workspace --locked
    if ($LASTEXITCODE -ne 0) { throw "build failed" }
} finally { Pop-Location }
