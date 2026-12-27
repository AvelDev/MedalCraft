# Checks that the tag fits Cargo.toml and writes the text of the release.
#   pwsh scripts/release-notes.ps1 -Tag v0.1.0-alpha.1 -Out <file>
# v<version> is a release and needs its section in CHANGELOG.md. v<version>-<anything> is a
# try-out of the packages of that version.
param([Parameter(Mandatory)][string]$Tag, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = "Stop"
$root = Join-Path $PSScriptRoot ".."
$manifest = Get-Content -Raw (Join-Path $root "Cargo.toml")
$version = [regex]::Match($manifest, '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"').Groups[1].Value
if (-not $version) { throw "no version in Cargo.toml" }
$trial = $Tag.StartsWith("v$version-")
if ($Tag -ne "v$version" -and -not $trial) { throw "the tag is $Tag, but Cargo.toml says $version" }

if ($trial) {
    $changes = "A trial package of version $version. Do not publish."
} else {
    $changelog = (Get-Content -Raw (Join-Path $root "CHANGELOG.md")).Replace("`r`n", "`n")
    $section = [regex]::Match($changelog, "(?ms)^## \[$([regex]::Escape($version))\][^\n]*\n(.*?)(?=^## |\z)")
    if (-not $section.Success) { throw "CHANGELOG.md has no section [$version]" }
    $changes = $section.Groups[1].Value.Trim()
}
$text = @"
$changes

## Download

| System | File |
| --- | --- |
| Windows 10 (2004 or newer) and 11 | ``MedalCraft-$version-setup.exe`` |
| Windows, without installing | ``MedalCraft-$version-portable.zip`` |
| Linux, x86_64 | ``MedalCraft-$version-x86_64.AppImage`` |

The installer has no paid digital signature, so Windows shows a warning. What to do then and how to check
the file with ``SHA256SUMS.txt``: [Windows](https://github.com/AvelDev/MedalCraft/blob/$Tag/docs/install-windows.md),
[Linux](https://github.com/AvelDev/MedalCraft/blob/$Tag/docs/install-linux.md).

The packages contain FFmpeg (GPL v3). Its source code is in the attached ``ffmpeg-*.tar.xz``.
"@
[IO.File]::WriteAllText([IO.Path]::GetFullPath($Out, $PWD.Path), $text.Replace("`r`n", "`n") + "`n")
Write-Output "$version$(if ($trial) { ' (trial)' })"
