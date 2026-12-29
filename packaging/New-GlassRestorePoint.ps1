#Requires -Version 5.1
#Requires -PSEdition Desktop
#Requires -RunAsAdministrator
# The only elevated operation. No user paths, package contents or release scripts are loaded.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][guid]$Transaction,
    [Parameter(Mandatory)][ValidateSet('Create','Verify')][string]$Mode,
    [ValidateRange(1,16777215)][int]$Sequence,
    [long]$EarliestUtc,
    [ValidateRange(1,9223372036854775807)][long]$ManualPointRecord
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$WarningPreference = 'Stop'

function Get-GlassManualIdentity($Event, [long]$Id, [datetime]$ReferenceUtc) {
    if ($Event.Id -ne 8194 -or $Event.ProviderName -cne 'System Restore' -or $Event.RecordId -ne $Id -or
        $Event.Properties.Count -lt 2 -or
        $Event.Properties[0].Value.Trim().Trim('"') -ne (Join-Path ([Environment]::SystemDirectory) 'SystemPropertiesProtection.exe')) {
        throw 'Expected a successful manual Windows System Protection checkpoint.'
    }
    $time = $Event.TimeCreated.ToUniversalTime()
    $name = [string]$Event.Properties[1].Value
    if ([string]::IsNullOrWhiteSpace($name) -or $time -gt $ReferenceUtc -or $time -lt $ReferenceUtc.AddHours(-1)) {
        throw 'The manual restore point must have been created in the hour before deployment.'
    }
    [pscustomobject]@{ Name = $name; Time = $time }
}

function Get-GlassCheckpointFailure([Exception]$Fault) {
    # A fixed registry value name identifies the frequency warning across languages.
    if ($Fault -is [Management.Automation.ActionPreferenceStopException] -and
        $Fault.Message.Contains('SystemRestorePointCreationFrequency')) { return 0x46000003 }
    $cause = $Fault.GetBaseException()
    if ($cause.HResult -eq 0x80070422 -or
        ($cause -is [ComponentModel.Win32Exception] -and $cause.NativeErrorCode -eq 1058)) { return 0x46000002 }
    return 0x46000001
}

try {
    $description = "Glass $($Transaction.ToString('N'))"
    if ($ManualPointRecord) {
        if (($Mode -eq 'Create' -and ($Sequence -or $EarliestUtc)) -or
            ($Mode -eq 'Verify' -and (-not $Sequence -or $EarliestUtc -le 0))) { exit 10 }
        $reference = if ($Mode -eq 'Create') { [datetime]::UtcNow } else { [datetime]::new($EarliestUtc, [DateTimeKind]::Utc) }
        $event = Get-WinEvent -LogName Application -FilterXPath "*[System[EventRecordID=$ManualPointRecord]]" -MaxEvents 1
        $manual = Get-GlassManualIdentity $event $ManualPointRecord $reference
        $description = $manual.Name
        $started = $manual.Time.AddMinutes(-5)
        $last = 0
    } elseif ($Mode -eq 'Create') {
        if ($Sequence -or $EarliestUtc) { exit 10 }
        $last = 0L
        foreach ($point in Get-ComputerRestorePoint) {
            $last = [Math]::Max($last, [long]$point.SequenceNumber)
        }
        $started = [DateTime]::UtcNow.AddSeconds(-1)
        Checkpoint-Computer -Description $description -RestorePointType APPLICATION_INSTALL
    } else {
        if (-not $Sequence -or $EarliestUtc -le 0) { exit 10 }
        $last = $Sequence - 1
        $started = [DateTime]::new($EarliestUtc, [DateTimeKind]::Utc).AddSeconds(-1)
    }
    $created = @(Get-ComputerRestorePoint | Where-Object {
        $_.Description -ceq $description -and $_.SequenceNumber -gt $last -and
            (-not $ManualPointRecord -or
             [Management.ManagementDateTimeConverter]::ToDateTime($_.CreationTime).ToUniversalTime() -ge $started)
    })
    if ($created.Count -ne 1) { exit 0x46000001 }

    $time = [Management.ManagementDateTimeConverter]::ToDateTime($created[0].CreationTime).ToUniversalTime()
    $observed = [long]$created[0].SequenceNumber
    if ($time -lt $started -or $time -gt [DateTime]::UtcNow.AddSeconds(1) -or
        ($ManualPointRecord -and $time -gt $manual.Time.AddSeconds(2)) -or
        $observed -lt 1 -or $observed -gt 0xFFFFFF -or
        ($Mode -eq 'Verify' -and $observed -ne $Sequence)) { exit 0x46000001 }
    # Distinguish verified results from ordinary shell success, cancellation and startup errors.
    exit (0x47000000 + $observed)
} catch {
    if ($_.FullyQualifiedErrorId -match '^(SystemRestoreServiceDisabled|ServiceDisabled),') { exit 0x46000002 }
    exit (Get-GlassCheckpointFailure $_.Exception)
}
