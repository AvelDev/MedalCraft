# Collects the licence texts of the Rust crates inside the program. Used by package.ps1.
param([Parameter(Mandatory)]$Metadata, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = "Stop"

# From the program along normal dependencies; the others do not get into it.
$nodes = @{}
foreach ($n in $Metadata.resolve.nodes) { $nodes[$n.id] = $n }
$packages = @{}
foreach ($p in $Metadata.packages) { $packages[$p.id] = $p }
$todo = [Collections.Generic.Queue[string]]::new()
$todo.Enqueue(($Metadata.packages | Where-Object name -EQ "medalcraft-desktop").id)
$seen = [Collections.Generic.HashSet[string]]::new()
while ($todo.Count) {
    $id = $todo.Dequeue()
    if (-not $seen.Add($id)) { continue }
    foreach ($d in $nodes[$id].deps) {
        if ($d.dep_kinds | Where-Object { -not $_.kind }) { $todo.Enqueue($d.pkg) }
    }
}

$text = [Text.StringBuilder]::new("Rust crates inside MedalCraft and their licences`n")
$used = $seen | ForEach-Object { $packages[$_] } | Where-Object source | Sort-Object name, version
foreach ($p in $used) {
    [void]$text.Append("`n$('=' * 80)`n$($p.name) $($p.version): $($p.license)`n$($p.repository)`n")
    $folder = Split-Path $p.manifest_path
    $files = Get-ChildItem $folder -File | Where-Object Name -Match "^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)" | Sort-Object Name
    foreach ($f in $files) {
        [void]$text.Append("`n--- $($f.Name)`n$((Get-Content -Raw $f).Trim())`n")
    }
}
[IO.File]::WriteAllText($Out, $text.ToString().Replace("`r`n", "`n"))
Write-Output "licences of $(@($used).Count) crates"
