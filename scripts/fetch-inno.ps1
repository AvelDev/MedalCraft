# Puts the pinned Inno Setup compiler into a folder, without installing it in the system.
#   pwsh scripts/fetch-inno.ps1 -To <new folder> [-Setup <downloaded exe>]
param([Parameter(Mandatory)][string]$To, [string]$Setup)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Version = "7.1.1"
$Url = "https://github.com/jrsoftware/issrc/releases/download/is-$($Version.Replace('.', '_'))/innosetup-$Version-x64.exe"
$Sha256 = "8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0"

if (Test-Path $To) { throw "$To already exists" }
$To = [IO.Path]::GetFullPath($To, $PWD.Path)
$downloaded = $null
try {
    if (-not $Setup) {
        $downloaded = $Setup = Join-Path ([IO.Path]::GetTempPath()) "innosetup-$([guid]::NewGuid()).exe"
        Invoke-WebRequest $Url -OutFile $Setup
    }
    $got = (Get-FileHash $Setup -Algorithm SHA256).Hash
    if ($got -ne $Sha256) { throw "Inno Setup checksum: expected $Sha256, got $got" }
    $arguments = "/PORTABLE=1 /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /DIR=`"$To`""
    $done = Start-Process $Setup $arguments -Wait -PassThru
    if ($done.ExitCode -ne 0) { throw "Inno Setup ended with $($done.ExitCode)" }
} finally {
    if ($downloaded) { Remove-Item -Force -ErrorAction Ignore $downloaded }
}
if (-not (Test-Path "$To/ISCC.exe")) { throw "no ISCC.exe in $To" }
Write-Output "Inno Setup $Version in $To"
