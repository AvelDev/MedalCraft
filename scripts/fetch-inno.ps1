# Puts the pinned Inno Setup compiler into a folder, without installing it in the system.
#   pwsh scripts/fetch-inno.ps1 -To <new folder> [-Setup <downloaded exe>]
param([Parameter(Mandatory)][string]$To, [string]$Setup)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Version = "7.1.1"
$Url = "https://github.com/jrsoftware/issrc/releases/download/is-$($Version.Replace('.', '_'))/innosetup-$Version-x64.exe"
$Sha256 = "8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0"
# Translations by users, which the installer of Inno Setup leaves out. From the same version of its
# repository, named by the commit; without them some languages of installer/languages.iss are missing.
$Commit = "2527da77ff7983514f535d19391a748c5d898336"
$Unofficial = @{
    Greek = "bea2f7732bc6d9d908b938dbd11fd26f659deb02c7b6b30853dc2064408198bd"
    Indonesian = "06232efff765902ddf7be78e39f1c5471b7e35f4c7c537deeb76692f3b5e208d"
    Romanian = "0da808af7190f59a72b1ef41e071e43ee33029492ae9a3629f7d99e2d48f6073"
    Vietnamese = "1ed7f5580df3a302a6955c72ddbfa8e3c3e24d5ed22ea85f55bad548859b3a19"
}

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
$languages = Join-Path $To "Languages/Unofficial"
New-Item -ItemType Directory -Force $languages | Out-Null
foreach ($name in $Unofficial.Keys) {
    $file = Join-Path $languages "$name.isl"
    Invoke-WebRequest "https://raw.githubusercontent.com/jrsoftware/issrc/$Commit/Files/Languages/Unofficial/$name.isl" -OutFile $file
    $got = (Get-FileHash $file -Algorithm SHA256).Hash
    if ($got -ne $Unofficial[$name]) {
        Remove-Item -Force $file
        throw "$name.isl checksum: expected $($Unofficial[$name]), got $got"
    }
}
Write-Output "Inno Setup $Version in $To"
