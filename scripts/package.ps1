# Makes the packages for Windows: installer, portable ZIP and their checksums.
#   pwsh scripts/package.ps1 -Out <folder> -Iscc <ISCC.exe> [-Ffmpeg <folder from fetch-ffmpeg.ps1>]
#       [-Exe <ready program>] [-Test]
param(
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Iscc,
    [string]$Ffmpeg,
    # Without it the program is built here.
    [string]$Exe,
    # An installer that shares nothing with the real one.
    [switch]$Test
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $root
try {
    $metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc `
        --features "medalcraft-desktop/gui,medalcraft-desktop/cloud" | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
    $version = ($metadata.packages | Where-Object name -EQ "medalcraft-desktop").version
    if (-not $Exe) {
        cargo build --release -p medalcraft-desktop --features gui,cloud --locked
        if ($LASTEXITCODE -ne 0) { throw "build failed" }
        $Exe = Join-Path $metadata.target_directory "release/medalcraft-desktop.exe"
    }
    $info = (Get-Item $Exe).VersionInfo
    if ($info.FileVersion -ne $version) { throw "the program is $($info.FileVersion), Cargo.toml says $version" }

    New-Item -ItemType Directory -Force $Out | Out-Null
    $Out = (Resolve-Path $Out).Path
    $name = if ($Test) { "MedalCraft-test-$version" } else { "MedalCraft-$version" }
    $files = Join-Path $Out $name
    if (Test-Path $files) { throw "$files already exists" }
    New-Item -ItemType Directory $files, "$files/licenses" | Out-Null
    if ($Ffmpeg) {
        Copy-Item "$Ffmpeg/ffmpeg.exe" $files
        Copy-Item "$Ffmpeg/licenses/*" "$files/licenses"
    } else {
        & "$PSScriptRoot/fetch-ffmpeg.ps1" -To $files
    }
    Copy-Item $Exe "$files/medalcraft-desktop.exe"
    Copy-Item LICENSE "$files/LICENSE.txt"
    Copy-Item CHANGELOG.md, docs/instalacja.md $files
    Copy-Item assets/licenses/nnnoiseless.txt "$files/licenses"
    Copy-Item assets/fonts/Inter-LICENSE.txt "$files/licenses"
    Copy-Item design/prototype/assets/LUCIDE-LICENSE "$files/licenses/Lucide-LICENSE.txt"
    & "$PSScriptRoot/crate-licenses.ps1" -Metadata $metadata -Out "$files/licenses/rust-crates.txt"

    $zip = Join-Path $Out "$name-portable.zip"
    # Keeps the folder, so nothing spills over the place it is unpacked in.
    Compress-Archive $files $zip -CompressionLevel Optimal
    $defines = @("/DVersion=$version", "/DSource=$files", "/O$Out")
    if ($Test) { $defines += "/DTest" }
    & $Iscc /Qp @defines installer/medalcraft.iss
    if ($LASTEXITCODE -ne 0) { throw "installer failed" }
    Remove-Item -Recurse -Force $files

    # The format of sha256sum, with bare names.
    $sums = Get-ChildItem $Out -File | Where-Object Name -Like "$name-*" | Sort-Object Name | ForEach-Object {
        "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
    }
    [IO.File]::WriteAllText((Join-Path $Out "SHA256SUMS.txt"), ($sums -join "`n") + "`n")
    $sums
} finally { Pop-Location }
