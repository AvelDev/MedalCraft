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
        --features medalcraft-desktop/gui | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
    $version = ($metadata.packages | Where-Object name -EQ "medalcraft-desktop").version
    if (-not (Select-String -SimpleMatch "## [$version]" CHANGELOG.md)) {
        throw "the list of changes has no version $version, see docs/development.md"
    }
    if (-not $Exe) {
        # Texts of errors keep the places in the sources. They must not name the folders, and
        # with them the user, of this computer. Lists add up with .cargo/config.toml.
        $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
        $target = $metadata.target_directory
        $flags = "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$root=medalcraft",
            "--remap-path-prefix=$target=target", "-Clink-arg=/PDBALTPATH:%_PDB%"
        $list = ($flags | ForEach-Object { "'$_'" }) -join ","
        # Only for reading the offsets in the logs of crashes: the program stays the same.
        $env:CARGO_PROFILE_RELEASE_DEBUG = "line-tables-only"
        $env:CARGO_PROFILE_RELEASE_STRIP = "none"
        # Without `cloud`: the community and Google Drive have no public server yet.
        cargo build --release -p medalcraft-desktop --features gui --locked `
            --config "target.x86_64-pc-windows-msvc.rustflags=[$list]"
        if ($LASTEXITCODE -ne 0) { throw "build failed" }
        $Exe = Join-Path $metadata.target_directory "release/medalcraft-desktop.exe"
    }
    $bytes = [IO.File]::ReadAllBytes($Exe)
    $built = (Get-Item $Exe).VersionInfo.FileVersion
    if (-not $IsWindows) {
        # Only Windows reads the version of a program; the resource has it as UTF-16 text.
        $built = [regex]::Match([Text.Encoding]::Unicode.GetString($bytes), "FileVersion\0+([^\0]+)\0").Groups[1].Value
    }
    if ($built -ne $version) { throw "the program is $built, Cargo.toml says $version" }

    foreach ($encoding in [Text.Encoding]::Latin1, [Text.Encoding]::Unicode) {
        $text = $encoding.GetString($bytes)
        foreach ($folder in $HOME, $root) {
            foreach ($way in $folder, $folder.Replace("\", "/")) {
                if ($text.Contains($way, "OrdinalIgnoreCase")) { throw "the program names a folder of this computer" }
            }
        }
    }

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
    Copy-Item CHANGELOG.md, docs/install-windows.md $files
    Copy-Item docs/guide.md "$files/Guide.txt"
    Copy-Item assets/licenses/nnnoiseless.txt, assets/licenses/vosk.txt "$files/licenses"
    Copy-Item assets/fonts/*-LICENSE.txt "$files/licenses"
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

    # Next to the packages, never inside: without it nobody can read the offsets.
    $symbols = Join-Path (Split-Path $Exe) "medalcraft_desktop.pdb"
    if (Test-Path $symbols) {
        New-Item -ItemType Directory -Force "$Out/symbols" | Out-Null
        Copy-Item $symbols "$Out/symbols/$name.pdb"
    }

    # For the testers, who need it before the installation.
    Copy-Item docs/guide.md "$Out/Guide.txt"

    # The format of sha256sum, with bare names.
    $sums = "$name-portable.zip", "$name-setup.exe", "$name-x86_64.AppImage" |
        Where-Object { Test-Path (Join-Path $Out $_) } | ForEach-Object {
            "$((Get-FileHash (Join-Path $Out $_) -Algorithm SHA256).Hash.ToLower())  $_"
        }
    [IO.File]::WriteAllText((Join-Path $Out "SHA256SUMS.txt"), ($sums -join "`n") + "`n")
    $sums
} finally { Pop-Location }
