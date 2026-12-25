# Installs a package, starts the program, ends it the way an update does and uninstalls it.
#   pwsh scripts/smoke-test.ps1 -Setup <setup.exe> -Folder <new folder>
# Meant for CI: it is a real installation. On your own computer use a package made with -Test.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = "Stop"
$Folder = [IO.Path]::GetFullPath($Folder, $PWD.Path)
if (Test-Path $Folder) { throw "$Folder already exists" }
New-Item -ItemType Directory $Folder | Out-Null
$app = Join-Path $Folder "app"
$clips = Join-Path $Folder "clips"

# Synthetic picture, no real clips, sound or games; the installer hands it down.
$env:MEDALCRAFT_CONFIG = Join-Path $Folder "config.toml"
@"
[capture]
target = "test-pattern"
encoder = "software"
width = 640
height = 360
[clips]
directory = '$clips'
hotkey = "Ctrl+Alt+Shift+F23"
[hotkeys]
recording = "Ctrl+Alt+Shift+F24"
screenshot = "Ctrl+Alt+Shift+F22"
[audio]
game_audio = "off"
[detection]
trigger = "always"
"@ | Set-Content $env:MEDALCRAFT_CONFIG
$env:MEDALCRAFT_TEST_AUDIO_OUTPUT = "silent"
# The program has to find the FFmpeg of the package.
Remove-Item Env:MEDALCRAFT_FFMPEG -ErrorAction Ignore
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot;$env:SystemRoot\System32\WindowsPowerShell\v1.0"

function Invoke-Program([string]$File, [string]$Arguments, [int[]]$Expected) {
    $p = Start-Process $File $Arguments -PassThru
    if (-not $p.WaitForExit(360000)) { throw "$File $Arguments does not end" }
    if ($p.ExitCode -notin $Expected) { throw "$File $Arguments ended with $($p.ExitCode)" }
}

Invoke-Program $Setup "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /DIR=`"$app`"" 0
$exe = Join-Path $app "medalcraft-desktop.exe"
$program = Start-Process $exe "--background" -PassThru
$end = (Get-Date).AddSeconds(60)
do {
    if ($program.HasExited) { throw "the program ended with $($program.ExitCode)" }
    if ((Get-Date) -gt $end) { throw "the program does not record" }
    Start-Sleep -Milliseconds 500
    $recording = Get-Process ffmpeg -ErrorAction Ignore | Where-Object Path -EQ (Join-Path $app "ffmpeg.exe")
} until ($recording)
Start-Sleep 3
if ($program.HasExited) { throw "the program ended with $($program.ExitCode)" }

# The same installer again is an update; it brings the program back.
Invoke-Program $Setup "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER" 0
if (-not $program.HasExited) { throw "the update left the old program" }
$end = (Get-Date).AddSeconds(30)
while (-not (Get-Process medalcraft-desktop -ErrorAction Ignore | Where-Object Path -EQ $exe)) {
    if ((Get-Date) -gt $end) { throw "the program did not come back" }
    Start-Sleep -Milliseconds 500
}

Invoke-Program (Join-Path $app "unins000.exe") "/VERYSILENT /SUPPRESSMSGBOXES" 0
$end = (Get-Date).AddSeconds(30)
while (Test-Path $app) {
    if ((Get-Date) -gt $end) { throw "left behind: $((Get-ChildItem $app).Name)" }
    Start-Sleep -Milliseconds 500
}
if (-not (Test-Path $clips) -or -not (Test-Path $env:MEDALCRAFT_CONFIG)) {
    throw "the uninstaller took clips or settings"
}
Write-Output "installed, recorded, updated and uninstalled"
