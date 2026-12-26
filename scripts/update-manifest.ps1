# Describes the installer of a release for automatic updates; see docs/aktualizacje.md.
#   pwsh scripts/update-manifest.ps1 -Setup <MedalCraft-…-setup.exe> -Url <where it will be> -Out <folder> [-Channel alpha]
# Sign the result by hand, with a key that is not in the repository or on the server:
#   minisign -S -s <private key> -m <folder>/<channel>.json
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Url,
    [Parameter(Mandatory)][string]$Out,
    [ValidateSet("alpha", "beta", "stable")][string]$Channel = "alpha"
)
$ErrorActionPreference = "Stop"
if ((Split-Path -Leaf $Setup) -notmatch '^MedalCraft-(?<version>\d+\.\d+\.\d+(-(?<kind>alpha|beta|rc)\.\d+)?)-setup\.exe$') {
    throw "not a name of an installer: $Setup"
}
$version, $kind = $Matches.version, $Matches.kind
$allowed = @{ alpha = $null, "", "alpha", "beta", "rc"; beta = $null, "", "beta", "rc"; stable = $null, "" }
if ($kind -notin $allowed[$Channel]) { throw "version $version is not for the channel $Channel" }
if ($Url -notmatch '^https://' -or -not $Url.EndsWith("/" + (Split-Path -Leaf $Setup))) {
    throw "the address must begin with https:// and end with the name of the file"
}
$file = Get-Item $Setup
# The same as `Manifest` in crates/updates/src/manifest.rs.
$manifest = [ordered]@{
    format   = 1
    channel  = $Channel
    version  = $version
    packages = @([ordered]@{
            target = "windows-x86_64-setup"
            url    = $Url
            size   = $file.Length
            sha256 = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
        })
}
New-Item -ItemType Directory -Force $Out | Out-Null
$path = Join-Path (Resolve-Path $Out) "$Channel.json"
[IO.File]::WriteAllText($path, ($manifest | ConvertTo-Json -Depth 4).Replace("`r`n", "`n") + "`n")
Write-Output "$path - now sign it: minisign -S -s <private key> -m $path"
