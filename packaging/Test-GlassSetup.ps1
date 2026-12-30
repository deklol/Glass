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
Add-Type -AssemblyName System.IO.Compression.FileSystem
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
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        Assert-SetupFolder $Kit
        Open-GlassInput (Join-Path $Kit 'GlassSetup.exe') $SetupHash 1MB $Thumbprint
        $meta = Open-RetainedKit $Kit $ReleaseHash $Thumbprint $streams
        Open-GlassInput (Join-Path $Kit 'Test-GlassDeployment.ps1') $meta.Rehearsal 128KB $Thumbprint
        $current = Read-GlassRelease $Kit $ReleaseHash
        $included = Get-IncludedRecovery $Kit $meta
        if ($included) {
            if ($PreviousHash -and $included.Hash -ne $PreviousHash) { throw 'Unexpected recovery release.' }
            Write-Output "Verified included backup of Glass $($included.Data.Version)."
        }
        $zip = [IO.Compression.ZipFile]::OpenRead($current.Path)
        try {
            if ([version]$meta.Version -ge [version]'0.1.32.0') {
                foreach ($name in 'packaging/Manage-Glass.ps1','packaging/Setup-Glass.ps1','tools/Update-Glass.ps1') {
                    $script = $zip.GetEntry($name)
                    if (!$script -or $script.Length -gt 128KB) { throw "Missing or oversized update component $name." }
                    $reader = [IO.StreamReader]::new($script.Open())
                    try { $signed = $reader.ReadToEnd() } finally { $reader.Dispose() }
                    $source = [IO.File]::ReadAllText((Join-Path (Split-Path -Parent $PSScriptRoot) $name))
                    $boundary = $signed.LastIndexOf('# SIG # Begin signature block',[StringComparison]::Ordinal)
                    if ($boundary -lt 1 -or $signed.Substring(0,$boundary).TrimEnd() -cne $source.TrimEnd()) {
                        throw "The embedded $name differs from the reviewed source."
                    }
                    if ($name.StartsWith('packaging/')) {
                        $outer = Join-Path $Kit ([IO.Path]::GetFileName($name))
                        if ($signed -cne [IO.File]::ReadAllText($outer)) { throw "Mismatched setup validator $name." }
                    }
                }
            }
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
function Test-SetupCodexHelper { $hasHelper }
$hasHelper = $true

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
$fresh = Get-SetupArguments Install $hash $null $false 0
if ($fresh.Count -ne 2 -or $fresh.Action -ne 'Install' -or $fresh.ReleaseHash -ne $hash) {
    throw 'A fresh install must not request a launch, administrator close task or account credentials.'
}
$withSignIn = Get-SetupArguments Install $hash $null $false 0 $false $true
if ($withSignIn.Count -ne 3 -or !$withSignIn.EnableSignIn -or $withSignIn.Action -ne 'Install' -or
    $withSignIn.ReleaseHash -ne $hash -or
    (Get-SetupArguments Install $hash $null $false 0 $true $false).ContainsKey('EnableSignIn')) {
    throw 'Sign-in must be independent of administrator close and must leave Glass closed.'
}
foreach ($action in 'Update','Remove','EnableClose','DisableClose') {
    Assert-Blocked { Get-SetupArguments $action $hash $old $false 0 -SkipRestorePoint $true }
    if ((Get-SetupArguments $action $hash $old $false 0 $false $true).ContainsKey('EnableSignIn')) {
        throw "$action attempted to change the existing sign-in choice."
    }
}
Assert-Blocked { Get-SetupArguments Update $hash $null $true 0 }
Assert-Blocked { Get-SetupArguments Install $hash $null $false 123 -SkipRestorePoint $true }
$removal = Get-SetupArguments Remove $hash $null $true 0
if (!$removal.CloseForRemoval -or $removal.Action -ne 'Remove' -or $removal.Count -ne 3 -or
    (Get-SetupArguments Remove $hash $null $false 0).ContainsKey('CloseForRemoval') -or
    (Get-SetupArguments Update $hash $old $true 0).ContainsKey('CloseForRemoval')) {
    throw 'Only removal of a running session may request a graceful exit.'
}
if (Get-IncludedRecovery 'unused' $release) { throw 'Unexpected recovery files in a normal release.' }
Assert-Blocked { Get-IncludedRecovery 'unused' ([pscustomobject]@{RecoveryVersion='1.2.2.0'}) }
Assert-Blocked { Get-IncludedRecovery 'unused' ([pscustomobject]@{RecoveryHash=$hash}) }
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
$fixtureFiles = 'Setup-Glass.ps1','Manage-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1','accounts.html'
$cache = Join-Path $root 'Glass.Updates'
$retained = Join-Path $cache 'Glass-1.2.3'
$package = Join-Path $root 'Glass.msix'
$timer = [Windows.Threading.DispatcherTimer]::new()
try {
    [void][IO.Directory]::CreateDirectory($folder)
    foreach ($name in $fixtureFiles) { [IO.File]::WriteAllText((Join-Path $root $name), 'fixture') }
    $archive = [IO.Compression.ZipFile]::Open($package, 'Create')
    try {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,(Join-Path $root 'accounts.html'),'accounts.html')
    } finally { $archive.Dispose() }
    $payload = (Get-FileHash -LiteralPath (Join-Path $root 'Setup-Glass.ps1')).Hash
    @{
        Version=$release.Version; Signer='F'*40; Architecture='x64'; Name='Glass.Desktop'
        Setup=$payload; Controller=$payload; Package=(Get-FileHash -LiteralPath $package).Hash; RestorePoint=$payload; Rehearsal=$payload
    } | ConvertTo-Json | Out-File -LiteralPath $index -Encoding UTF8 -NoClobber
    $hash = (Get-FileHash -LiteralPath $index).Hash
    New-GlassSetup (Join-Path $PSScriptRoot 'GlassSetup.cs') $launcher $release.Version ('F'*40) $hash ('D'*64)
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($launcher)
    if ($info.Comments -cne "Glass.Desktop SHA256 $hash" -or $info.FileVersion -ne $release.Version) { throw 'Release binding failed.' }
    Assert-Blocked { Get-SetupPin $launcher ('F'*40) }
    # Only the synthetic folder is eligible for this isolated digest/lock test.
    & {
        function Assert-SetupSignature($Path,$Publisher) {
            if ([IO.Path]::GetDirectoryName($Path) -notin $root,$retained -or $Publisher -ne ('F'*40)) { throw 'Unexpected fixture.' }
        }
        function Assert-GlassRegistration($Package,$Release) {
            if ($Package.Version -ne $Release.Data.Version -or !$Package.Match) { throw 'Wrong synthetic installation.' }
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
        $registration = @{Version=$release.Version;Match=$true}
        if (Find-PreviousSetup $cache $registration ('F'*40)) { throw 'Offered a missing previous kit.' }
        Assert-Blocked { Get-SetupCacheFolder $cache '1.2.3.1' }
        if ((Save-SetupKit $root $cache $hash ('F'*40)) -ne $retained -or
            [IO.Directory]::GetFiles($retained).Count -ne 8 -or
            (Save-SetupKit $root $cache $hash ('F'*40)) -ne $retained -or
            (Save-SetupKit $retained $cache $hash ('F'*40)) -ne $retained) { throw 'Kit storage or reuse failed.' }
        $prior = Find-PreviousSetup $cache $registration ('F'*40)
        if ($prior.Folder -ne $retained -or $prior.Hash -ne $hash) { throw 'Previous kit was not verified.' }
        $next = [pscustomobject]@{Signer='F'*40;RecoveryVersion=$registration.Version;RecoveryHash='C'*64}
        if ((Resolve-SetupRecovery $root $cache $registration $next).Hash -ne $hash) {
            throw 'The verified saved installer should take priority.'
        }
        $registration.Match = $false
        Assert-Blocked { Find-PreviousSetup $cache $registration ('F'*40) }
        $registration.Match = $true
        $copy = Join-Path $retained 'accounts.html'
        [IO.File]::WriteAllText($copy,'changed')
        Assert-Blocked { Save-SetupKit $root $cache $hash ('F'*40) }
        Assert-Blocked { Find-PreviousSetup $cache $registration ('F'*40) }
        Assert-Blocked { Resolve-SetupRecovery $root $cache $registration $next }
        & {
            function Get-IncludedRecovery($Source,$Release) {
                @{Folder=(Join-Path $Source 'Recovery');Hash=$Release.RecoveryHash;Data=@{Version=$Release.RecoveryVersion}}
            }
            $backup = Resolve-SetupRecovery $root $cache $registration $next
            if ($backup.Hash -ne $next.RecoveryHash) { throw 'Damaged cache masked the verified backup.' }
            $registration.Match = $false
            Assert-Blocked { Resolve-SetupRecovery $root $cache $registration $next }
            $registration.Match = $true
        }
        if ([IO.File]::ReadAllText($copy) -ne 'changed') { throw 'Setup overwrote an unexpected file.' }
        [IO.File]::WriteAllText((Join-Path $root 'Test-GlassDeployment.ps1'),'changed')
        Assert-Blocked { Open-RetainedKit $root $hash ('F'*40) $locks }
        foreach ($lock in $locks) { $lock.Dispose() }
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
param($Action,$ReleaseHash,[switch]$EnableAdminClose,[switch]$EnableSignIn,[switch]$DisableSignIn,
      [switch]$RemoveCodex,[string]$CodexHash,
      $PreviousRelease,$PreviousHash,[switch]$SkipRestorePoint,[long]$ManualPointRecord)
if ($RemoveCodex -and ($Action -ne 'Remove' -or $CodexHash -ne ('B'*64))) { throw 'Unexpected helper cleanup.' }
if ($ReleaseHash -ne ('A'*64)) { throw 'Synthetic failure.' }
if ($PSCmdlet.ShouldProcess('Fixture','Exercise setup')) {
    $fault = '@FAULT@'
    if ($fault -eq 'Signature') { throw 'Synthetic signature failure.' }
    if ($fault) {
        $failure = [InvalidOperationException]::new('Synthetic restore failure.')
        $failure.Data['GlassCheckpoint'] = $fault
        throw $failure
    }
    if ($Action -in 'EnableClose','DisableClose') {
        Write-Host "Administrator close $Action fixture."
        return
    }
    Write-Host 'Recovery ID @ID@ in fixture'
    Write-Host 'Record SHA256 @DIGEST@'
    if ($EnableSignIn) { Write-Host '@SIGNIN@' }
    if ($EnableAdminClose) { Write-Host 'Administrator close was declined. Glass is installed.' }
}
'@
    $mock = $mock.Replace('@ID@',$id).Replace('@DIGEST@',$digest)
    $enabledNotice = 'Sign-in startup is enabled.'
    $warningNotice = 'Sign-in startup could not be confirmed. Check Settings > Apps > Startup > Glass in Windows.'
    function Set-FixtureFault([string]$Reason = '') {
        [IO.File]::WriteAllText($fixture, $mock.Replace('@SIGNIN@',$enabledNotice).Replace('@FAULT@',$Reason))
    }
    Set-FixtureFault
    $previous = '1.2.2.0'
    $enabled = $false
    $Signer = 'F'*40
    $ReleaseHash = 'A'*64
    $retention = @{Count=0}
    function Save-SetupKit($Source,$Cache,$Hash,$Publisher) {
        $retention.Count++
        $retained
    }
    # Exercise real routed button handlers against disposable controls. No
    # application, browser, registration or desktop operation is allowed here.
    $window = [pscustomobject]@{Closed=$false}
    $window | Add-Member ScriptMethod Close { $this.Closed = $true }
    function Get-AppxPackage($Name) { $installed }
    function Test-SetupRunning($Package) { $false }
    function Assert-GuideLayout {
        foreach ($size in [Windows.Size]::new(340,320),[Windows.Size]::new(590,640),[Windows.Size]::new(680,749)) {
            $content.Measure($size)
            $content.Arrange([Windows.Rect]::new($size))
            $content.UpdateLayout()
            if ($ui.GuideOverlay.Visibility -ne 'Visible' -or $ui.Steps.IsEnabled -or
                $ui.SetupFooter.IsEnabled -or $ui.GuideScroll.ActualHeight -le 0) {
                throw 'Account popup did not isolate the underlying Setup controls.'
            }
            if ($size.Width -ge 590 -and $ui.GuideScroll.ScrollableHeight -gt 0) {
                throw "Unnecessary guide scrollbar on $($ui.GuideHeading.Text)."
            }
            if (!$ui.GuideHeading.Text -or !$ui.GuideHint.Text -or !$ui.GuideLabel.Text -or
                !$ui.GuideText.Text -or !$ui.GuideLogo.ContentTemplate -or
                $ui.GuideTrack.Children.Count -ne $state.Guide.Pages.Count) { throw 'Missing illustrated guide content.' }
            foreach ($button in $ui.GuideClose,$ui.GuideBack,$ui.GuideNext) {
                if ($button.Visibility -ne 'Visible') { continue }
                $origin = $button.TranslatePoint([Windows.Point]::new(0,0), $content)
                if ($origin.Y -lt 0 -or $origin.X -lt 0 -or !$button.ActualWidth -or
                    $origin.Y + $button.ActualHeight -gt $size.Height+1 -or $origin.X + $button.ActualWidth -gt $size.Width+1) {
                    throw "Clipped $($button.Name) on $($ui.GuideHeading.Text)."
                }
            }
        }
    }
    function Assert-GuideFlow([string]$Service) {
        $origin = if ($Service -eq 'Gmail') { 'GmailSetup' } else { 'Connections' }
        $button = $ui[$Service + 'Guide']
        if ($state.Step -ne $origin) { throw "Wrong setup page for $Service." }
        Assert-Blocked { Open-SetupGuide 8 }
        Invoke-FixtureClick $button
        Assert-GuideLayout
        if ($ui.GuideService.Text -ne "$Service guide" -or $state.Guide.Index -ne 0 -or
            $state.Guide.ReturnFocus -ne $button) { throw "Wrong guide for $Service." }
        Invoke-FixtureClick $ui.GuideClose
        if ($ui.GuideOverlay.Visibility -ne 'Collapsed' -or !$ui.Steps.IsEnabled -or !$ui.Review.IsEnabled) {
            throw 'Guide Close did not return to the provider.'
        }
        Invoke-FixtureClick $button
        if ($Service -eq 'Gmail') {
            Invoke-FixtureClick $ui.GmailSkip
            Assert-GuideLayout
            if ($ui.GuideNext.Content -ne 'Done' -or $ui.GuideLabel.Text -ne 'Gmail') { throw 'Gmail ID shortcut failed.' }
            Invoke-FixtureClick $ui.GuideClose
            Invoke-FixtureClick $button
        }
        Invoke-FixtureClick $ui.GuideNext
        Invoke-FixtureClick $ui.GuideBack
        if ($state.Guide.Index) { throw 'Back did not return to the first step.' }
        $count = if ($Service -eq 'Gmail') { 7 } else { 3 }
        for ($i = 0; $i -lt $count; $i++) {
            Assert-GuideLayout
            if ($ui.GuideCount.Text -ne "Step $($i + 1) of $count") { throw 'Guide progress is incorrect.' }
            if ($Service -ne 'Gmail') {
                $text = $state.Guide.Pages[$i].Values -join ' '
                if ($text -match '\bID\b|register|developer|redirect|client secret|https?://' -or
                    $ui.GmailSkip.Visibility -ne 'Collapsed' -or $ui.GuideAddress.Visibility -ne 'Collapsed') {
                    throw "Unexpected registration prompt in the $Service guide."
                }
            }
            Invoke-FixtureClick $ui.GuideNext
        }
        if ($ui.GuideOverlay.Visibility -ne 'Collapsed' -or !$ui.Review.IsEnabled -or
            $state.Step -ne $origin -or $state.Job -or $window.Closed) { throw 'Guide launched a service or changed setup state.' }
    }
    $protection = @{ Disabled=$false }
    function Test-SetupRestorePolicy { $protection.Disabled }
    function Get-ManualCheckpoint { $protection.Reads++; $protection.Record }
    function Open-SystemProtection { $protection.Opened++ }
    function Invoke-FixtureClick($Button) {
        if ($Button.Visibility -ne 'Visible' -or !$Button.IsEnabled) { throw "Cannot activate $($Button.Name)." }
        $Button.RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    }
    function Assert-SetupLayout {
        foreach ($size in [Windows.Size]::new(340,320),[Windows.Size]::new(590,640),[Windows.Size]::new(680,749)) {
            $content.Measure($size)
            $content.Arrange([Windows.Rect]::new($size))
            $content.UpdateLayout()
            if ($ui.Connections.Visibility -eq 'Visible') {
                $expectedDock = if ($size.Width -eq 340) { 'Bottom' } else { 'Right' }
                foreach ($buttons in $ui.SpotifyActions,$ui.DiscordActions,$ui.GmailActions) {
                    if ([Windows.Controls.DockPanel]::GetDock($buttons) -ne $expectedDock -or
                        $buttons.ActualWidth -lt $buttons.DesiredSize.Width - $buttons.Margin.Left - $buttons.Margin.Right) {
                        throw "Account actions are clipped at $($size.Width)."
                    }
                }
            }
            if ($size.Width -eq 680 -and $ui.Steps.ScrollableHeight -gt 0) {
                throw "Unexpected scrollbar on $($ui.TitleText.Text) at desktop size."
            }
            if ($ui.Steps.ScrollableHeight -gt 0) {
                $bar = $ui.Steps.Template.FindName('PART_VerticalScrollBar', $ui.Steps)
                $thumb = $bar.Track.Thumb
                $face = $thumb.Template.FindName('Handle', $thumb)
                if (!$face -or $face.Width -ne 3 -or $thumb.ActualWidth -lt 12) { throw 'Unexpected compact scrollbar.' }
            }
            if ($ui.Steps.VerticalScrollBarVisibility -ne 'Auto' -or $ui.Steps.ActualHeight -le 0) {
                throw 'Setup instructions need a scrollable viewport.'
            }
            foreach ($button in $ui.Cancel,$ui.Back,$ui.Review) {
                if ($button.Visibility -ne 'Visible') { continue }
                $origin = $button.TranslatePoint([Windows.Point]::new(0,0), $content)
                if ($origin.Y -lt $ui.Steps.ActualHeight -or $origin.X -lt 0 -or !$button.ActualWidth -or
                    $origin.Y + $button.ActualHeight -gt $size.Height+1 -or $origin.X + $button.ActualWidth -gt $size.Width+1) {
                    throw "Clipped $($button.Name) on $($ui.TitleText.Text)."
                }
            }
        }
    }
    function Assert-SetupMotion {
        $page = $ui.Body.FindResource('PageIn')
        $page.Begin($ui.Body,$true)
        $page.SeekAlignedToLastTick($ui.Body,[TimeSpan]::FromMilliseconds(40),'BeginTime')
        if ($ui.Body.RenderTransform.Y -le 0 -or $ui.Body.RenderTransform.Y -ge 8 -or $ui.Body.Opacity -ge 1) {
            throw 'Missing page entry.'
        }
        $page.SeekAlignedToLastTick($ui.Body,[TimeSpan]::FromMilliseconds(145),'BeginTime')
        if ($ui.Body.RenderTransform.Y -ne 0 -or $ui.Body.Opacity -ne 1) { throw 'Page did not settle.' }
        $page.Remove($ui.Body)

        $button = $ui.Review
        $template = $button.Template
        $frame = $template.FindName('Frame',$button)
        $glow = $template.FindName('Light',$button)
        $triggers = @($template.Triggers | Where-Object { $_ -is [Windows.MultiDataTrigger] })
        if ($triggers.Count -ne 2) { throw 'Missing lift or press.' }
        foreach ($trigger in $triggers) {
            $motion = $trigger.EnterActions[0].Storyboard
            $motion.Begin($button,$template,$true)
            $motion.SeekAlignedToLastTick($button,[TimeSpan]::FromMilliseconds(150),'BeginTime')
        }
        $transform = $frame.RenderTransform.Children
        if ($transform[1].Y -ne -3 -or $glow.Opacity -le 0 -or
            $transform[0].ScaleX -ne 0.955 -or $transform[0].ScaleY -ne 0.955) { throw 'Button effects differ from Glass.' }
        foreach ($trigger in $triggers) { $trigger.EnterActions[0].Storyboard.Remove($button) }
    }
    function New-FixtureState($Mode) {
        @{
            Controller=$fixture; Configured=$false; Job=$null; Commit=$false; Opening=$false
            Page=$Mode; Step='Welcome'; Previous=$old; Startup='On'; Installed=($Mode -eq 'Remove')
            Notice=''; Running=$false; Handoff='param($record,$page) if (!$record.Version -or $page -notin 0,2,3,4,5) {throw "bad route"}'
        }
    }
    $approve = $false
    $content = New-SetupContent
    Assert-Blocked { Get-SetupControls $content ([pscustomobject]@{ProviderProfile='bad'}) }
    foreach ($profile in 'SDG','---','SD-') {
        $content = New-SetupContent
        $ui = Get-SetupControls $content ([pscustomobject]@{ProviderProfile=$profile})
        $state = New-FixtureState Install
        Connect-SetupControls
        Show-SetupAccounts
        Assert-SetupLayout
        foreach ($page in 2,3,4) {
            $service = @('Spotify','Discord','Gmail')[$page - 2]
            $manual = $profile[$page - 2] -eq '-'
            if (($ui[$service+'Note'].Text -like 'Requires*') -ne $manual) { throw "Wrong $service registration status." }
            if ($page -eq 4) { $state.Step='GmailSetup'; Show-SetupGmail $ui }
            Open-SetupGuide $page
            $count = if ($page -eq 4) { if ($manual) { 7 } else { 2 } } elseif ($manual) { 4 } else { 3 }
            if ($state.Guide.Pages.Count -ne $count -or
                ($ui.GmailSkip.Visibility -eq 'Visible') -ne ($page -eq 4 -and $manual)) { throw "Unexpected $service registration guide." }
            for ($i=0; $i -lt $count; $i++) {
                Show-SetupGuideStep $i
                Assert-GuideLayout
            }
            Close-SetupGuide
        }
    }
    $content = New-SetupContent
    $ui = Get-SetupControls $content
    foreach ($mode in 'Update','Remove','Install') {
        Show-SetupPlan $ui $mode '0.1.26.0' '0.1.25.0'
        if ($ui.CloseOption.Visibility -ne 'Collapsed' -or $ui.Manage.Visibility -ne 'Collapsed' -or $ui.AdminClose.IsChecked) {
            throw 'Legacy helper offered new permissions.'
        }
        foreach ($version in '0.1.32.0','0.1.33.0','0.1.34.0',$release.Version) {
            $offer = ($mode -eq 'Install' -and [version]$version -ge [version]'0.1.33.0') -or
                ($mode -eq 'Update' -and [version]$version -ge [version]'0.1.35.0')
            Show-SetupPlan $ui $mode $version '0.1.25.0' $false 'On'
            if (($ui.SignIn.Visibility -eq 'Visible') -ne $offer -or $ui.SignIn.IsChecked -ne $offer) {
                throw "Unexpected sign-in option for $mode $version."
            }
        }
        Show-SetupPlan $ui $mode $release.Version $previous
        if (($ui.CodexOption.Visibility -eq 'Visible') -ne ($mode -eq 'Remove') -or
            $ui.RemoveCodex.IsChecked -or (Get-SetupCodexHash $ui $mode)) { throw 'Unexpected Codex removal option.' }
        if (!$ui.TitleText.Text -or !$ui.Review.Content -or
            (($ui.Manage.Visibility -eq 'Visible') -ne ($mode -eq 'Remove')) -or
            (($ui.CloseOption.Visibility -eq 'Visible') -ne ($mode -ne 'Remove')) -or
            $ui.AdminClose.IsChecked -or
            (($ui.Restore.Visibility -eq 'Visible') -ne ($mode -eq 'Install')) -or
            (($ui.Protection.Visibility -eq 'Visible') -ne ($mode -eq 'Install')) -or
            (($ui.Manual.Visibility -eq 'Visible') -ne ($mode -eq 'Install')) -or
            $ui.Locate.Visibility -ne 'Collapsed' -or $ui.RecoveryDetails.Visibility -ne 'Collapsed' -or
            $content.FindName('OldKit') -or $content.FindName('Digest')) { throw 'Wrong setup view.' }
        Show-SetupPlan $ui $mode $release.Version $previous $true
        if ($ui.AdminClose.IsChecked -ne ($mode -eq 'Update')) { throw 'Unexpected administrator close default.' }
        Assert-SetupLayout
        if ($mode -eq 'Install') {
            $summary = Get-SetupConfirmation $ui $fresh
            $requested = Get-SetupConfirmation $ui $withSignIn
            if ($requested -notlike '*Start Glass when I sign in*' -or $requested -like '*Startup is off*' -or
                $summary -like '*Start Glass when I sign in*') { throw 'Review lost sign-in selection.' }
            $manual = Get-SetupConfirmation $ui (Get-SetupArguments Install $hash $null $false 123)
            $withClose = Get-SetupConfirmation $ui (Get-SetupArguments Install $hash $null $false 0 $true)
            if ($manual -notlike '*restore point you created*' -or $summary -like '*restore point you created*') {
                throw 'Manual restore point selection must appear only when selected.'
            }
            if ($summary -notlike '*Startup is off*' -or $summary -like '*signed helper task*' -or
                $withClose -notlike '*signed helper task*separate Windows approval*') { throw 'Permission review mismatch.' }
        }
        if ($mode -eq 'Update') {
            $summary = Get-SetupConfirmation $ui (Get-SetupArguments Update $hash $old $false 0)
            if ($ui.Caption.Text -ne 'Automatic backup' -or $summary -match 'Release\.json|previous kit|SHA-256' -or
                $summary -like '*Start Glass when I sign in*' -or $summary -like '*Startup is off*') { throw 'Unexpected update choices.' }
            foreach ($choice in 'On','Off','Blocked','PolicyOn','PolicyOff','Unknown') {
                Show-SetupPlan $ui Update $release.Version $previous $false $choice
                if ($ui.SignIn.IsEnabled -ne ($choice -in 'On','Off') -or $ui.SignIn.IsChecked -ne ($choice -in 'On','PolicyOn')) {
                    throw "Incorrect startup display for $choice."
                }
                foreach ($check in $true,$false) {
                    $argsForChange = Get-SetupArguments Update $hash $old $false 0 $false $check $choice
                    if ($argsForChange.ContainsKey('EnableSignIn') -ne ($check -and $choice -eq 'Off') -or
                        $argsForChange.ContainsKey('DisableSignIn') -ne (!$check -and $choice -eq 'On')) { throw "Unsafe change for $choice." }
                }
            }
        }
        if ($mode -eq 'Remove') {
            $summary = Get-SetupConfirmation $ui (Get-SetupArguments Remove $hash $null $false 0)
            if ($summary -like '*close Glass*' -or (Get-SetupConfirmation $ui $removal) -notlike '*close Glass*Windows taskbars*' -or
                !$summary.StartsWith('Remove Glass from this Windows account?') -or
                $summary -notlike '*Codex hooks*certificate trust*') { throw 'Uninstall review mismatch.' }
            $ui.RemoveCodex.IsChecked = $true
            $ui.CustomHelper.IsExpanded = $true
            $ui.HelperHash.Text = 'B'*64
            Assert-SetupLayout
            if ($ui.CustomHelper.Visibility -ne 'Visible' -or $ui.HelperHash.ActualWidth -lt 100) { throw 'Cannot enter a helper hash.' }
            $ui.HelperHash.Clear()
            if ((Get-SetupCodexHash $ui Remove) -cne 'A7A0F249521415140D59DE657D00AFECFF4B5DECFC53A115AF867C5BB277E076' -or
                (Get-SetupCodexHash $ui Update)) { throw 'Wrong approved helper identity or scope.' }
            $ui.HelperHash.Text = 'invalid'
            Assert-Blocked { Get-SetupCodexHash $ui Remove }
            $ui.HelperHash.Text = 'B'*64
            $selectedHash = Get-SetupCodexHash $ui Remove
            Assert-Blocked { Get-SetupArguments Install $hash $null $false 0 -CodexHash $selectedHash }
            $cleanup = Get-SetupArguments Remove ('A'*64) $null $false 0 -CodexHash $selectedHash
            if (!$cleanup.RemoveCodex -or $cleanup.CodexHash -cne ('B'*64) -or
                (Get-SetupConfirmation $ui $cleanup) -notlike '*remove the verified*three Codex hooks*') {
                throw 'The review did not match selected Codex removal.'
            }
            $state = New-FixtureState Remove
            $state.Arguments = $cleanup
            $approve = $false
            Start-SetupCheck $state $false
            Wait-SetupResult
            if ($state.Commit -or !$ui.Review.IsEnabled) { throw 'Cancellation reached uninstall.' }
            $hasHelper = $false
            Show-SetupPlan $ui Remove $release.Version $previous
            if ($ui.CodexOption.Visibility -ne 'Collapsed' -or $ui.RemoveCodex.IsChecked -or $ui.HelperHash.Text) {
                throw 'Absent helper retained the previous selection.'
            }
            $hasHelper = $true
            Assert-Blocked { Show-SetupPlan $ui Permission '0.1.26.0' '0.1.26.0' }
            Show-SetupPlan $ui Permission $release.Version $release.Version
            Assert-SetupLayout
            if ($ui.SignIn.Visibility -ne 'Collapsed' -or $ui.SignIn.IsChecked) { throw 'Permission page offered sign-in.' }
            Assert-Blocked { Get-SetupSelection Permission $ui }
            foreach ($option in 'EnableClose','DisableClose') {
                $ui[$option].IsChecked = $true
                $selected = Get-SetupSelection Permission $ui
                $argsForChange = Get-SetupArguments $selected ('A'*64) $null $true 0
                if ($argsForChange.Action -ne $option -or $argsForChange.Count -ne 2) { throw 'Unsafe permission arguments.' }
                $state = New-FixtureState Permission
                $state.Arguments=$argsForChange
                $approve = $false
                Start-SetupCheck $state $false
                Wait-SetupResult
                if ($state.Commit -or !$ui.Review.IsEnabled) { throw 'Permission cancellation failed.' }
                $approve = $true
                Start-SetupCheck $state $false
                Wait-SetupResult
                Wait-SetupResult
                if ($ui.Status.Text -ne "Administrator close $option fixture." -or $ui.RecoveryDetails.Visibility -eq 'Visible') {
                    throw 'Permission change treated as deployment.'
                }
                $ui[$option].IsChecked = $false
            }
        }
    }
    $state = New-FixtureState Install
    $state.Arguments = Get-SetupArguments Install ('0'*64) $null $false 0
    Start-SetupCheck $state $false
    Assert-Blocked { Wait-SetupResult }
    if ($state.Job -or $state.Commit -or $retention.Count) { throw 'Failed review reached commit.' }
    foreach ($scenario in 'OptOut','Missing','Cancelled','Disabled','Throttled','Manual','Unavailable','Signature') {
        $content = New-SetupContent
        $ui = Get-SetupControls $content
        $timer = [Windows.Threading.DispatcherTimer]::new()
        $mode = 'Install'
        $state = New-FixtureState $mode
        $before = $retention.Count
        $protection.Opened = $protection.Reads = 0
        $protection.Disabled = $scenario -eq 'OptOut'
        $protection.Record = if ($scenario -eq 'Manual') { 71 } else { 0 }
        Connect-SetupControls
        Show-SetupWelcome $ui $mode $previous
        Invoke-FixtureClick $ui.Review
        if (!$ui.Restore.IsChecked -or $ui.Manual.IsChecked) { throw 'A new point should be recommended by default.' }
        $ui.SignIn.IsChecked = $false
        $ui.AdminClose.IsChecked = $true
        if ($scenario -eq 'OptOut') {
            if ($ui.Details.Text -notmatch 'policy') { throw 'Missing policy explanation.' }
            Invoke-FixtureClick $ui.Protection
            $ui.Manual.IsChecked = $true
            $ui.Restore.IsChecked = $false
            if ($ui.Manual.Visibility -ne 'Collapsed' -or $protection.Opened -ne 1) { throw 'Wrong restore preferences.' }
        } elseif ($scenario -in 'Missing','Manual') {
            $ui.Manual.IsChecked = $true
        }
        Invoke-FixtureClick $ui.Review
        if ($scenario -eq 'Missing') {
            if ($state.Step -ne 'Checkpoint' -or $state.Job -or $state.AfterReview) { throw 'Missing manual point reached deployment.' }
            Invoke-FixtureClick $ui.SkipPoint
        }
        Wait-SetupResult
        if ($state.Step -ne 'Review' -or $state.Commit -or $retention.Count -ne $before) { throw 'Checkpoint choice skipped review.' }
        if ($scenario -in 'OptOut','Missing') {
            if (!$state.Arguments.SkipRestorePoint -or $state.Arguments.ContainsKey('ManualPointRecord') -or
                $ui.SummaryText.Text -notmatch 'without a Windows restore point' -or
                ($scenario -eq 'OptOut' -and $protection.Reads)) { throw 'Manual selection leaked into opt-out.' }
            continue
        }
        if ($state.Arguments.ContainsKey('SkipRestorePoint')) { throw 'Setup silently skipped a point.' }
        if ($scenario -eq 'Manual' -and $state.Arguments.ManualPointRecord -ne 71) { throw 'Missing manual event.' }
        Set-FixtureFault $scenario
        Invoke-FixtureClick $ui.Review
        try { Wait-SetupResult } catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
        Set-FixtureFault
        if ($scenario -eq 'Signature') {
            if ($state.Step -ne 'Stopped' -or $ui.Checkpoint.Visibility -eq 'Visible') { throw 'A signature failure offered recovery.' }
            continue
        }
        if ($state.Step -ne 'Checkpoint' -or !$state.AfterReview -or $state.Job -or $state.Commit -or
            $ui.Checkpoint.Visibility -ne 'Visible') { throw "Missing recovery options after $scenario." }
        Assert-SetupLayout
        Invoke-FixtureClick $ui.RetryProtection
        if ($scenario -eq 'Cancelled') {
            if ($protection.Opened -ne 1) { throw 'System Protection button was not connected.' }
            Invoke-FixtureClick $ui.Back
            if ($state.Step -ne 'Options' -or $state.Job -or $ui.SignIn.IsChecked -or !$ui.AdminClose.IsChecked -or
                !$ui.Restore.IsChecked) { throw 'Back discarded preferences after cancellation.' }
            continue
        }
        $skip = $scenario -eq 'Disabled'
        $protection.Record = 72
        if ($skip) { Invoke-FixtureClick $ui.SkipPoint } else { Invoke-FixtureClick $ui.Review }
        if (!$state.Job -or $state.Commit -or $ui.Checkpoint.IsEnabled -or
            $state.Arguments.ContainsKey('SkipRestorePoint') -ne $skip -or
            ($scenario -eq 'Manual' -and $state.Arguments.ManualPointRecord -ne 72)) {
            throw "Retry did not recheck the requested options after $scenario."
        }
        Wait-SetupResult
        if (!$state.Commit -or !$state.Job -or $retention.Count -ne $before+2) { throw 'Retry lost the approved installation.' }
        Wait-SetupResult
        if ($state.Step -ne 'Connections' -or !$state.Installed -or $ui.Receipt.Text -notlike "*$digest") {
            throw "Recovery did not retain the verified receipt after $scenario."
        }
    }
    Write-Output 'Passed restore preferences, policy, recovery, retry, opt-out and unrelated failure checks.'
    foreach ($mode in 'Update','Install') {
        $content = New-SetupContent
        $ui = Get-SetupControls $content
        $timer = [Windows.Threading.DispatcherTimer]::new()
        $state = New-FixtureState $mode
        $window.Closed = $false
        $before = $retention.Count
        Connect-SetupControls
        Show-SetupWelcome $ui $mode $previous
        Assert-SetupLayout
        Assert-SetupMotion
        Invoke-FixtureClick $ui.Review
        Assert-SetupLayout
        if (!$ui.SignIn.IsChecked -or $ui.SignIn.Visibility -ne 'Visible') { throw 'Missing startup for manual setup.' }
        $ui.SignIn.IsChecked = $false
        $ui.AdminClose.IsChecked = $true
        Invoke-FixtureClick $ui.Back
        Invoke-FixtureClick $ui.Review
        if ($ui.SignIn.IsChecked -or !$ui.AdminClose.IsChecked) { throw 'Back discarded choices.' }
        $ui.SignIn.IsChecked = $true
        Invoke-FixtureClick $ui.Review
        Wait-SetupResult
        if ($state.Step -ne 'Review' -or $state.Commit -or $retention.Count -ne $before) { throw 'Premature deployment.' }
        Assert-SetupLayout
        Invoke-FixtureClick $ui.Back
        if ($state.Step -ne 'Options' -or $retention.Count -ne $before) { throw 'Review cancellation changed state.' }
        Invoke-FixtureClick $ui.Review
        Wait-SetupResult
        Invoke-FixtureClick $ui.Review
        if (!$state.Commit -or $ui.Review.IsEnabled -or $retention.Count -ne $before+1 -or $state.Kit -ne $retained) {
            throw 'Commit or retained installer was not protected.'
        }
        Wait-SetupResult
        if ($state.Step -ne 'Connections' -or $ui.Connections.Visibility -ne 'Visible' -or
            $ui.Receipt.Text -notlike "*$digest" -or $ui.Status.Text -notlike '*Administrator close was declined*') {
            throw 'Missing account setup, recovery receipt or optional permission status.'
        }
        if ($mode -eq 'Install' -and !$ui.Status.Text.Contains($enabledNotice)) { throw 'Missing verified sign-in status.' }
        if ($mode -eq 'Update' -and $ui.Status.Text -like '*Sign-in startup is enabled*') { throw 'False startup request.' }
        Assert-SetupLayout
        # Skip all providers, then return and exercise the individual setup routes.
        Invoke-FixtureClick $ui.Review
        Assert-SetupLayout
        if (!$ui.Launch.IsChecked -or $ui.Launch.Visibility -ne 'Visible' -or $state.Step -ne 'Finish' -or
            $ui.RecoveryDetails.Visibility -ne 'Visible' -or $ui.RecoveryDetails.IsExpanded) { throw 'Missing launch or backup controls.' }
        Invoke-FixtureClick $ui.Back
        $handoff = $state.Handoff
        $routes = @{Spotify=2; Discord=3; Gmail=4}
        foreach ($service in 'Spotify','Discord','Gmail') {
            $state.Handoff = 'param($record,$page) if (!$record.Version -or $page -ne ' + $routes[$service] + ') {throw "wrong provider"}'
            Assert-SetupLayout
            if ($service -eq 'Gmail') {
                Invoke-FixtureClick $ui.Gmail
                Assert-SetupLayout
                Assert-GuideFlow $service
                Invoke-FixtureClick $ui.Back
                Invoke-FixtureClick $ui.Gmail
                Invoke-FixtureClick $ui.Review
            } else {
                if ($ui[$service].Content -ne 'Open Glass') { throw "Wrong action for $service." }
                Assert-GuideFlow $service
                Invoke-FixtureClick $ui[$service]
                if ($state.Step -ne 'Connections' -or !$state.Opening -or !$state.Job -or $ui[$service].IsEnabled) {
                    throw "$service must open its Glass page directly and prevent a second launch."
                }
            }
            Wait-SetupResult
            if (!$state.Running -or $state.Step -ne 'Connections' -or $window.Closed) { throw 'Account setup handoff failed.' }
        }
        $state.Handoff = $handoff
        Invoke-FixtureClick $ui.Review
        if ($mode -eq 'Install') {
            $ui.Launch.IsChecked = $false
            Invoke-FixtureClick $ui.Review
            if (!$window.Closed -or $state.Job) { throw 'Launch opt-out ignored.' }
        } else {
            $state.Handoff = 'throw "Failed launch fixture."'
            Invoke-FixtureClick $ui.Review
            try { Wait-SetupResult } catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
            if ($window.Closed -or $state.Job -or $ui.Status.Text -notlike '*retry*' -or !$ui.Review.IsEnabled) { throw 'Launch retry unavailable.' }
            $state.Handoff = 'param($record,$page) if($page -ne 5){throw "wrong finish route"}'
            Invoke-FixtureClick $ui.Review
            Wait-SetupResult
            if (!$window.Closed) { throw 'Successful launch did not finish.' }
        }
        $timer.Stop()
    }
    $warning = Get-SetupNotice $withSignIn @($warningNotice) 'Fresh'
    if ($warning -ne $warningNotice -or $warning.Contains($enabledNotice) -or $ui.Receipt.Text -notlike "*$digest") {
        throw 'A failed sign-in request must keep the receipt without claiming success.'
    }
    if (!(Get-SetupNotice $fresh @() 'Fresh').StartsWith('Startup is off.')) { throw 'Startup changed without a request.' }
    Write-Output 'Passed offline install and update flows, preferences, account buttons, skip, launch, opt-out, retry, permission management and backup checks.'
} finally {
    $timer.Stop()
    foreach ($name in $fixtureFiles) { [IO.File]::Delete((Join-Path $root $name)) }
    foreach ($name in ($fixtureFiles + @('Glass.msix','GlassSetup.exe','Release.json'))) {
        $path = Join-Path $retained $name
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
    }
    foreach ($path in $complete,$snapshot,$fixture,$launcher,$index,$package) {
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
    }
    foreach ($dir in $retained,$cache,$folder,$root) {
        if ([IO.Directory]::Exists($dir)) { [IO.Directory]::Delete($dir, $false) }
    }
}
