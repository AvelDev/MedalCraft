# Builds a release on this computer and puts it on GitHub, without GitHub Actions.
#   pwsh scripts/release.ps1                 checks, builds everything into dist/<version>
#   pwsh scripts/release.ps1 -Upload         the same, then a draft of the release on GitHub
#   pwsh scripts/release.ps1 -Upload -Ready  uploads what an earlier run built
#   pwsh scripts/release.ps1 -Upload -Public publishes at once instead of a draft
# Needs Rust, Docker (for the Linux package) and, for uploading, `gh auth login`.
param(
    [switch]$Upload,
    [switch]$Public,
    # Skips building; the packages must come from the current commit.
    [switch]$Ready,
    [switch]$SkipChecks,
    [switch]$SkipLinux,
    # How much of this computer the builds may take.
    [int]$Jobs = [Math]::Max(1, [Math]::Floor([Environment]::ProcessorCount * 0.8))
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Invoke-Checked([scriptblock]$Command, [string]$What) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$What failed" }
}

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $root
try {
    (Get-Process -Id $PID).PriorityClass = "BelowNormal"
    $env:CARGO_BUILD_JOBS = $Jobs
    if (git status --porcelain) { throw "commit or remove your changes first: a release is made from a commit" }
    $commit = git rev-parse HEAD
    $manifest = Get-Content -Raw Cargo.toml
    $version = [regex]::Match($manifest, '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"').Groups[1].Value
    $tag = "v$version"
    $out = Join-Path $root "dist/$version"
    $built = Join-Path $out "COMMIT"

    if ($Ready) {
        if (-not (Test-Path $built)) { throw "$out has no finished build" }
        if ((Get-Content $built) -ne $commit) { throw "the packages in $out come from another commit" }
    } else {
        if (Test-Path $out) { throw "$out already exists, remove it first" }
        $tools = Join-Path $root "build/release"
        if (Test-Path $tools) { Remove-Item -Recurse -Force $tools }
        New-Item -ItemType Directory $out, $tools | Out-Null
        # Fails now, not after an hour, when the list of changes misses the version.
        & scripts/release-notes.ps1 -Tag $tag -Out "$tools/notes.md" | Out-Null

        if (-not $SkipChecks) {
            # Without the integration tests: some take the real shortcuts of this computer.
            $env:MEDALCRAFT_TEST_AUDIO_OUTPUT = "silent"
            $features = "medalcraft-desktop/gui"
            Invoke-Checked { cargo fmt --all -- --check } "rustfmt"
            Invoke-Checked { cargo clippy --workspace --all-targets --locked --features $features -- -D warnings } "clippy"
            Invoke-Checked {
                cargo test --workspace --lib --bins --locked --features $features -- --skip registers_and_releases
            } "tests"
        }

        if (-not $SkipLinux) {
            Invoke-Checked { docker build -q -t medalcraft-linux packaging/linux } "the image for Linux builds"
            Invoke-Checked { git archive --format=tar -o "$tools/source.tar" HEAD } "git archive"
            Invoke-Checked {
                docker run --rm --cpus $Jobs -e CARGO_BUILD_JOBS=$Jobs `
                    -v "${tools}:/source:ro" -v "${out}:/out" -v medalcraft-linux-cache:/cache medalcraft-linux `
                    bash -c "tar -xf /source/source.tar && scripts/package-linux.sh /out"
            } "the Linux package"
            Remove-Item "$out/*.AppImage.sha256"
        }

        Invoke-Checked { pwsh -NoProfile -File scripts/fetch-inno.ps1 -To "$tools/inno" } "Inno Setup"
        Invoke-Checked { pwsh -NoProfile -File scripts/package.ps1 -Out $out -Iscc "$tools/inno/ISCC.exe" } "the Windows packages"
        # The licence of FFmpeg asks for its source code next to the packages.
        Invoke-Checked { pwsh -NoProfile -File scripts/fetch-ffmpeg.ps1 -Source -To $out } "the source code of FFmpeg"
        Remove-Item -Recurse -Force $tools
        Set-Content $built $commit
    }

    # Never the symbols: they are only for reading the logs of crashes.
    $files = Get-ChildItem -File $out | Where-Object Name -NE "COMMIT"
    foreach ($line in Get-Content "$out/SHA256SUMS.txt") {
        $sum, $name = $line -split "  ", 2
        if ((Get-FileHash (Join-Path $out $name) -Algorithm SHA256).Hash -ne $sum) { throw "$name does not match its checksum" }
    }
    $files | ForEach-Object { "{0,8:N1} MB  {1}" -f ($_.Length / 1MB), $_.Name }

    if ($Upload) {
        git fetch -q origin main
        if ((git rev-parse origin/main) -ne $commit) { throw "push the commit to main first" }
        $notes = Join-Path ([IO.Path]::GetTempPath()) "medalcraft-notes-$PID.md"
        & scripts/release-notes.ps1 -Tag $tag -Out $notes | Out-Null
        $options = @("--target", $commit, "--title", "MedalCraft $version", "--notes-file", $notes)
        if ($version.Contains("-")) { $options += "--prerelease" }
        if (-not $Public) { $options += "--draft" }
        Invoke-Checked { gh release create $tag @($files.FullName) @options } "the release on GitHub"
        Remove-Item $notes
    }
} finally { Pop-Location }
