# Puts the pinned FFmpeg for Windows and its licence into a folder.
#   pwsh scripts/fetch-ffmpeg.ps1 -To <folder> [-WithProbe] [-Archive <downloaded zip>]
#   pwsh scripts/fetch-ffmpeg.ps1 -To <folder> -Source    its source code, for the release page
# Changing the version: update the values here and in assets/licenses/ffmpeg.txt.
param(
    [Parameter(Mandatory)][string]$To,
    # Needed only by the tests.
    [switch]$WithProbe,
    [switch]$Source,
    [string]$Archive
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Version = "9.0.2"
$Url = "https://github.com/GyanD/codexffmpeg/releases/download/$Version/ffmpeg-$Version-essentials_build.zip"
$Sha256 = "60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba"
$SourceName = "ffmpeg-$Version.tar.xz"
$SourceSha256 = "8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e"

function Assert-Checksum([string]$File, [string]$Expected) {
    $got = (Get-FileHash $File -Algorithm SHA256).Hash
    if ($got -ne $Expected) { throw "FFmpeg checksum: expected $Expected, got $got" }
}

if ($Source) {
    New-Item -ItemType Directory -Force $To | Out-Null
    $file = Join-Path $To $SourceName
    Invoke-WebRequest "https://ffmpeg.org/releases/$SourceName" -OutFile $file
    Assert-Checksum $file $SourceSha256
    Write-Output $file
    return
}

$work = Join-Path ([IO.Path]::GetTempPath()) "medalcraft-ffmpeg-$([guid]::NewGuid())"
New-Item -ItemType Directory $work | Out-Null
try {
    if (-not $Archive) {
        $Archive = Join-Path $work "ffmpeg.zip"
        Invoke-WebRequest $Url -OutFile $Archive
    }
    Assert-Checksum $Archive $Sha256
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
    foreach ($name in "ddagrab", "gfxcapture", "h264_nvenc", "h264_amf", "h264_qsv", "h264_mf", "libx264", "av1_nvenc", "av1_amf", "av1_qsv", "libaom-av1", "aac", "libmp3lame") {
        if ($has -notmatch "\b$name\b") { throw "this FFmpeg has no $name" }
    }
    Write-Output "FFmpeg $Version in $To"
} finally { Remove-Item -Recurse -Force $work }
