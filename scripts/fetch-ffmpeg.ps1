# Puts the pinned FFmpeg for Windows and its licence into a folder.
#   pwsh scripts/fetch-ffmpeg.ps1 -To <folder> [-WithProbe] [-Archive <downloaded zip>]
# Changing the version: update the values here and in assets/licenses/ffmpeg.txt; the source
# address and its checksum are for the release page.
param(
    [Parameter(Mandatory)][string]$To,
    # Needed only by the tests.
    [switch]$WithProbe,
    [string]$Archive
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Version = "9.0.2"
$Url = "https://github.com/GyanD/codexffmpeg/releases/download/$Version/ffmpeg-$Version-essentials_build.zip"
$Sha256 = "60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba"

$work = Join-Path ([IO.Path]::GetTempPath()) "medalcraft-ffmpeg-$([guid]::NewGuid())"
New-Item -ItemType Directory $work | Out-Null
try {
    if (-not $Archive) {
        $Archive = Join-Path $work "ffmpeg.zip"
        Invoke-WebRequest $Url -OutFile $Archive
    }
    $got = (Get-FileHash $Archive -Algorithm SHA256).Hash
    if ($got -ne $Sha256) { throw "FFmpeg checksum: expected $Sha256, got $got" }
    Expand-Archive $Archive (Join-Path $work "x")
    $build = Join-Path $work "x/ffmpeg-$Version-essentials_build"

    New-Item -ItemType Directory -Force $To | Out-Null
    Copy-Item (Join-Path $build "bin/ffmpeg.exe") $To
    if ($WithProbe) { Copy-Item (Join-Path $build "bin/ffprobe.exe") $To }
    $licenses = Join-Path $To "licenses"
    New-Item -ItemType Directory -Force $licenses | Out-Null
    Copy-Item (Join-Path $PSScriptRoot "../assets/licenses/ffmpeg.txt") $licenses
    Copy-Item (Join-Path $build "LICENSE") (Join-Path $licenses "ffmpeg-LICENSE.txt")
    Copy-Item (Join-Path $build "README.txt") (Join-Path $licenses "ffmpeg-build.txt")

    # What the recorder needs; a build without it would fail only at the user's computer.
    $exe = Join-Path $To "ffmpeg.exe"
    $about = (& $exe -hide_banner -version) -join "`n"
    if ($about -match "--enable-nonfree") { throw "this FFmpeg may not be distributed" }
    $has = ((& $exe -hide_banner -filters) + (& $exe -hide_banner -encoders)) -join "`n"
    foreach ($name in "ddagrab", "gfxcapture", "h264_nvenc", "h264_amf", "h264_qsv", "h264_mf", "libx264", "aac") {
        if ($has -notmatch "\b$name\b") { throw "this FFmpeg has no $name" }
    }
    Write-Output "FFmpeg $Version in $To"
} finally { Remove-Item -Recurse -Force $work }
