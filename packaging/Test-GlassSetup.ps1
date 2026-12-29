#Requires -Version 5.1
#Requires -PSEdition Desktop
# Validate the release files read-only, or exercise synthetic fixtures. Never run deployment.
[CmdletBinding(DefaultParameterSetName='Fixtures')]
param(
    [Parameter(Mandatory,ParameterSetName='Kit')][string]$Kit,
    [Parameter(Mandatory,ParameterSetName='Kit')][ValidatePattern('^[a-f0-9]{64}$')][string]$SetupHash,
    [Parameter(Mandatory,ParameterSetName='Kit')][ValidatePattern('^[a-f0-9]{64}$')][string]$ReleaseHash,
    [Parameter(Mandatory,ParameterSetName='Kit')][ValidatePattern('^[a-f0-9]{40}$')][string]$Thumbprint,
    [Parameter(ParameterSetName='Kit')][string]$PreviousRelease,
    [Parameter(ParameterSetName='Kit')][ValidatePattern('^[a-f0-9]{64}$')][string]$PreviousHash
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework
$checks = 'Assert-GlassPath','Open-GlassInput','Read-GlassRelease','Assert-GlassStartup','Assert-GlassHelper','Assert-GlassUpgrade'
foreach ($file in 'Build-Glass.ps1','Setup-Glass.ps1','Manage-Glass.ps1') {
    $errors = $null
    $ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot $file),[ref]$null,[ref]$errors)
    if ($errors.Count) { throw $errors[0] }
    foreach ($item in $ast.EndBlock.Statements) {
        if ($item -is [Management.Automation.Language.FunctionDefinitionAst] -and
            ($file -ne 'Manage-Glass.ps1' -or $item.Name -in $checks)) {
            . ([scriptblock]::Create($item.Extent.Text))
        }
    }
}

if ($PSCmdlet.ParameterSetName -eq 'Kit') {
    if ([bool]$PreviousRelease -ne [bool]$PreviousHash) { throw 'Supply both previous kit arguments together.' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        Assert-SetupFolder $Kit
        Open-GlassInput (Join-Path $Kit 'GlassSetup.exe') $SetupHash 1MB $Thumbprint
        $meta = Open-SetupKit $Kit $ReleaseHash $Thumbprint $streams
        Open-GlassInput (Join-Path $Kit 'Test-GlassDeployment.ps1') $meta.Rehearsal 128KB $Thumbprint
        $current = Read-GlassRelease $Kit $ReleaseHash
        $zip = [IO.Compression.ZipFile]::OpenRead($current.Path)
        try {
            $guide = $zip.GetEntry('accounts.html')
            if (!$guide -or $guide.Length -gt 1MB) { throw 'The offline account guide is missing or oversized.' }
            $source = Join-Path (Split-Path -Parent $PSScriptRoot) 'docs\accounts.html'
            $reader = $guide.Open()
            try {
                if ((Get-FileHash -InputStream $reader).Hash -ne (Get-FileHash -LiteralPath $source).Hash) {
                    throw 'The account guide differs from the source used for this release.'
                }
            } finally { $reader.Dispose() }
        } finally { $zip.Dispose() }
        if ($PreviousRelease) {
            $previous = Read-GlassRelease $PreviousRelease $PreviousHash
            Assert-GlassUpgrade $previous $current
            $prior = Get-PreviousSetup $previous.Index $Thumbprint $previous.Data.Version
            if ($prior.Hash -and $prior.Hash -ne $PreviousHash) { throw 'Previous launcher mismatch.' }
            Write-Output "Verified signed upgrade path from $($previous.Data.Version) to $($meta.Version)."
        }
        Write-Output "Verified Glass $($meta.Version) setup, scripts, package, launch targets and account guide. No deployment."
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
    return
}

function Assert-Blocked([scriptblock]$Check) {
    try { & $Check } catch { return }
    throw "Expected rejection of $Check"
}
function Wait-SetupResult {
    if (!$state.Pending.AsyncWaitHandle.WaitOne(10000)) { throw 'Timed out waiting for fixture.' }
    Complete-SetupStep
}
function Confirm-SetupPlan { $approve }

$release = [pscustomobject]@{Version='1.2.3.0'; Publisher='CN=Test'}
$installed = [pscustomobject]@{Version='1.2.2.0';Publisher='CN=Test';Status='Ok';IsDevelopmentMode=$false}
if ((Get-SetupMode $release $null) -ne 'Install' -or (Get-SetupMode $release $installed) -ne 'Update') { throw 'Install or update detection failed.' }
$installed.Version = $release.Version
if ((Get-SetupMode $release $installed) -ne 'Remove') { throw 'Uninstall detection failed.' }
$installed.Version = '1.2.4.0'
Assert-Blocked { Get-SetupMode $release $installed }
$installed.Publisher = 'CN=Other'
$installed.Version = $release.Version
Assert-Blocked { Get-SetupMode $release $installed }
$hash = 'A' * 64
$old = @{ Folder = 'C:\Glass kit'; Hash = 'B'*64 }
Assert-Blocked { Get-SetupArguments Update $hash $null $true 0 }
Assert-Blocked { Get-SetupArguments Remove $hash $null $true 0 }
if (!(Get-SetupArguments Install $hash $null $false 0 $true).EnableAdminClose -or
    !(Get-SetupArguments Update $hash $old $true 0 $true).EnableAdminClose -or
    (Get-SetupArguments Install $hash $null $false 0 $false).ContainsKey('EnableAdminClose') -or
    (Get-SetupArguments Remove $hash $null $false 0 $true).ContainsKey('EnableAdminClose')) {
    throw 'Administrator close option escaped its reviewed setup action.'
}
if ((Get-SetupArguments Install $hash $null $false 123).ManualPointRecord -ne 123 -or
    (Get-SetupArguments Update $hash $old $false 0).ContainsKey('Restart') -or
    !(Get-SetupArguments Update $hash $old $true 0).Restart -or
    (Get-SetupArguments Remove $hash $null $false 0).Action -ne 'Remove') { throw 'Unexpected deployment arguments.' }

$root = Join-Path ([IO.Path]::GetTempPath()) ('Glass-setup-test-' + [guid]::NewGuid().ToString('N'))
$drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($root))
if ($drive.DriveType -ne 'Fixed' -or $drive.AvailableFreeSpace -lt 64MB -or (Test-Path -LiteralPath $root)) { throw 'Expected a new local temporary folder with enough space.' }
$id = '1' * 32
$folder = Join-Path $root $id
$recovery = $root
$fixture = Join-Path $root 'Synthetic-Action.ps1'
$launcher = Join-Path $root 'GlassSetup.exe'
$snapshot = Join-Path $folder 'Snapshot.json'
$complete = Join-Path $folder 'Completed.txt'
$index = Join-Path $root 'Release.json'
$fixtureFiles = 'Setup-Glass.ps1','Manage-Glass.ps1','Glass.msix','New-GlassRestorePoint.ps1'
$timer = [Windows.Threading.DispatcherTimer]::new()
try {
    [void][IO.Directory]::CreateDirectory($folder)
    foreach ($name in $fixtureFiles) { [IO.File]::WriteAllText((Join-Path $root $name), 'fixture') }
    $payload = (Get-FileHash -LiteralPath (Join-Path $root 'Glass.msix')).Hash
    @{
        Version=$release.Version; Signer='F'*40; Architecture='x64'; Name='Glass.Desktop'
        Setup=$payload; Controller=$payload; Package=$payload; RestorePoint=$payload
    } | ConvertTo-Json | Out-File -LiteralPath $index -Encoding UTF8 -NoClobber
    $hash = (Get-FileHash -LiteralPath $index).Hash
    New-GlassSetup (Join-Path $PSScriptRoot 'GlassSetup.cs') $launcher $release.Version ('F'*40) $hash ('D'*64)
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($launcher)
    if ($info.Comments -cne "Glass.Desktop SHA256 $hash" -or $info.FileVersion -ne $release.Version) { throw 'Release binding failed.' }
    Assert-Blocked { Get-SetupPin $launcher ('F'*40) }
    # Only the synthetic folder is eligible for this isolated digest/lock test.
    & {
        function Assert-SetupSignature($Path,$Publisher) {
            if ([IO.Path]::GetDirectoryName($Path) -ne $root -or $Publisher -ne ('F'*40)) { throw 'Unexpected fixture.' }
        }
        $locks = [Collections.Generic.List[IDisposable]]::new()
        $package = Join-Path $root 'Glass.msix'
        try {
            Assert-Blocked { Get-SetupPin $package ('F'*40) }
            Assert-Blocked { Get-PreviousSetup $index ('F'*40) '1.2.1.0' }
            Assert-Blocked { Get-PreviousSetup $index ('E'*40) $release.Version }
            if ((Get-PreviousSetup $index ('F'*40) $release.Version).Hash -ne $hash) { throw 'Prior release pin missing.' }
            Assert-Blocked { Open-SetupKit $root ('0'*64) ('F'*40) $locks }
            $kit = Open-SetupKit $root $hash ('F'*40) $locks
            if ($kit.Version -ne $release.Version) { throw 'Failed to load the fixture kit.' }
            Assert-Blocked { [IO.File]::WriteAllText($package,'changed') }
        } finally { foreach ($lock in $locks) { $lock.Dispose() } }
        [IO.File]::WriteAllText($package,'changed')
        try { Assert-Blocked { Open-SetupKit $root $hash ('F'*40) $locks } }
        finally { foreach ($lock in $locks) { $lock.Dispose() } }
    }
    [IO.File]::WriteAllText($snapshot, '{}')
    $digest = (Get-FileHash -LiteralPath $snapshot).Hash
    [IO.File]::WriteAllText($complete, 'Install complete')
    Assert-Blocked { Get-SetupReceipt @("Recovery ID $id in fixture", "Record SHA256 $hash") $root Install }
    $mock = @'
[CmdletBinding(SupportsShouldProcess,ConfirmImpact='High')]
param($Action,$ReleaseHash,[switch]$EnableAdminClose)
if ($ReleaseHash -ne ('A'*64)) { throw 'Synthetic failure.' }
if ($PSCmdlet.ShouldProcess('Fixture','Exercise setup')) {
    if ($Action -in 'EnableClose','DisableClose') {
        Write-Host "Administrator close $Action fixture."
        return
    }
    Write-Host 'Recovery ID @ID@ in fixture'
    Write-Host 'Record SHA256 @DIGEST@'
    if ($EnableAdminClose) { Write-Host 'Administrator close was declined. Glass is installed.' }
}
'@
    [IO.File]::WriteAllText($fixture, $mock.Replace('@ID@',$id).Replace('@DIGEST@',$digest))
    foreach ($mode in 'Update','Remove','Install') {
        $window = New-SetupWindow
        $ui = @{}
        foreach ($child in 'Version','TitleText','Intro','Options','Caption','Details','Manual','OldKit','CloseOption','AdminClose',
                  'Permission','EnableClose','DisableClose','Manage','Progress','Status','Receipt','Review','Cancel') {
            $ui[$child] = $window.FindName($child)
        }
        Show-SetupPlan $ui $mode '0.1.26.0' '0.1.25.0'
        if ($ui.CloseOption.Visibility -ne 'Collapsed' -or $ui.Manage.Visibility -ne 'Collapsed' -or $ui.AdminClose.IsChecked) {
            throw 'Legacy helper offered new permissions.'
        }
        Show-SetupPlan $ui $mode $release.Version '1.2.2.0'
        if (!$ui.TitleText.Text -or !$ui.Review.Content -or
            (($ui.Manage.Visibility -eq 'Visible') -ne ($mode -eq 'Remove')) -or
            (($ui.CloseOption.Visibility -eq 'Visible') -ne ($mode -ne 'Remove')) -or
            ($ui.AdminClose.IsChecked -ne ($mode -ne 'Remove')) -or
            (($ui.Manual.Visibility -eq 'Visible') -ne ($mode -eq 'Install')) -or
            (($ui.OldKit.Visibility -eq 'Visible') -ne ($mode -eq 'Update'))) { throw 'Wrong setup view.' }
        if ($mode -eq 'Remove') {
            Assert-Blocked { Show-SetupPlan $ui Permission '0.1.26.0' '0.1.26.0' }
            Show-SetupPlan $ui Permission $release.Version $release.Version
            Assert-Blocked { Get-SetupSelection Permission $ui }
            foreach ($option in 'EnableClose','DisableClose') {
                $ui[$option].IsChecked = $true
                $selected = Get-SetupSelection Permission $ui
                $argsForChange = Get-SetupArguments $selected ('A'*64) $null $true 0
                if ($argsForChange.Action -ne $option -or $argsForChange.Count -ne 2) { throw 'Unsafe permission arguments.' }
                $state = @{ Controller=$fixture; Arguments=$argsForChange }
                $approve = $false
                Start-SetupCheck $state $false
                Wait-SetupResult
                if ($state.Commit -or !$ui.Review.IsEnabled) { throw 'Permission cancellation failed.' }
                $approve = $true
                Start-SetupCheck $state $false
                Wait-SetupResult
                Wait-SetupResult
                if ($ui.Status.Text -ne "Administrator close $option fixture." -or $ui.Receipt.Visibility -eq 'Visible') {
                    throw 'Permission change treated as deployment.'
                }
                $ui[$option].IsChecked = $false
            }
        }
        if ($mode -ne 'Install') { $window.Close() }
    }
    $state = @{ Controller=$fixture; Arguments=Get-SetupArguments Install ('A'*64) $null $false 0 $true }
    $approve = $false
    Start-SetupCheck $state $false
    Wait-SetupResult
    if ($state.Job -or $state.Commit -or $ui.Status.Text -notlike 'Cancelled*') { throw 'Cancelled review changed state.' }
    $approve = $true
    $state.Arguments.ReleaseHash = '0'*64
    Start-SetupCheck $state $false
    Assert-Blocked { Wait-SetupResult }
    if ($state.Job -or $state.Commit) { throw 'Failed preview reached commit.' }
    $state.Arguments.ReleaseHash = 'A'*64
    Start-SetupCheck $state $false
    Wait-SetupResult
    if (!$state.Commit -or $ui.Review.IsEnabled) { throw 'Commit was not protected.' }
    Wait-SetupResult
    if ($ui.Receipt.Text -notlike "*$digest" -or $ui.Cancel.Content -ne 'Close') { throw 'Missing recovery receipt.' }
    if ($ui.Status.Text -notlike 'Administrator close was declined*' -or $ui.TitleText.Text -ne 'Glass is ready') {
        throw 'Declining optional administrator close permission must retain the installation and report its status.'
    }
    $window.Close()
    Write-Output 'Passed setup mode, arguments, launcher identity, signature refusal, offscreen views, cancellation, error and receipt checks. No package changes.'
} finally {
    $timer.Stop()
    foreach ($name in $fixtureFiles) { [IO.File]::Delete((Join-Path $root $name)) }
    foreach ($path in $complete,$snapshot,$fixture,$launcher,$index) {
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
    }
    foreach ($dir in $folder,$root) {
        if ([IO.Directory]::Exists($dir)) { [IO.Directory]::Delete($dir, $false) }
    }
}
