# Finds a real window, records it with the real capture and checks what came out.
#   pwsh scripts/trial-game.ps1 -Exe <medalcraft-desktop.exe> -Game <trial_game.exe> [-Folder <new folder>]
# Shows a green window in the corner of the main screen for half a minute. It takes neither the
# focus nor the usual hotkeys, plays no sound and leaves other copies of MedalCraft alone.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Game,
    [string]$Folder = (Join-Path ([IO.Path]::GetTempPath()) "medalcraft-trial-$PID"),
    [string]$Ffmpeg = "ffmpeg"
)
$ErrorActionPreference = "Stop"
if (Test-Path $Folder) { throw "$Folder already exists" }
$clips = New-Item -ItemType Directory (Join-Path $Folder "clips")
$Exe = (Resolve-Path $Exe).Path
$Game = (Resolve-Path $Game).Path

Add-Type -Namespace Trial -Name Win -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern bool GetWindowDisplayAffinity(IntPtr h, out uint affinity);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
'@

function Find-Overlay([int]$Id) {
    $h = [IntPtr]::Zero
    while (($h = [Trial.Win]::FindWindowEx([IntPtr]::Zero, $h, "MedalCraftOverlay", [NullString]::Value)) -ne [IntPtr]::Zero) {
        $owner = 0; [void][Trial.Win]::GetWindowThreadProcessId($h, [ref]$owner)
        if ($owner -eq $Id) { return $h }
    }
}
function Send-Key([byte]$Key) {
    [Trial.Win]::keybd_event($Key, 0, 0, [UIntPtr]::Zero)
    [Trial.Win]::keybd_event($Key, 0, 2, [UIntPtr]::Zero)
}
function Wait-For([string]$What, [int]$Seconds, [scriptblock]$Test) {
    $end = (Get-Date).AddSeconds($Seconds)
    while (-not ($found = & $Test)) {
        if ($program.HasExited) { throw "the program ended with $($program.ExitCode) before: $What" }
        if ((Get-Date) -gt $end) { throw "did not happen in $Seconds s: $What" }
        Start-Sleep -Milliseconds 50
    }
    $found
}
# How far the worst place of the picture is from the colour of the game.
function Test-Picture([string]$File, [string[]]$Seek) {
    $raw = Join-Path $Folder "frame.raw"
    & $Ffmpeg -v error -y @Seek -i $File -frames:v 1 -vf "scale=64:48:flags=area" -pix_fmt rgb24 -f rawvideo $raw
    if ($LASTEXITCODE -ne 0) { throw "cannot read $File" }
    $b = [IO.File]::ReadAllBytes($raw)
    $worst = 0
    for ($i = 0; $i -lt $b.Length; $i += 3) {
        $d = [math]::Max([math]::Max([math]::Abs($b[$i] - 0x20), [math]::Abs($b[$i + 1] - 0xc0)), [math]::Abs($b[$i + 2] - 0x60))
        if ($d -gt $worst) { $worst = $d }
    }
    if ($worst -gt 24) { throw "$File shows something else than the game (off by $worst)" }
    $worst
}
function Get-Size([string]$File) {
    $text = & $Ffmpeg -hide_banner -i $File 2>&1 | Out-String
    if ($text -notmatch "Video:.*?(\d{2,5})x(\d{2,5})") { throw "no picture in $File" }
    "$($Matches[1])x$($Matches[2])"
}

$config = Join-Path $Folder "config.toml"
# "display" is what 0.1.0-alpha.1 saved for everybody; it must mean the game now.
@"
[capture]
target = "display"
draw_cursor = false
[clips]
directory = '$clips'
clip_seconds = 5
hotkey = "F23"
[hotkeys]
recording = ""
screenshot = "F24"
[audio]
game_audio = "off"
[detection]
extra_games = ["$(Split-Path $Game -Leaf)"]
"@ | Set-Content $config
$env:MEDALCRAFT_CONFIG = $config
$env:MEDALCRAFT_TEST_AUDIO_OUTPUT = "silent"
$program = $null; $playing = $null
try {
    $front = [Trial.Win]::GetForegroundWindow()
    $program = Start-Process $Exe "--background" -PassThru
    $log = Wait-For "log" 30 { Get-ChildItem (Join-Path $Folder "config.logs") -Filter *.log -ErrorAction Ignore | Select-Object -First 1 }
    [void](Wait-For "hotkeys" 60 { (Get-Content $log -Raw) -match "hotkey registered" })
    $overlay = Wait-For "overlay window" 10 { Find-Overlay $program.Id }
    $affinity = 0; [void][Trial.Win]::GetWindowDisplayAffinity($overlay, [ref]$affinity)
    if ($affinity -ne 0x11) { throw "recordings would show the overlay ($affinity)" }

    $watch = [Diagnostics.Stopwatch]::StartNew()
    $playing = Start-Process $Game 40 -PassThru
    if ($playing.WaitForExit(1000)) { throw "the game ended at once; build it with: cargo build -p medalcraft-platform --features windows-native --example trial_game" }
    [void](Wait-For "message about the game" 15 { [Trial.Win]::IsWindowVisible($overlay) })
    "message about the game after $([math]::Round($watch.Elapsed.TotalSeconds, 1)) s"
    [void](Wait-For "recording" 45 { (Get-Content $log -Raw) -match "capture started" })
    "recording after $([math]::Round($watch.Elapsed.TotalSeconds, 1)) s"
    if ((Get-Content $log -Raw) -notmatch "gfxcapture\(window\)") { throw "not the window is recorded" }
    # Long enough for a whole clip.
    Start-Sleep 7
    Send-Key 0x86
    $clip = Wait-For "clip" 20 { Get-ChildItem $clips -Recurse -Filter *.mp4 | Where-Object Name -NotLike ".*" | Select-Object -First 1 }
    [void](Wait-For "message about the clip" 5 { [Trial.Win]::IsWindowVisible($overlay) })
    "clip $(Get-Size $clip), off by $(Test-Picture $clip) at the start and $(Test-Picture $clip @('-sseof', '-1')) at the end"
    if ((Get-Size $clip) -ne "640x480") { throw "the clip has another shape than the game" }
    Send-Key 0x87
    $shot = Wait-For "screenshot" 20 { Get-ChildItem $clips -Recurse -Filter *.png | Where-Object { $_.FullName -notmatch "\.medalcraft" -and $_.Name -notlike ".*" } | Select-Object -First 1 }
    "screenshot $(Get-Size $shot), off by $(Test-Picture $shot)"
    if ((Get-Size $shot) -ne "640x480") { throw "the screenshot has another size than the game" }
    if ([Trial.Win]::GetForegroundWindow() -eq $overlay) { throw "the overlay took the focus" }
    if ($front -ne [Trial.Win]::GetForegroundWindow()) { "note: another window is in front now" }
    $playing.WaitForExit()
    [void](Wait-For "end of the recording" 15 { (Get-Content $log -Raw) -match "capture stops" })
    "the recording ended with the game"
} finally {
    if ($playing -and -not $playing.HasExited) { Stop-Process -Id $playing.Id -Force -Confirm:$false }
    if ($program -and -not $program.HasExited) {
        # Ends only the copies of this file, as the installer does.
        $quit = Start-Process $Exe "--quit" -PassThru
        if (-not $quit.WaitForExit(60000) -or -not $program.WaitForExit(10000)) { Stop-Process -Id $program.Id -Force -Confirm:$false }
    }
}
"passed; files: $Folder"
