#Requires -Version 5.1
# Portable, interactive trial. No automation of clicks, keys or system settings.
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('idle','desktop','switcher','mixed')][string]$Scenario = 'desktop',
    [switch]$AltTab,
    [string]$Baseline,
    [string]$Pins,
    [ValidateRange(1,3600)][int]$CloseAfterSeconds,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedHash
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Confirm-LocalPath([string]$Path) {
    if ($Path -notmatch '^[A-Za-z]:\\' -or $Path.Substring(2) -match '[:"]' -or
        [IO.Path]::GetFullPath($Path) -cne $Path -or
        [IO.DriveInfo]::new($Path.Substring(0,3)).DriveType -ne 'Fixed') {
        throw 'Use a full path on a fixed local drive.'
    }
    $current = $Path.Substring(0,3)
    foreach ($part in $Path.Substring(3).Split('\')) {
        if (!$part -or $part -match '[ .]$') { throw 'Invalid path component.' }
        $current = [IO.Path]::Combine($current, $part)
        if ([int][IO.File]::GetAttributes($current) -band 0x441400) {
            throw 'Refusing linked, offline or recall-on-access files.'
        }
    }
}

function Read-TrialFile([string]$Name, [int]$Limit = 64KB) {
    $path = [IO.Path]::Combine($run, $Name)
    Confirm-LocalPath $path
    if ([IO.FileInfo]::new($path).Length -gt $Limit) { throw 'Unexpected trial file size.' }
    [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8)
}

function Get-ExplorerIds {
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    (Get-Process -Name explorer -ErrorAction SilentlyContinue |
        Where-Object SessionId -eq $session | Sort-Object Id |
        ForEach-Object { "$($_.Id)/$($_.StartTime.Ticks)" }) -join ','
}

function Find-NativeFault([int]$ChildId, [datetime]$Start, [datetime]$End) {
    # Exact PID, executable and time interval. Never copy whole Application events.
    $query = @{ LogName='Application'; ProviderName='Application Error'; Id=1000
        StartTime=$Start; EndTime=$End.AddSeconds(3) }
    foreach ($entry in Get-WinEvent -FilterHashtable $query -MaxEvents 64 -ErrorAction SilentlyContinue) {
        $fields = @{}
        foreach ($field in ([xml]$entry.ToXml()).Event.EventData.Data) {
            $fields[$field.Name] = $field.InnerText
        }
        if ($fields.AppName -ne 'glass.exe' -or $fields.AppPath -ne $exe -or
            $fields.ProcessId -notmatch '^(0x[0-9a-f]+|\d+)$' -or [long]$fields.ProcessId -ne $ChildId) { continue }
        $fault = @{}
        foreach ($key in 'ExceptionCode','FaultingOffset') {
            if ($fields[$key] -match '^(0x)?[0-9a-f]{1,16}$') { $fault[$key] = $fields[$key] }
        }
        if ($fields.ModuleName -match '^[a-z0-9_.-]{1,80}\.(dll|exe)$') { $fault.Module = $fields.ModuleName }
        return $fault
    }
}

function Test-TrialEvidence([int]$Code) {
    $start = Read-TrialFile 'start.json' | ConvertFrom-Json
    $finish = Read-TrialFile 'finish.json' | ConvertFrom-Json
    $metrics = Read-TrialFile 'performance.json' | ConvertFrom-Json
    if ($start.schema -ne 1 -or $start.pid -ne $child.Id -or $start.scenario -cne $scenario -or
        $start.alt_tab -ne $AltTab.IsPresent -or $start.comparison -ne [bool]$Baseline -or
        $finish.schema -ne 1 -or $finish.exit -ne $Code -or $finish.panic -or
        $null -ne $finish.host_error -or $finish.journal_error -or $finish.dropped -ne 0 -or
        $metrics.schema -ne 1 -or $metrics.status -cne $finish.performance -or
        (Read-TrialFile 'panic.log' 8KB).Length -ne 0) { throw 'Incomplete or failed trial.' }
    $report.performance = $metrics.status
    $report.issues = @($metrics.issues)
    $report.regressions = @($metrics.regressions)
    $counts = @{}
    $held = @{ shortcut=$false; 'return'=$false }
    foreach ($line in (Read-TrialFile 'events.jsonl' 4MB).Split([char]10)) {
        if (!$line) { continue }
        $event = $line | ConvertFrom-Json
        $name = $event.event
        $counts[$name] = 1 + [int]$counts[$name]
        if ($name -match '^(shortcut|return)\.(installed|released)$') {
            $install = $Matches[2] -eq 'installed'
            if ($event.value -ne 1 -or $held[$Matches[1]] -eq $install) { throw 'Shortcut imbalance.' }
            $held[$Matches[1]] = $install
        }
        if ($name -in 'shortcut.denied','shortcut.paused','overlay.error','graphics.failed','return.denied' -or
            ($name -in 'settings.load','settings.finish','switch.open' -and $event.value -ne 1)) {
            throw 'Trial recorded a failed operation.'
        }
    }
    $report.counts = $counts
    foreach ($required in 'trial.start','dispatcher.ready','host.windowed','graphics.ready','settings.load',
        'settings.finish','shutdown.complete','host.exit') {
        if (!$counts[$required]) { throw 'Missing lifecycle event.' }
    }
    if ($held.shortcut -or $held['return'] -or $AltTab.IsPresent -ne [bool]$counts['shortcut.installed'] -or
        [int]$counts['host.overlay'] -ne [int]$counts['return.installed']) {
        throw 'No balanced shortcut evidence.'
    }
    $expected = @{ recorded=0; ok=0; regression=3; inconclusive=4 }
    if (!$expected.ContainsKey($metrics.status) -or $Code -ne $expected[$metrics.status]) {
        throw 'Exit code disagrees with performance report.'
    }
}

$scenario = $Scenario.ToLowerInvariant()
if (!$AltTab -and $scenario -in 'switcher','mixed') { throw 'Switch trials require -AltTab.' }
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if ([Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run the trial in a standard, non-elevated session.'
}
$target = [IO.Path]::Combine([IO.Path]::GetDirectoryName($PSScriptRoot), 'target')
$exe = [IO.Path]::Combine($target, 'trial\glass.exe')
$pdb = [IO.Path]::ChangeExtension($exe, 'pdb')
Confirm-LocalPath $exe
Confirm-LocalPath $pdb
$parent = [IO.Path]::Combine($target, 'trials')
$id = [datetime]::UtcNow.ToString('yyyyMMdd-HHmmss') + '-' + [guid]::NewGuid().ToString('N')
$run = [IO.Path]::Combine($parent, $id)
$arguments = '--trial "' + $run + '" --scenario ' + $scenario
if ($AltTab) { $arguments += ' --alt-tab' }
if ($Pins) {
    Confirm-LocalPath $Pins
    $arguments += ' --pins "' + $Pins + '"'
}
if ($Baseline) {
    Confirm-LocalPath $Baseline
    if ([IO.Path]::GetFileName($Baseline) -cne 'performance.json') { throw 'Expected performance.json.' }
    $arguments += ' --baseline "' + $Baseline + '"'
}
if (Get-Process -Name glass -ErrorAction SilentlyContinue) { throw 'Close any existing Glass process first.' }
if (!$PSCmdlet.ShouldProcess($exe, "Run a portable $scenario trial, Alt+Tab = $AltTab")) { return }
[void][IO.Directory]::CreateDirectory($parent)
Confirm-LocalPath $parent
$locks = [Collections.Generic.List[IDisposable]]::new()
try {
    foreach ($file in $exe,$pdb) { $locks.Add([IO.File]::OpenRead($file)) }
    $hash = (Get-FileHash -InputStream $locks[0]).Hash
    if ($ExpectedHash -and $hash -ne $ExpectedHash) { throw 'Trial build identity mismatch.' }
    $report = [ordered]@{
        schema=1; build=$hash; symbols=(Get-FileHash -InputStream $locks[1]).Hash
        scenario=$scenario; alt_tab=$AltTab.IsPresent; state='incomplete'; native_fault=$null
        performance=$null; issues=@(); regressions=@(); counts=@(); close_sent=$null
        explorer_unchanged=$false; shortcut_manual_check_required=$true; exit=$null
    }
    $observer = [IO.File]::Open($run + '.observer.json', 'CreateNew', 'Write', 'None')
    $locks.Add($observer)
    $before = Get-ExplorerIds
    if (!$before) { throw 'No Explorer desktop was found.' }
    $launch = [Diagnostics.ProcessStartInfo]::new($exe, $arguments)
    $launch.UseShellExecute = $false
    $launch.WorkingDirectory = [IO.Path]::GetDirectoryName($exe)
    $child = [Diagnostics.Process]::Start($launch)
    $locks.Add($child)
    Write-Host "Trial $id, Glass PID $($child.Id). Close Glass normally to finish."
    if ($CloseAfterSeconds -and !$child.WaitForExit($CloseAfterSeconds * 1000)) {
        $child.Refresh()
        try { $report.close_sent = $child.CloseMainWindow() }
        catch [InvalidOperationException] { $report.close_sent = $false }
        if (!$child.WaitForExit(15000)) { Write-Warning 'Still running. Close the trial manually. No forced stop was issued.' }
    }
    $child.WaitForExit()
    $report.exit = $child.ExitCode
    $status = 2
    try {
        $report.explorer_unchanged = (Get-ExplorerIds) -eq $before
        Test-TrialEvidence $child.ExitCode
        if ($report.explorer_unchanged -and $report.close_sent -ne $false) {
            $report.state = 'shutdown-recorded'
            $status = $child.ExitCode
        }
    } catch {
        Write-Warning 'Trial failed or evidence is incomplete. Inspect the journal and panic log.'
        if ($child.ExitCode -notin 0,2,3,4) {
            $report.state = 'abnormal-exit'
            $status = 1
            try { $report.native_fault = Find-NativeFault $child.Id $child.StartTime $child.ExitTime }
            catch { Write-Warning 'Native fault details unavailable.' }
        }
    }
    $json = $report | ConvertTo-Json -Depth 8
    $bytes = [Text.Encoding]::UTF8.GetBytes($json)
    $observer.Write($bytes, 0, $bytes.Length)
    $observer.Flush($true)
    $json
} finally {
    foreach ($handle in $locks) { $handle.Dispose() }
}
exit $status
