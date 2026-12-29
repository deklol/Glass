#Requires -Version 5.1
#Requires -PSEdition Desktop
# One evidence check in an operator-selected guest. This script never applies a package change.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Refusals','Isolated','Install','Upgrade','Rollback','Remove','Interrupted','Startup')][string]$Phase,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ReleaseHash,
    [Parameter(Mandatory)][string]$DisposableGuest,
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$VmCheckpoint,
    [guid]$Snapshot,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$SnapshotHash,
    [switch]$VerifyPoint,
    [switch]$AfterReboot
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Assert-GlassReboot([long]$CreatedTicks, [datetime]$Boot) {
    $bootTime = $Boot.ToUniversalTime()
    if ($CreatedTicks -le 0 -or $bootTime.Ticks -le $CreatedTicks -or $bootTime -gt [datetime]::UtcNow) {
        throw 'No later Windows boot found for this transaction.'
    }
}

function Assert-GlassPair($Processes, [datetime]$Boot) {
    if ($Processes.Count -ne 2) { throw 'Expected exactly one packaged supervisor and UI.' }
    $children = @($Processes | Where-Object { $_.ParentProcessId -in $Processes.ProcessId })
    if ($children.Count -ne 1) { throw 'Missing supervised Glass UI.' }
    $child = $children[0]
    $parent = $Processes | Where-Object ProcessId -eq $child.ParentProcessId
    if ($parent.CreationDate -lt $Boot -or $child.CreationDate -lt $parent.CreationDate -or
        $child.CommandLine -cnotmatch ('\s--supervised\s+' + $parent.ProcessId + '$')) {
        throw 'Unexpected supervisor identity or process start time.'
    }
}

if ($DisposableGuest -ne [Environment]::MachineName -or [string]::IsNullOrWhiteSpace($VmCheckpoint)) {
    throw 'Supply the exact disposable guest name and a checkpoint already taken outside this tool.'
}
$root = [IO.Path]::GetPathRoot($PSScriptRoot)
if ($root -notmatch '^[a-z]:\\$' -or [IO.DriveInfo]::new($root).DriveType -ne 'Fixed') {
    throw 'Use the signed kit on a fixed local volume.'
}
for ($path = $PSScriptRoot; $path; $path = [IO.Path]::GetDirectoryName($path)) {
    if ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'The release directory must not traverse links.'
    }
}

# Validate the independently pinned record before trusting any script hash.
$locks = [Collections.Generic.List[IDisposable]]::new()
function Confirm-GlassFile([string]$Path, [string]$Digest, [string]$Signer) {
    if ((Get-Item -LiteralPath $Path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Refusing a linked release file.'
    }
    $inputFile = [IO.File]::OpenRead($Path)
    $locks.Add($inputFile)
    if ($inputFile.Length -gt 128KB -or (Get-FileHash -InputStream $inputFile).Hash -ne $Digest) {
        throw "Release hash mismatch for $Path"
    }
    if ($Signer) {
        $trust = Get-AuthenticodeSignature -LiteralPath $Path
        if ($trust.Status -ne 'Valid' -or $trust.SignerCertificate.Thumbprint -ne $Signer) {
            throw "Untrusted signed script $Path"
        }
    }
}

try {
    $record = Join-Path $PSScriptRoot 'Release.json'
    Confirm-GlassFile $record $ReleaseHash
    $kit = Get-Content -LiteralPath $record -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($kit.Name -cne 'Glass.Desktop' -or $kit.Signer -notmatch '^[a-f0-9]{40}$') { throw 'Invalid release identity.' }
    $controller = Join-Path $PSScriptRoot 'Manage-Glass.ps1'
    Confirm-GlassFile $PSCommandPath $kit.Rehearsal $kit.Signer
    Confirm-GlassFile $controller $kit.Controller $kit.Signer
    Confirm-GlassFile (Join-Path $PSScriptRoot 'New-GlassRestorePoint.ps1') $kit.RestorePoint $kit.Signer

    if ($AfterReboot -and $Phase -in 'Refusals','Isolated','Interrupted') {
        throw 'AfterReboot requires a completed deployment transaction.'
    }
    if ($Phase -in 'Refusals','Isolated') {
        if ($VerifyPoint -or $SnapshotHash -or $PSBoundParameters.ContainsKey('Snapshot')) {
            throw 'This check does not use a transaction.'
        }
        $before = & $controller -Action Inspect -ReleaseHash $ReleaseHash
        if ($before.Registered) { throw 'This phase requires a clean guest account with no Glass registration.' }
        if ($Phase -eq 'Refusals') {
            & $controller -Action Install -ReleaseHash $ReleaseHash -WhatIf
            $wrong = if ($ReleaseHash -eq ('0' * 64)) { '1' * 64 } else { '0' * 64 }
            try {
                & $controller -Action Install -ReleaseHash $wrong -WhatIf
                throw 'Incorrect release digest was accepted.'
            } catch {
                if ($_.Exception.Message -ne "Content differs from the trusted record: $record") { throw }
            }
            try {
                & $controller -Action Rollback -ReleaseHash $ReleaseHash -WhatIf
                throw 'Rollback was accepted without a snapshot.'
            } catch {
                if ($_.Exception.Message -notlike 'Rollback requires a snapshot ID*') { throw }
            }
            $after = & $controller -Action Inspect -ReleaseHash $ReleaseHash
            if ($after.Registered) { throw 'A dry run changed package registration.' }
        }
        [pscustomobject]@{ Phase = $Phase; Registration = 'Absent'; PackageChangesRequested = $false }
        return
    }

    if (-not $Snapshot -or -not $SnapshotHash) { throw 'Supply the transaction ID and its original record digest.' }
    if ($AfterReboot) { $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime }
    if ($Phase -eq 'Startup') {
        # A running app can legitimately change preferences. This observation
        # supplements the closed-app Install check and never substitutes for it.
        if (-not $AfterReboot -or $VerifyPoint) { throw 'Use Startup with AfterReboot, following a verified installation.' }
        $state = & $controller -Action Inspect -ReleaseHash $ReleaseHash
        if (-not $state.Registered) { throw 'Expected the installed release.' }
        $receipt = Join-Path $state.BackupRoot ($Snapshot.ToString('N') + '\Snapshot.json')
        if ((Get-Item -LiteralPath (Split-Path -Parent $receipt) -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Unexpected linked transaction.'
        }
        Confirm-GlassFile $receipt $SnapshotHash
        $deployment = Get-Content -LiteralPath $receipt -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($deployment.Operation -ne 'Install' -or $deployment.Target -ne $ReleaseHash -or
            $deployment.Id -ne $Snapshot.ToString('N') -or $deployment.User -ne [Security.Principal.WindowsIdentity]::GetCurrent().User.Value) {
            throw 'Expected the original install record for this release and user.'
        }
        Assert-GlassReboot $deployment.CreatedUtcTicks $boot
        $package = Get-AppxPackage -Name 'Glass.Desktop'
        if ($package.PackageFullName -ne $state.Registered) { throw 'Registration changed during verification.' }
        $exe = Join-Path $package.InstallLocation 'glass.exe'
        $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
        $pair = @(Get-CimInstance Win32_Process -Filter "Name='glass.exe' AND SessionId=$session" |
            Where-Object ExecutablePath -eq $exe)
        Assert-GlassPair $pair $boot
        [pscustomobject]@{ Phase = $Phase; Boot = $boot; ObservedProcesses = $pair.Count; Registered = $state.Registered }
        return
    }
    $evidence = & $controller -Action Verify -ReleaseHash $ReleaseHash -Snapshot $Snapshot -SnapshotHash $SnapshotHash -VerifyPoint:$VerifyPoint
    if ($Phase -eq 'Interrupted') {
        if ($evidence.Completed) { throw 'This transaction completed. Select the matching completed phase.' }
    } elseif (-not $evidence.Completed -or $evidence.Operation -ne $Phase) {
        throw 'Missing completion evidence or wrong operation for this phase.'
    }
    if ($VerifyPoint -and $evidence.RestorePoint -ne 'Verified') { throw 'Restore point was not independently confirmed.' }
    if ($AfterReboot) {
        Assert-GlassReboot $evidence.CreatedUtcTicks $boot
        $evidence | Add-Member NoteProperty Boot $boot
    }
    $evidence
} finally {
    foreach ($file in $locks) { $file.Dispose() }
}
