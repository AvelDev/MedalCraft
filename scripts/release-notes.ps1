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
    $changes = "Próbna paczka wersji $version. Nie publikować."
} else {
    $changelog = (Get-Content -Raw (Join-Path $root "CHANGELOG.md")).Replace("`r`n", "`n")
    $section = [regex]::Match($changelog, "(?ms)^## \[$([regex]::Escape($version))\][^\n]*\n(.*?)(?=^## |\z)")
    if (-not $section.Success) { throw "CHANGELOG.md has no section [$version]" }
    $changes = $section.Groups[1].Value.Trim()
}
$text = @"
$changes

## Instalacja

Pobierz ``MedalCraft-$version-setup.exe`` albo wersję przenośną ``MedalCraft-$version-portable.zip``.
Instalator nie ma płatnego podpisu cyfrowego, więc Windows pokaże ostrzeżenie. Co wtedy zrobić i jak sprawdzić
sumę z pliku ``SHA256SUMS.txt``: [docs/install-windows.md](https://github.com/AvelDev/MedalCraft/blob/$Tag/docs/install-windows.md).

W paczce jest FFmpeg (GPL v3). Jego kod źródłowy jest w załączonym pliku ``ffmpeg-*.tar.xz``.
"@
[IO.File]::WriteAllText([IO.Path]::GetFullPath($Out, $PWD.Path), $text.Replace("`r`n", "`n") + "`n")
Write-Output "$version$(if ($trial) { ' (trial)' })"
