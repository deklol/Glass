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

function Open-GlassExportFile([string]$Folder, [string]$Name) {
    $source = Join-Path $Folder $Name
    if ([IO.File]::GetAttributes($source) -band [IO.FileAttributes]::ReparsePoint) { throw "Linked file $Name." }
    [IO.File]::OpenRead($source)
}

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
    $files['Release.json'] = Open-GlassExportFile $Kit 'Release.json'
    $record = $files['Release.json']
    if ($record.Length -gt 16KB -or (Get-FileHash -InputStream $record).Hash -ne $ReleaseHash) { throw 'Release record changed.' }
    $release = Get-Content -LiteralPath $record.Name -Encoding UTF8 -Raw | ConvertFrom-Json
    $version = [version]$release.Version
    if ($version.Revision -ne 0) { throw 'Expected a three-part release version with a zero MSIX revision.' }
    $upgrade = $release.PSObject.Properties['RecoveryVersion'] -or $release.PSObject.Properties['RecoveryHash']
    $suffix = if ($upgrade) { '-Upgrade' } else { '' }
    $target = Join-Path $folder.FullName "Glass-$($version.ToString(3))-Windows-x64$suffix.zip"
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
    foreach ($name in $expected.Keys) {
        if (!$files.Contains($name)) { $files[$name] = Open-GlassExportFile $Kit $name }
    }
    if ($upgrade) {
        # Test-GlassSetup checked both package signatures and their upgrade relationship.
        # Recheck the signed hash chain under locks, using only these two fixed entry names.
        $recovery = Join-Path $Kit 'Recovery'
        if ($release.Publisher -cne 'CN=Glass Local Signing' -or
            !$release.PSObject.Properties['RecoveryVersion'] -or !$release.PSObject.Properties['RecoveryHash'] -or
            ($release.RecoveryHash -notmatch '\A[a-f0-9]{64}\z') -or
            ([IO.File]::GetAttributes($recovery) -band [IO.FileAttributes]::ReparsePoint) -or
            [IO.Directory]::GetFileSystemEntries($recovery).Length -ne 2) {
            throw 'Expected a private upgrade with exactly two recovery files.'
        }
        $files['Recovery/Release.json'] = Open-GlassExportFile $recovery 'Release.json'
        $files['Recovery/Glass.msix'] = Open-GlassExportFile $recovery 'Glass.msix'
        $index = $files['Recovery/Release.json']
        $package = $files['Recovery/Glass.msix']
        if ($index.Length -gt 16KB -or (Get-FileHash -InputStream $index).Hash -ne $release.RecoveryHash) {
            throw 'Recovery record changed.'
        }
        $previous = Get-Content -LiteralPath $index.Name -Encoding UTF8 -Raw | ConvertFrom-Json
        if ($previous.Version -cne $release.RecoveryVersion -or $package.Length -gt 64MB -or
            (Get-FileHash -InputStream $package).Hash -ne $previous.Package) {
            throw 'Recovery package changed.'
        }
        $expected['Recovery/Release.json'] = $release.RecoveryHash
        $expected['Recovery/Glass.msix'] = $previous.Package
    }
    $needed = 1MB
    foreach ($inputFile in $files.Values) { $needed += $inputFile.Length }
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
