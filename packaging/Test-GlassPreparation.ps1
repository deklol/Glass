#Requires -Version 5.1
#Requires -PSEdition Desktop
# Offline checks only. No deployment, elevation, real account data or application launch.
[CmdletBinding()]
param([switch]$ValidatePackage)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$InAppUpdate = $false

# Load only the named functions. Neither script's entry point may execute here.
$required = @('Get-GlassManualIdentity','Assert-GlassStartup','Assert-GlassPath','Open-GlassInput','Read-GlassSettings',
    'Get-GlassHookText','Assert-GlassHook','Get-GlassCodex','Remove-GlassCodex','Assert-GlassPair','Assert-GlassReboot',
    'Read-GlassTrial','Get-GlassSettings','Assert-GlassPhotos','Copy-GlassVerified',
    'Assert-GlassHelper','Assert-GlassUpgrade','Test-GlassCheckpointRequired','Restore-GlassUpdate','Initialize-GlassDesktop',
    'Test-GlassCloseSupport','Assert-GlassCloseTask','Set-GlassClosePermission','Enable-GlassCloseAfterInstall','Invoke-GlassClosePlan',
    'Restore-GlassSettings','Restore-GlassPhotos','New-GlassLogo','Save-GlassSnapshot','Read-GlassSnapshot')
foreach ($scriptName in 'Manage-Glass.ps1','Build-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1') {
    $errors = $null
    $ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot $scriptName),[ref]$null,[ref]$errors)
    if ($errors.Count) { throw $errors[0] }
    foreach ($item in $ast.EndBlock.Statements) {
        if ($item -is [Management.Automation.Language.FunctionDefinitionAst] -and $item.Name -in $required) {
            . ([scriptblock]::Create($item.Extent.Text))
        }
    }
}

function Assert-Refused([scriptblock]$Check) {
    try { & $Check } catch { return }
    throw "Expected refusal for $Check"
}

$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'AppxManifest.xml') -Raw
$release = [pscustomobject]@{StartupTask='GlassDesktop'}
Assert-GlassStartup ([xml]$manifest) $release
foreach ($invalid in @(
    $manifest.Replace('Enabled="false"', 'Enabled="true"')
    $manifest.Replace('Enabled="false"', 'Enabled="false" Parameters="other"')
    $manifest.Replace('TaskId="GlassDesktop"', 'TaskId="Other"')
    $manifest.Replace('Executable="glass.exe"', 'Executable="other.exe"')
    $manifest.Replace('windows.startupTask','windows.appExecutionAlias')
    $manifest.Replace('</Extensions>', '<uap5:Extension/></Extensions>')
    $manifest.Replace('windows10/5','windows10/6')
    ($manifest -replace '(?s)<Extensions>.*?</Extensions>', '')
)) {
    Assert-Refused { Assert-GlassStartup ([xml]$invalid) $release }
}
$legacy = [pscustomobject]@{}
Assert-Refused { Assert-GlassStartup ([xml]$manifest) $legacy }
Assert-GlassStartup ([xml]($manifest -replace '(?s)<Extensions>.*?</Extensions>', '')) $legacy

Initialize-GlassDesktop
# Only synthetic objects reach these checks. Never load Task Scheduler or run a helper.
& {
    $kit = [pscustomobject]@{Data=[pscustomobject]@{Version='0.1.27.0'; CloseHelper='A'*64; Signer='B'*40}}
    $sid = 'S-1-5-21-111-222-333-1001'
    $user = [pscustomobject]@{User=[pscustomobject]@{Value=$sid}}
    $install = 'C:\Fixture\Glass'
    $exe = Join-Path $install 'glass-close.exe'
    $exec = [pscustomobject]@{ Type=0; Path=$exe; Arguments=''; WorkingDirectory='' }
    $actions = [pscustomobject]@{ Count=1; Exec=$exec }
    $actions | Add-Member ScriptMethod Item { param($index) if ($index -ne 1) { throw 'Bad index.' }; $this.Exec }
    $task = [pscustomobject]@{
        Path="\Glass.Close.$sid"; Owner='O:BA'; Enabled=$true
        Definition=[pscustomobject]@{
            RegistrationInfo=[pscustomobject]@{Source='Glass.Desktop.Close.v1'}
            Principal=[pscustomobject]@{UserId=$sid; LogonType=3; RunLevel=1}
            Triggers=[pscustomobject]@{Count=0}; Actions=$actions
        }
    }
    $task | Add-Member ScriptMethod GetSecurityDescriptor { param($flags) if ($flags -ne 1) { throw 'Only read owner.' }; $this.Owner }
    Assert-GlassCloseTask $task $sid $exe
    foreach ($change in @(
        @{ Object=$task; Key='Owner'; Value="O:$sid" }
        @{ Object=$task; Key='Path'; Value='\Other' }
        @{ Object=$task.Definition.Principal; Key='UserId'; Value='S-1-5-18' }
        @{ Object=$task.Definition.RegistrationInfo; Key='Source'; Value='Other' }
        @{ Object=$task.Definition.Triggers; Key='Count'; Value=1 }
        @{ Object=$actions; Key='Count'; Value=2 }
        @{ Object=$exec; Key='Path'; Value='C:\Other.exe' }
        @{ Object=$exec; Key='Arguments'; Value='extra' }
    )) {
        $prop = $change.Object.PSObject.Properties[$change.Key]
        $before = $prop.Value
        $prop.Value = $change.Value
        Assert-Refused { Assert-GlassCloseTask $task $sid $exe }
        $prop.Value = $before
    }
    $mock = @{ Present=$false; Calls=0; Cancel=$false; Verified=$false; Pin=$false }
    function Get-GlassRegistration { [pscustomobject]@{InstallLocation=$install} }
    function Assert-GlassRegistration($Package,$Release) { $mock.Verified = $true }
    function Open-GlassInput($Path,$Hash,$Limit,$Signer) {
        if (!$mock.Verified -or $Path -ne $exe -or $Hash -ne ('A'*64) -or $Signer -ne ('B'*40) -or $Limit -ne 16MB) {
            throw 'Wrong helper verification.'
        }
        $mock.Pin = $true
    }
    function Get-GlassCloseTask($Sid,$Executable) { if ($mock.Present) { $task } }
    function Start-Process($FilePath,$Verb,$WindowStyle,[switch]$Wait,[switch]$PassThru,$ArgumentList) {
        if (!$mock.Pin -or $FilePath -ne $exe -or $Verb -ne 'RunAs' -or $WindowStyle -ne 'Hidden' -or !$Wait -or !$PassThru -or
            $ArgumentList.Count -ne 2 -or $ArgumentList[1] -ne $sid -or $ArgumentList[0] -notin '--enable','--disable') {
            throw 'Unexpected helper request.'
        }
        $mock.Calls++
        if ($mock.Cancel) { throw 'Cancelled fixture.' }
        $mock.Present = $ArgumentList[0] -eq '--enable'
        $result = [pscustomobject]@{ExitCode=0}
        $result | Add-Member ScriptMethod Dispose {}
        $result
    }
    foreach ($legacyVersion in '0.1.25.0','0.1.26.0') {
        $kit.Data.Version = $legacyVersion
        Assert-Refused { Set-GlassClosePermission $kit $true }
        Assert-Refused { Set-GlassClosePermission $kit $false }
    }
    $kit.Data.Version = '0.1.27.0'
    Set-GlassClosePermission $kit $false
    if ($mock.Calls) { throw 'Unexpected elevation for missing or legacy permission.' }
    Set-GlassClosePermission $kit $true
    if (!$mock.Present) { throw 'Enable missed.' }
    $InAppUpdate = $true
    Assert-Refused { Set-GlassClosePermission $kit $false }
    if (!$mock.Present -or $mock.Calls -ne 1) { throw 'In-app update tried to change administrator permission.' }
    $InAppUpdate = $false
    $mock.Cancel = $true
    Assert-Refused { Set-GlassClosePermission $kit $false }
    if (!$mock.Present) { throw 'Failed disable must block removal.' }
    $mock.Cancel = $false
    Set-GlassClosePermission $kit $false
    $mock.Cancel = $true
    $result = Enable-GlassCloseAfterInstall $kit 6>&1
    if ($mock.Present -or $mock.Calls -ne 4 -or "$result" -notlike 'Administrator close was declined*') {
        throw 'Failed optional enable was misreported.'
    }
    function Lock-GlassDeployment { $mock.Locked = $true }
    $control = [pscustomobject]@{Commit=$false}
    $control | Add-Member ScriptMethod ShouldProcess { param($name,$description) $this.Commit }
    $package = [pscustomobject]@{PackageFullName='Glass.Desktop_Test'}
    $options = @{Action='EnableClose'; ReleaseHash='A'*64; WhatIf=$true}
    Assert-Refused { Invoke-GlassClosePlan $null $kit $options $control }
    Assert-Refused { Invoke-GlassClosePlan $package $kit @{Action='Remove'} $control }
    foreach ($key in 'EnableAdminClose','Restart','RemoveCodex','PreviousRelease','TrialSettings','Snapshot') {
        $mixed = $options.Clone()
        $mixed[$key] = $true
        Assert-Refused { Invoke-GlassClosePlan $package $kit $mixed $control }
    }
    Invoke-GlassClosePlan $package $kit $options $control
    if ($mock.Calls -ne 4 -or $mock.ContainsKey('Locked')) { throw 'Dry run changed permission.' }
    $control.Commit = $true
    $options.Remove('WhatIf')
    Assert-Refused { Invoke-GlassClosePlan $package $kit $options $control }
    $mock.Cancel = $false
    $result = Invoke-GlassClosePlan $package $kit $options $control 6>&1
    if (!$mock.Locked -or !$mock.Present -or "$result" -notlike 'Administrator close enabled*') { throw 'Retry failed.' }
    $options.Action = 'DisableClose'
    $result = Invoke-GlassClosePlan $package $kit $options $control 6>&1
    if ($mock.Present -or "$result" -notlike 'Administrator close disabled*') { throw 'Revoke failed.' }
    # A present but disabled task must fail enable verification and still be retired.
    $task.Enabled = $false
    Assert-Refused { Set-GlassClosePermission $kit $true }
    if (!$mock.Present) { throw 'Disabled registration fixture was not created.' }
    Set-GlassClosePermission $kit $false
    if ($mock.Present) { throw 'Disabled registration survived removal.' }
}
$oldKit = [pscustomobject]@{Data=[pscustomobject]@{Version='0.1.1.0'; Publisher='CN=Test'; Signer='A'*40}; Path='fixture.msix'}
$newKit = [pscustomobject]@{Data=[pscustomobject]@{Version='0.1.3.0'; Publisher='CN=Test'; Signer='A'*40}}
Assert-GlassUpgrade $oldKit $newKit
Assert-Refused { Assert-GlassUpgrade $newKit $oldKit }
Assert-Refused { Assert-GlassUpgrade $newKit $newKit }
$newKit.Data.Signer = 'B'*40
Assert-Refused { Assert-GlassUpgrade $oldKit $newKit }
$newKit.Data.Signer = $oldKit.Data.Signer
if ((Test-GlassCheckpointRequired Install $true $oldKit) -or
    -not (Test-GlassCheckpointRequired Install $true $null) -or
    -not (Test-GlassCheckpointRequired Rollback $true $newKit) -or
    (Test-GlassCheckpointRequired Remove $false $oldKit)) { throw 'Checkpoint policy mismatch.' }

# Shadow each deployment operation inside a private scope. Never touch AppX.
& {
    $events = [Collections.Generic.List[string]]::new()
    function Get-GlassRegistration {
        if ($events.Contains('rollback')) { return $oldKit.Data }
        $newKit.Data
    }
    function Get-GlassPair($Package) { return $null }
    function Assert-GlassClosed($Package) {}
    function Assert-GlassRegistration($Package, $Kit) {
        if ($Package.Version -ne $Kit.Data.Version) { throw 'Unexpected release.' }
    }
    function Get-GlassSettings($Package) { 'unchanged' }
    function Add-AppxPackage([string]$Path, [switch]$ForceUpdateFromAnyVersion) {
        if ($Path -ne $oldKit.Path -or -not $ForceUpdateFromAnyVersion) { throw 'Wrong rollback operation.' }
        $events.Add('rollback')
    }
    function Start-GlassDesktop($Package) { $events.Add('start') }
    Assert-Refused { Restore-GlassUpdate $oldKit $newKit 'changed' $true }
    Assert-Refused { Restore-GlassUpdate $oldKit $newKit 'unchanged' $false }
    if ($events.Count) { throw 'Unsafe rollback attempted.' }
    $WarningPreference = 'SilentlyContinue'
    Restore-GlassUpdate $oldKit $newKit 'unchanged' $true
    if (($events -join ',') -ne 'rollback,start') { throw 'Recovery did not reopen the prior release.' }
}

$now = [datetime]::UtcNow
$manual = [pscustomobject]@{
    Id=8194; ProviderName='System Restore'; RecordId=7; TimeCreated=$now.AddMinutes(-10)
    Properties=@([pscustomobject]@{Value=(Join-Path ([Environment]::SystemDirectory) 'SystemPropertiesProtection.exe')},[pscustomobject]@{Value='manual test'})
}
if ((Get-GlassManualIdentity $manual 7 $now).Name -cne 'manual test') { throw 'Manual restore point identity mismatch.' }
Assert-Refused { Get-GlassManualIdentity $manual 8 $now }
Assert-Refused { Get-GlassManualIdentity $manual 7 $now.AddHours(1) }
Assert-Refused { Get-GlassManualIdentity $manual 7 $now.AddHours(-1) }
$manual.Properties[0].Value = 'Other.exe'
Assert-Refused { Get-GlassManualIdentity $manual 7 $now }
$boot = [datetime]::UtcNow.AddMinutes(-10)
Assert-GlassReboot $boot.AddDays(-1).Ticks $boot
Assert-Refused { Assert-GlassReboot $boot.Ticks $boot }
Assert-Refused { Assert-GlassReboot $boot.AddMinutes(1).Ticks $boot }
$parent = [pscustomobject]@{ProcessId=4;ParentProcessId=1;CreationDate=$boot.AddSeconds(1)}
$child = [pscustomobject]@{ProcessId=5;ParentProcessId=4;CreationDate=$boot.AddSeconds(2);CommandLine='glass.exe --supervised 4'}
Assert-GlassPair @($parent,$child) $boot
Assert-Refused { Assert-GlassPair @($parent) $boot }
Assert-Refused { Assert-GlassPair @($parent,$child) $boot.AddSeconds(2) }
$child.CommandLine = 'glass.exe --supervised 40'
Assert-Refused { Assert-GlassPair @($parent,$child) $boot }

$root = Split-Path -Parent $PSScriptRoot
$buildRoot = Join-Path $root 'target'
$local = Join-Path $buildRoot ("validation-" + [guid]::NewGuid().ToString('N'))
Assert-GlassPath $local
if (Test-Path -LiteralPath $local) { throw 'Validation folder already exists.' }
foreach ($path in $buildRoot, ([IO.Path]::GetTempPath())) {
    if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($path)).AvailableFreeSpace -lt 256MB) {
        throw 'Need 256 MiB free on the validation and temporary drives.'
    }
}
$streams = [Collections.Generic.List[IDisposable]]::new()
try {
    $source = Join-Path $local 'desktop-test\preferences'
    [void][IO.Directory]::CreateDirectory($source)
    $file = Join-Path $source 'settings.json'
    [IO.File]::WriteAllText($file,'{"version":1,"revision":2,"settings":{"order":[],"values":{},"pill_opacity":{},"extra":{}}}')
    $hash = (Get-FileHash -LiteralPath $file).Hash
    $photos = Join-Path $source 'news-photos.cache'
    $writer = [IO.BinaryWriter]::new([IO.File]::Open($photos, 'CreateNew', 'Write', 'None'))
    try {
        $writer.Write([Text.Encoding]::ASCII.GetBytes('GLASSP01'))
        $writer.Write([int]3)
        for ($i=0; $i -lt 3; $i++) {
            $writer.Write([int]1)
            $writer.Write([int]400000)
            $writer.Write([byte]65)
            $writer.Write([byte[]]::new(400000))
        }
    } finally { $writer.Dispose() }
    $digest = (Get-FileHash -LiteralPath $photos).Hash
    Assert-Refused { Read-GlassTrial $file ('0'*64) $digest }
    $import = Read-GlassTrial $file $hash $digest
    $package = [pscustomobject]@{PackageFamilyName='Glass.Test'}
    Restore-GlassSettings $package $import.Path $import.Hash
    Restore-GlassPhotos $package $source $import.Pending['news-photos.cache']
    $state = Get-GlassSettings $package
    if ($state.Hash -ne $hash -or $state.Pending['news-photos.cache'] -ne $digest) { throw 'Import mismatch.' }
    # Round-trip a synthetic import through the private snapshot and hash checks.
    $recovery = Join-Path $local 'Recovery'
    $transaction = [guid]::NewGuid()
    $destination = Join-Path $recovery $transaction.ToString('N')
    $user = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Action = 'Install'
    $ManualPointRecord = 7
    $install = $true
    $requiresPoint = Test-GlassCheckpointRequired $Action $install $null
    $ReleaseHash = '2'*64
    $target = [pscustomobject]@{Hash = $ReleaseHash}
    $initialName = $restoreHash = $null
    $shellBefore = 'explorer.exe'
    try {
        # Exercise the controller against this disposable root, never CODEX_HOME.
        $homeFolder = Join-Path $local 'codex'
        $helperFolder = Join-Path $local 'Programs\Glass-Codex'
        [void][IO.Directory]::CreateDirectory($homeFolder)
        [void][IO.Directory]::CreateDirectory($helperFolder)
        $helper = Join-Path $helperFolder 'glass-codex.exe'
        $hooks = Join-Path $homeFolder 'hooks.json'
        $extra = Join-Path $helperFolder 'keep.txt'
        [IO.File]::WriteAllText($helper, 'fixture')
        [IO.File]::WriteAllText($extra, 'preserve')
        $helperHash = (Get-FileHash -LiteralPath $helper).Hash
        $registration = Get-GlassHookText $helper
        [IO.File]::WriteAllText($hooks, $registration.Replace('Interrupt','AnotherHook'))
        Assert-Refused { Remove-GlassCodex $homeFolder $helperHash }
        [IO.File]::WriteAllText($hooks, $registration)
        Assert-Refused { Remove-GlassCodex $homeFolder ('0'*64) }
        $lock = [IO.File]::OpenRead($helper)
        try { Assert-Refused { Remove-GlassCodex $homeFolder $helperHash } } finally { $lock.Dispose() }
        if ([IO.File]::ReadAllText($hooks) -cne $registration) { throw 'Failed to restore the original registration.' }
        Remove-GlassCodex $homeFolder $helperHash
        Remove-GlassCodex $homeFolder $helperHash
        if ((Test-Path -LiteralPath $hooks) -or (Test-Path -LiteralPath $helper) -or
            [IO.File]::ReadAllText($extra) -cne 'preserve') { throw 'Codex removal scope mismatch.' }
        $InAppUpdate = $true
        Save-GlassSnapshot $null $state
        $receipt = (Get-FileHash -LiteralPath (Join-Path $destination 'Snapshot.json')).Hash
        if ((Get-Content -LiteralPath (Join-Path $destination 'Snapshot.sha256') -Raw).Trim() -cne $receipt) {
            throw 'In-app recovery receipt mismatch.'
        }
        $verified = Read-GlassSnapshot $transaction $receipt
        if ($verified.Record.Before -or -not $verified.Record.RequiresPoint -or $verified.Record.ManualPointRecord -ne 7 -or
            $verified.Record.Settings -ne $hash -or $verified.Record.Pending.'news-photos.cache' -ne $digest) {
            throw 'Backup mismatch.'
        }
        Assert-Refused { Read-GlassSnapshot $transaction ('0'*64) }
    } finally { $user.Dispose() }
    Assert-Refused { Restore-GlassSettings $package $file ('1'*64) }
    Assert-Refused { Restore-GlassPhotos $package $source ('1'*64) }
    $folder = Split-Path -Parent $state.Path
    $logFolder = Join-Path $folder 'Errors'
    [void][IO.Directory]::CreateDirectory($logFolder)
    foreach ($n in 0..2) { [IO.File]::WriteAllText((Join-Path $logFolder "error-$n.log"), 'diagnostic') }
    if ((Get-GlassSettings $package).Pending.Count -ne 1) { throw 'Diagnostics must stay disposable.' }
    $invalidLog = Join-Path $logFolder 'other.log'
    [IO.File]::WriteAllText($invalidLog, 'preserve')
    Assert-Refused { Get-GlassSettings $package }
    [IO.File]::Delete($invalidLog)
    $cache = Join-Path $folder 'news-photos.cache'
    [IO.File]::AppendAllText($cache, 'x')
    Assert-Refused { Get-GlassSettings $package }
    [IO.File]::WriteAllText($cache, 'GLASSP01')
    Assert-Refused { Get-GlassSettings $package }
    [IO.File]::WriteAllText($cache, 'unknown data')
    Assert-Refused { Get-GlassSettings $package }
    [IO.File]::Copy($photos, $cache, $true)
    [IO.File]::WriteAllText((Join-Path $folder 'news-photos.12.tmp'), 'partial')
    if ((Get-GlassSettings $package).Pending.Count -ne 2) { throw 'Partial file not preserved.' }
    [IO.File]::WriteAllText((Join-Path $folder 'personal.txt'), 'unrelated')
    Assert-Refused { Get-GlassSettings $package }
    Write-Host 'Passed startup, reboot, Codex removal, diagnostics, trial import, photo cache and conflict checks.'

    if ($ValidatePackage) {
        $pack = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\bin\10.0.26100.0\x64\makeappx.exe'
        $trust = Get-AuthenticodeSignature -LiteralPath $pack
        if ($trust.Status -ne 'Valid' -or $trust.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(,|$)') {
            throw 'Untrusted SDK packer.'
        }
        $stage = Join-Path $local 'payload'
        $assets = Join-Path $stage 'Assets'
        $binary = Join-Path $buildRoot 'release\glass.exe'
        Assert-GlassPath $binary
        [void][IO.Directory]::CreateDirectory($assets)
        Copy-GlassVerified $binary (Join-Path $stage 'glass.exe') (Get-FileHash -LiteralPath $binary).Hash
        $helper = Join-Path $buildRoot 'release\glass-close.exe'
        Assert-GlassPath $helper
        $helperHash = (Get-FileHash -LiteralPath $helper).Hash
        Copy-GlassVerified $helper (Join-Path $stage 'glass-close.exe') $helperHash
        $guide = Join-Path (Split-Path $PSScriptRoot -Parent) 'docs\accounts.html'
        Assert-GlassPath $guide
        $guideHash = (Get-FileHash -LiteralPath $guide).Hash
        Copy-GlassVerified $guide (Join-Path $stage 'accounts.html') $guideHash
        Add-Type -AssemblyName System.Drawing
        New-GlassLogo (Join-Path $assets 'Small.png') 44
        New-GlassLogo (Join-Path $assets 'Store.png') 50
        New-GlassLogo (Join-Path $assets 'Tile.png') 150
        ([xml]$manifest).Save((Join-Path $stage 'AppxManifest.xml'))
        $packagePath = Join-Path $local 'validation-only.msix'
        & $pack pack /d $stage /p $packagePath /h SHA256
        if ($LASTEXITCODE) { throw 'MSIX validation failed.' }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip = [IO.Compression.ZipFile]::OpenRead($packagePath)
        try {
            $xml = [xml]::new()
            $reader = $zip.GetEntry('AppxManifest.xml').Open()
            try { $xml.Load($reader) } finally { $reader.Dispose() }
            Assert-GlassStartup $xml $release
            Assert-Refused { Assert-GlassHelper $zip $xml $release }
            Assert-Refused { Assert-GlassHelper $zip $xml ([pscustomobject]@{CloseHelper='0'*64}) }
            Assert-GlassHelper $zip $xml ([pscustomobject]@{CloseHelper=$helperHash})
            $exe = $zip.GetEntry('glass.exe').Open()
            $guideStream = $zip.GetEntry('accounts.html').Open()
            try {
                if ((Get-FileHash -InputStream $guideStream).Hash -ne $guideHash) {
                    throw 'The packaged setup guide differs from the reviewed guide.'
                }
            } finally { $guideStream.Dispose() }
            try {
                if ((Get-FileHash -InputStream $exe).Hash -ne (Get-FileHash -LiteralPath $binary).Hash) {
                    throw 'Validation payload mismatch.'
                }
            } finally { $exe.Dispose() }
        } finally { $zip.Dispose() }
        Write-Host 'Validated the unsigned MSIX structure and payload. No installation or launch.'
    }
} finally {
    foreach ($stream in $streams) { $stream.Dispose() }
    Assert-GlassPath $local
    if ([IO.Path]::GetDirectoryName($local) -eq $buildRoot -and [IO.Path]::GetFileName($local) -cmatch '^validation-[a-f0-9]{32}$' -and
        (Test-Path -LiteralPath $local -PathType Container)) {
        Remove-Item -LiteralPath $local -Recurse -Force
    }
}
