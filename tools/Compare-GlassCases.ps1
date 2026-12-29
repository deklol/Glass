#Requires -Version 5.1
# Read-only. An optional UTF-8 CSV records ID,Status,Evidence for an authorised trial.
[CmdletBinding()]
param([ValidateNotNullOrEmpty()][string]$Csv)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Get-GlassLocalFile([string]$Path) {
    if ($Path -notmatch '^[a-z]:[\\/]' -or $Path.Substring(2).Contains(':')) {
        throw 'Use a local file on a fixed drive.'
    }
    $full = [IO.Path]::GetFullPath($Path)
    $part = [IO.Path]::GetPathRoot($full)
    if ([IO.DriveInfo]::new($part).DriveType -ne 'Fixed') { throw 'A fixed local drive is required.' }
    foreach ($name in $full.Substring(3).Split('\')) {
        if ($name -match '[. ]$|^(CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])(\.|$)') {
            throw "Invalid path component $name"
        }
        $part = [IO.Path]::Combine($part, $name)
        if ([IO.File]::GetAttributes($part) -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing linked path $part"
        }
    }
    $file = [IO.FileInfo]::new($full)
    if (-not $file.Exists -or $file.Length -eq 0) { throw "Missing or empty file $full" }
    $file
}

# Derive ordering from the checklists. A tick alone is never an observation.
$root = [IO.Path]::GetDirectoryName($PSScriptRoot)
$sources = [ordered]@{
    BAR = @('docs\desktop.md', 64)
    SET = @('docs\settings.md', 152)
    PAN = @('docs\panels.md', 53)
    WID = @('docs\widgets.md', 147)
    REF = @('docs\reference.md', 7)
    ADD = @('docs\additions.md', 24)
    UI  = @('crates\ui\README.md', 89)
}
$cases = [ordered]@{}
foreach ($prefix in $sources.Keys) {
    $source, $expected = $sources[$prefix]
    $doc = Get-GlassLocalFile ([IO.Path]::Combine($root, $source))
    $index = 0
    foreach ($line in [IO.File]::ReadLines($doc.FullName)) {
        if ($line -cnotmatch '^- \[[ xX]\] `([A-Z]+-[0-9]{3})`') { continue }
        $id = $Matches[1]
        $index++
        if ($id -cne ('{0}-{1:D3}' -f $prefix, $index)) { throw "Unexpected checklist ID $id in $source" }
        $cases.Add($id, $null)
    }
    if ($index -ne $expected) { throw "Expected $expected cases in $source, found $index." }
}

if ($PSBoundParameters.ContainsKey('Csv')) {
    $path = if ([IO.Path]::IsPathRooted($Csv)) { $Csv } else { [IO.Path]::Combine($PWD.ProviderPath, $Csv) }
    $file = Get-GlassLocalFile $path
    if ($file.Length -gt 1MB) { throw 'Case CSV exceeds 1 MiB.' }
    $rows = @(Import-Csv -LiteralPath $file.FullName -Encoding UTF8 -Header ID,Status,Evidence,Extra)
    if (-not $rows.Count -or $rows[0].ID -cne 'ID' -or $rows[0].Status -cne 'Status' -or
        $rows[0].Evidence -cne 'Evidence' -or $null -ne $rows[0].Extra) {
        throw 'Expected CSV header ID,Status,Evidence.'
    }
    foreach ($row in $rows | Select-Object -Skip 1) {
        $id = $row.ID
        if ($id -cnotmatch '^[A-Z]+-[0-9]{3}$' -or -not $cases.Contains($id)) { throw "Unknown case $id" }
        if ($cases[$id]) { throw "Repeated case $id" }
        if ($null -ne $row.Extra -or $row.Status -cnotin 'pass','fail','blocked') { throw "Invalid row for $id" }
        $name = $row.Evidence
        if ($name -or $row.Status -ne 'blocked') {
            if ([string]::IsNullOrWhiteSpace($name) -or $name.IndexOfAny([IO.Path]::GetInvalidFileNameChars()) -ge 0 -or
                $name -eq $file.Name) { throw "Expected a separate evidence filename alongside the CSV for $id" }
            [void](Get-GlassLocalFile ([IO.Path]::Combine($file.DirectoryName, $name)))
        }
        $cases[$id] = [ordered]@{ ID = $id; Status = $row.Status; Evidence = $name }
    }
}

$counts = @{ pass = 0; fail = 0; blocked = 0 }
$observations = @(foreach ($row in $cases.Values) {
    if ($row) {
        $counts[$row.Status]++
        $row
    }
})
$outstanding = @(foreach ($id in $cases.Keys) {
    if (-not $cases[$id] -or $cases[$id].Status -ne 'pass') { $id }
})
[ordered]@{
    Total = $cases.Count
    Observed = $counts.pass + $counts.fail
    Passed = $counts.pass
    Failed = $counts.fail
    Blocked = $counts.blocked
    Unreported = $cases.Count - $observations.Count
    Outstanding = $outstanding.Count
    OutstandingIDs = $outstanding
    Observations = $observations
} | ConvertTo-Json -Depth 4
