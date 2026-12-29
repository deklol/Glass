#Requires -Version 5.1
#Requires -PSEdition Desktop
# Export a signed release without invoking its launcher or deployment controller.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Kit,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{64}$')][string]$SetupHash,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{64}$')][string]$ReleaseHash,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][string]$Destination
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression

function Write-GlassArchive([IO.Stream]$Stream, $Files) {
    $zip = [IO.Compression.ZipArchive]::new($Stream, 'Create', $true)
    try {
        foreach ($name in $Files.Keys) {
            $reader = $Files[$name]
            $reader.Position = 0
            $entry = $zip.CreateEntry($name).Open()
            try { $reader.CopyTo($entry) } finally { $entry.Dispose() }
        }
    } finally { $zip.Dispose() }
}

function Assert-GlassArchive([IO.Stream]$Stream, $Expected) {
    $Stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($Stream, 'Read', $true)
    try {
        if ($zip.Entries.Count -ne $Expected.Count) { throw 'Unexpected ZIP entry count.' }
        $index = 0
        foreach ($name in $Expected.Keys) {
            $entry = $zip.Entries[$index++]
            if ($entry.FullName -cne $name) { throw "Unexpected ZIP entry in place of $name." }
            $reader = $entry.Open()
            try {
                if ((Get-FileHash -InputStream $reader -Algorithm SHA256).Hash -ne $Expected[$name]) {
                    throw "ZIP verification failed for $name."
                }
            } finally { $reader.Dispose() }
        }
    } finally { $zip.Dispose() }
}

# Hold the guide across verification and export so it stays identical to the packaged copy.
$guide = Join-Path (Split-Path -Parent $PSScriptRoot) 'docs\accounts.html'
$files = [ordered]@{}
try {
    if ([IO.File]::GetAttributes($guide) -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked account guide.' }
    $files['accounts.html'] = [IO.File]::OpenRead($guide)
    & (Join-Path $PSScriptRoot 'Test-GlassSetup.ps1') -Kit $Kit -SetupHash $SetupHash -ReleaseHash $ReleaseHash -Thumbprint $Thumbprint

    $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
    if ($path -notmatch '^[A-Za-z]:\\') { throw 'Choose a local output folder.' }
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($path))
    if ($drive.DriveType -ne 'Fixed') { throw 'Choose a fixed output drive.' }
    $folder = Get-Item -LiteralPath $path -Force
    if ($folder -isnot [IO.DirectoryInfo]) { throw 'Choose an existing output folder.' }
    for ($dir = $folder; $dir; $dir = $dir.Parent) {
        if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Choose a folder without links.' }
    }
    $record = Join-Path $Kit 'Release.json'
    if ([IO.File]::GetAttributes($record) -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked release record.' }
    $files['Release.json'] = [IO.File]::OpenRead($record)
    if ((Get-FileHash -InputStream $files['Release.json']).Hash -ne $ReleaseHash) { throw 'Release record changed.' }
    $release = Get-Content -LiteralPath $record -Encoding UTF8 -Raw | ConvertFrom-Json
    $version = [version]$release.Version
    if ($version.Revision -ne 0) { throw 'Expected a three-part release version with a zero MSIX revision.' }
    $target = Join-Path $folder.FullName "Glass-$($version.ToString(3))-Windows-x64.zip"
    if (Test-Path -LiteralPath $target) { throw "Refusing to overwrite $target." }
    $expected = [ordered]@{
        'accounts.html' = (Get-FileHash -InputStream $files['accounts.html']).Hash
        'Release.json' = $ReleaseHash
        'GlassSetup.exe' = $SetupHash
        'Setup-Glass.ps1' = $release.Setup
        'Manage-Glass.ps1' = $release.Controller
        'New-GlassRestorePoint.ps1' = $release.RestorePoint
        'Test-GlassDeployment.ps1' = $release.Rehearsal
        'Glass.msix' = $release.Package
    }
    $needed = 1MB
    foreach ($name in $expected.Keys) {
        if (!$files.Contains($name)) {
            $source = Join-Path $Kit $name
            if ([IO.File]::GetAttributes($source) -band [IO.FileAttributes]::ReparsePoint) { throw "Linked file $name." }
            $files[$name] = [IO.File]::OpenRead($source)
        }
        $needed += $files[$name].Length
    }
    if ($drive.AvailableFreeSpace -lt $needed) { throw 'Insufficient ZIP space.' }
    $partial = Join-Path $folder.FullName ("Glass-" + [guid]::NewGuid().ToString('N') + '.partial')
    $stream = [IO.File]::Open($partial, 'CreateNew', 'ReadWrite', 'None')
    try {
        try {
            Write-GlassArchive $stream $files
            Assert-GlassArchive $stream $expected
            $stream.Position = 0
            $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
        } finally { $stream.Dispose() }
        [IO.File]::Move($partial, $target)
    } catch {
        [IO.File]::Delete($partial)
        throw
    }
    Write-Output "Verified $target" "ZIP SHA256 $hash"
} finally {
    foreach ($file in $files.Values) { $file.Dispose() }
}
