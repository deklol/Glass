#Requires -Version 5.1
#Requires -PSEdition Desktop
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ReleaseHash,
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{40}$')][string]$Signer
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Assert-SetupSignature([string]$Path, [string]$Publisher) {
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Publisher) {
        throw "Windows could not verify the Glass publisher for $([IO.Path]::GetFileName($Path)). Use a trusted release. Private test builds require independent certificate verification. Setup never changes certificate trust."
    }
}

function Get-SetupPin([string]$Launcher, [string]$Publisher) {
    if ([IO.Path]::GetFileName($Launcher) -ine 'GlassSetup.exe' -or
        ([IO.File]::GetAttributes($Launcher) -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Use the original GlassSetup.exe from the signed release.'
    }
    Assert-SetupSignature $Launcher $Publisher
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($Launcher)
    if ($info.ProductName -cne 'Glass' -or $info.FileDescription -cne 'Glass Setup' -or
        $info.Comments -cnotmatch '^Glass\.Desktop SHA256 ([A-F0-9]{64})$') {
        throw 'This launcher has no signed Glass release record.'
    }
    $Matches[1]
}

function Assert-SetupFolder([string]$Folder) {
    if ($Folder -notmatch '^[A-Za-z]:\\' -or [Management.Automation.WildcardPattern]::ContainsWildcardCharacters($Folder) -or
        [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Folder)).DriveType -ne 'Fixed') {
        throw 'Extract the complete setup kit to a regular folder on a local fixed drive.'
    }
    for ($path = $Folder; $path; $path = [IO.Path]::GetDirectoryName($path)) {
        if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Use a local folder without links or cloud redirection.'
        }
    }
}

function Get-PreviousSetup([string]$File, [string]$Publisher, [string]$Version) {
    $folder = [IO.Path]::GetDirectoryName($File)
    Assert-SetupFolder $folder
    $record = Get-Item -LiteralPath $File
    if ($record.Name -ine 'Release.json' -or $record.PSIsContainer -or $record.Length -gt 16KB -or
        ($record.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Select the original Release.json.' }
    $old = Get-Content -LiteralPath $File -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($old.Name -cne 'Glass.Desktop' -or $old.Signer -ne $Publisher -or $old.Version -ne $Version) {
        throw "Choose the signed Glass $Version kit from the same publisher."
    }
    $pin = ''
    if ($old.PSObject.Properties['Setup']) {
        $pin = Get-SetupPin (Join-Path $folder 'GlassSetup.exe') $Publisher
        if ($pin -ne (Get-FileHash -LiteralPath $File).Hash) { throw 'The previous launcher and release record do not match.' }
    }
    @{ Folder = $folder; Hash = $pin }
}

function Open-SetupKit([string]$Folder, [string]$Hash, [string]$Publisher, $Locks) {
    Assert-SetupFolder $Folder
    $launcher = Join-Path $Folder 'GlassSetup.exe'
    if ((Get-SetupPin $launcher $Publisher) -ne $Hash) { throw 'The setup launcher belongs to another kit.' }
    $files = [ordered]@{
        'Release.json' = $Hash
        'Setup-Glass.ps1' = 'Setup'
        'Manage-Glass.ps1' = 'Controller'
        'New-GlassRestorePoint.ps1' = 'RestorePoint'
        'Glass.msix' = 'Package'
    }
    foreach ($file in $files.Keys) {
        $path = Join-Path $Folder $file
        if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) { throw "Refusing a linked file $file." }
        $inputFile = [IO.File]::OpenRead($path)
        $Locks.Add($inputFile)
        $index = $file -eq 'Release.json'
        $limit = if ($index) { 16KB } elseif ($file -eq 'Glass.msix') { 64MB } else { 128KB }
        $digest = if ($index) { $Hash } else { $release.($files[$file]) }
        if ($inputFile.Length -gt $limit -or $digest -notmatch '^[0-9a-f]{64}$' -or
            (Get-FileHash -InputStream $inputFile).Hash -ne $digest) {
            throw "The contents of $file differ from the signed kit. Extract a fresh copy."
        }
        if ($index) {
            $release = Get-Content -LiteralPath $path -Raw -Encoding UTF8 | ConvertFrom-Json
            if ($release.Signer -ne $Publisher -or $release.Name -cne 'Glass.Desktop' -or
                $release.Version -ne [Diagnostics.FileVersionInfo]::GetVersionInfo($launcher).FileVersion -or
                $release.Architecture -cne 'x64' -or $release.Version -notmatch '^\d+\.\d+\.\d+\.\d+$') {
                throw 'Unexpected release identity.'
            }
        } else { Assert-SetupSignature $path $Publisher }
    }
    $release
}

function Get-SetupMode($Release, $Installed) {
    if (!$Installed) { return 'Install' }
    if (@($Installed).Count -ne 1 -or $Installed.Publisher -cne $Release.Publisher -or
        $Installed.IsDevelopmentMode -or $Installed.Status -ne 'Ok') {
        throw 'A different or unhealthy Glass installation was found. Keep its files and use the matching recovery kit.'
    }
    if ([version]$Installed.Version -gt [version]$Release.Version) {
        throw 'A newer Glass is installed. Open the setup kit for the installed version.'
    }
    if ([version]$Installed.Version -eq [version]$Release.Version) { return 'Remove' }
    'Update'
}

function Get-SetupCacheFolder([string]$Cache, [version]$Version) {
    if ($Version.Revision -ne 0) { throw 'Expected a Glass package version ending in .0.' }
    $folder = Join-Path $Cache "Glass-$($Version.ToString(3))"
    Assert-GlassPath $folder
    $folder
}

# Open-SetupKit checks the signed launcher, release, package and deployment scripts.
# Also bind the rehearsal and external guide to the release before keeping a copy.
function Open-RetainedKit([string]$Folder, [string]$Hash, [string]$Publisher, $Locks) {
    $record = Open-SetupKit $Folder $Hash $Publisher $Locks
    $archive = [IO.Compression.ZipFile]::OpenRead((Join-Path $Folder 'Glass.msix'))
    try {
        $guide = $archive.GetEntry('accounts.html')
        if (!$guide -or $guide.Length -lt 1 -or $guide.Length -gt 1MB) { throw 'The package has no valid account guide.' }
        $reader = $guide.Open()
        try { $guideHash = (Get-FileHash -InputStream $reader).Hash }
        finally { $reader.Dispose() }
    } finally { $archive.Dispose() }
    foreach ($file in 'GlassSetup.exe','accounts.html','Test-GlassDeployment.ps1') {
        $path = Join-Path $Folder $file
        Assert-GlassPath $path
        $stream = [IO.File]::OpenRead($path)
        $Locks.Add($stream)
        $limit = if ($file -eq 'Test-GlassDeployment.ps1') { 128KB } else { 1MB }
        if ($stream.Length -lt 1 -or $stream.Length -gt $limit) { throw "Invalid size for $file." }
        if ($file -eq 'GlassSetup.exe') {
            if ((Get-SetupPin $path $Publisher) -ne $Hash) { throw 'The signed setup launcher changed.' }
        } else {
            $expected = if ($file -eq 'accounts.html') { $guideHash } else { $record.Rehearsal }
            if ((Get-FileHash -InputStream $stream).Hash -ne $expected) { throw "The signed kit does not match $file." }
            if ($file -ne 'accounts.html') { Assert-SetupSignature $path $Publisher }
        }
    }
    $record
}

function Save-SetupKit([string]$Source, [string]$Cache, [string]$Hash, [string]$Publisher) {
    $held = [Collections.Generic.List[IDisposable]]::new()
    try {
        $record = Open-RetainedKit $Source $Hash $Publisher $held
        $target = Get-SetupCacheFolder $Cache $record.Version
        $existing = Test-Path -LiteralPath $target
        if ($existing) {
            $destination = $target
        } else {
            $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Cache))
            if ($drive.AvailableFreeSpace -lt 80MB) { throw 'Allow 80 MiB for the verified setup kit.' }
            [void][IO.Directory]::CreateDirectory($Cache)
            Assert-SetupFolder $Cache
            $destination = Join-Path $Cache ('.Glass-' + [guid]::NewGuid().ToString('N') + '.partial')
            [void](New-Item -ItemType Directory -Path $destination -ErrorAction Stop)
        }
        foreach ($file in 'GlassSetup.exe','Release.json','accounts.html','Glass.msix','Manage-Glass.ps1',
                         'Setup-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1') {
            Assert-SetupFolder $destination
            $inputPath = Join-Path $Source $file
            $outputPath = Join-Path $destination $file
            Assert-GlassPath $outputPath
            if (!$existing) { [IO.File]::Copy($inputPath, $outputPath, $false) }
            if ([IO.FileInfo]::new($outputPath).Length -ne [IO.FileInfo]::new($inputPath).Length -or
                (Get-FileHash -LiteralPath $outputPath).Hash -ne (Get-FileHash -LiteralPath $inputPath).Hash) {
                throw "The retained kit differs at $file. Setup preserved both copies and stopped before installation."
            }
        }
        if (!$existing) {
            Assert-SetupFolder $destination
            Assert-GlassPath $target
            [IO.Directory]::Move($destination,$target)
        }
        $target
    } finally { foreach ($stream in $held) { $stream.Dispose() } }
}

function Find-PreviousSetup([string]$Cache, $Installed, [string]$Publisher) {
    $folder = Get-SetupCacheFolder $Cache $Installed.Version
    if (!(Test-Path -LiteralPath $folder)) { return }
    $old = Get-PreviousSetup (Join-Path $folder 'Release.json') $Publisher $Installed.Version
    if (!$old.Hash) { return }
    $held = [Collections.Generic.List[IDisposable]]::new()
    try {
        $record = Open-RetainedKit $folder $old.Hash $Publisher $held
        Assert-GlassRegistration $Installed @{Data=$record}
        $old
    } finally { foreach ($stream in $held) { $stream.Dispose() } }
}

function Test-SetupCloseEnabled($Installed) {
    if (!$Installed -or [version]$Installed.Version -lt [version]'0.1.27.0') { return $false }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try {
        $task = Get-GlassCloseTask $identity.User.Value (Join-Path $Installed.InstallLocation 'glass-close.exe')
        [bool]($task -and $task.Enabled)
    } finally { $identity.Dispose() }
}

function Get-SetupArguments([string]$Mode, [string]$Hash, $Old, [bool]$Running, [long]$Manual, [bool]$AdminClose = $false) {
    if ($Mode -in 'EnableClose','DisableClose') { return @{ ReleaseHash=$Hash; Action=$Mode } }
    $options = @{ ReleaseHash = $Hash; Action = 'Install' }
    switch ($Mode) {
        'Install' {
            if ($Manual -gt 0) { $options.ManualPointRecord = $Manual }
        }
        'Remove' {
            if ($Running) { throw 'Press Ctrl + Alt + Shift + G to exit Glass. Check that the Windows taskbar has returned, then try again.' }
            $options.Action = 'Remove'
        }
        'Update' {
            if (!$Old -or $Old.Hash -notmatch '^[a-f0-9]{64}$' -or !$Old.Folder) {
                throw 'Choose the previous signed kit so Glass can restore it if the update fails.'
            }
            $options.PreviousRelease = $Old.Folder
            $options.PreviousHash = $Old.Hash
            if ($Running) { $options.Restart = $true }
        }
        default { throw 'Unknown setup action.' }
    }
    if ($AdminClose -and $Mode -ne 'Remove') { $options.EnableAdminClose = $true }
    $options
}

function Get-SetupSelection([string]$Page, $Controls) {
    if ($Page -ne 'Permission') { return $Page }
    if ($Controls.EnableClose.IsChecked -eq $Controls.DisableClose.IsChecked) {
        throw 'Select Enable or Disable first.'
    }
    if ($Controls.EnableClose.IsChecked) { return 'EnableClose' }
    'DisableClose'
}

function Get-ManualCheckpoint {
    $query = @{LogName='Application';ProviderName='System Restore';Id=8194;StartTime=(Get-Date).AddHours(-1)}
    $tool = Join-Path ([Environment]::SystemDirectory) 'SystemPropertiesProtection.exe'
    $point = Get-WinEvent -FilterHashtable $query -ErrorAction SilentlyContinue |
        Where-Object { $_.Properties.Count -ge 2 -and $_.Properties[0].Value.Trim().Trim('"') -eq $tool } |
        Select-Object -First 1
    if (!$point) { throw 'No manual checkpoint was found from the last hour. Open Create a restore point in Windows, create one, then try again.' }
    $point.RecordId
}

function New-SetupWindow {
    [Windows.Markup.XamlReader]::Parse(@'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        Title="Glass Setup" Width="560" SizeToContent="Height" MaxHeight="680" ResizeMode="CanMinimize"
        WindowStartupLocation="CenterScreen" Background="#16171B" Foreground="#FAFAFB"
        FontFamily="Segoe UI" FontSize="14" UseLayoutRounding="True">
  <Window.Resources>
    <Style TargetType="TextBlock">
      <Setter Property="TextWrapping" Value="Wrap"/>
    </Style>
    <Style TargetType="Button">
      <Setter Property="MinHeight" Value="38"/>
      <Setter Property="Padding" Value="18,8"/>
      <Setter Property="Background" Value="#32343C"/>
      <Setter Property="Foreground" Value="#FFFFFF"/>
      <Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border Name="Frame" CornerRadius="9" Background="{TemplateBinding Background}"
                    BorderThickness="2" BorderBrush="Transparent" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center" RecognizesAccessKey="True"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="Frame" Property="BorderBrush" Value="White"/></Trigger>
              <Trigger Property="IsMouseOver" Value="True"><Setter Property="Opacity" Value="0.88"/></Trigger>
              <Trigger Property="IsPressed" Value="True"><Setter Property="Opacity" Value="0.72"/></Trigger>
              <Trigger Property="IsEnabled" Value="False"><Setter Property="Opacity" Value="0.62"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
  </Window.Resources>
  <ScrollViewer VerticalScrollBarVisibility="Auto" HorizontalScrollBarVisibility="Disabled">
    <StackPanel Margin="28,25">
      <DockPanel>
        <Border Background="#292B31" Width="42" Height="42" CornerRadius="21" DockPanel.Dock="Left" Margin="0,0,14,0">
          <Path Stroke="#F4B489" StrokeThickness="3.2" StrokeStartLineCap="Round" StrokeEndLineCap="Round"
                Data="M30,12 A12.5,12.5 0 1 0 33.5,21 H21"/>
        </Border>
        <TextBlock Text="Glass" FontSize="22" FontWeight="SemiBold" VerticalAlignment="Center" DockPanel.Dock="Left"/>
        <TextBlock Name="Version" Foreground="#C4C7D0" VerticalAlignment="Center" HorizontalAlignment="Right"/>
      </DockPanel>
      <TextBlock Name="TitleText" FontSize="26" FontWeight="SemiBold" Margin="0,24,0,8"/>
      <TextBlock Name="Intro" Foreground="#D5D7DE" LineHeight="21"/>
      <Border Name="Options" Background="#24262D" CornerRadius="13" Margin="0,18,0,0" Padding="17,15">
        <StackPanel>
          <TextBlock Name="Caption" FontWeight="SemiBold" Foreground="#F4B489"/>
          <TextBlock Name="Details" Margin="0,6,0,0" Foreground="#DFE0E6" LineHeight="21"/>
          <CheckBox Name="Manual" Margin="0,13,0,0" Foreground="White" Visibility="Collapsed"
                    Content="Use the restore point I created in the last hour"/>
          <StackPanel Name="OldKit" Visibility="Collapsed">
            <Button Name="Choose" HorizontalAlignment="Left" Content="Choose previous kit" Margin="0,12,0,6"/>
            <TextBlock Name="KitName" Foreground="#D5D7DE"/>
            <StackPanel Name="Legacy" Visibility="Collapsed">
              <TextBlock Text="Paste the previous release SHA-256 from its trusted recovery guide." Margin="0,8"/>
              <TextBox Name="Digest" AutomationProperties.Name="Previous release SHA-256"
                       MaxLength="64" Padding="6" FontFamily="Consolas" FontSize="13"/>
            </StackPanel>
          </StackPanel>
          <StackPanel Name="CloseOption" Visibility="Collapsed">
            <CheckBox Name="AdminClose" Margin="0,15,0,0" Foreground="White" FontWeight="SemiBold"
                      Content="Allow closing administrator windows (optional)"/>
            <TextBlock Margin="20,5,0,0" Foreground="#D5D7DE" FontSize="13" LineHeight="18"
                       Text="Windows asks for approval during setup. A task for your account runs the signed Glass helper only when needed. Each X asks that window to close without extra approval. Apps can still ask you to save."/>
          </StackPanel>
          <StackPanel Name="Permission" Visibility="Collapsed" Orientation="Horizontal" Margin="0,14,0,0">
            <RadioButton Name="EnableClose" GroupName="Permission" Foreground="White" Content="Enable" Margin="0,0,25,0"/>
            <RadioButton Name="DisableClose" GroupName="Permission" Foreground="White" Content="Disable"/>
          </StackPanel>
          <Button Name="Manage" HorizontalAlignment="Left" Margin="0,14,0,0" Visibility="Collapsed" Content="Manage permission"/>
        </StackPanel>
      </Border>
      <ProgressBar Name="Progress" Height="3" Foreground="#F4B489" Background="#373942" Visibility="Collapsed" Margin="0,16,0,0"/>
      <TextBlock Name="Status" Foreground="#C4C7D0" LineHeight="20" Margin="0,16,0,0" AutomationProperties.LiveSetting="Polite"/>
      <TextBox Name="Receipt" Visibility="Collapsed" TextWrapping="Wrap" Margin="0,12,0,0" Padding="10"
               AutomationProperties.Name="Private recovery receipt" FontSize="13" IsReadOnly="True"
               Background="#24262D" Foreground="#DFE0E6" BorderThickness="0"/>
      <StackPanel Orientation="Horizontal" HorizontalAlignment="Right" Margin="0,20,0,0">
        <Button Name="Cancel" Content="Cancel" IsCancel="True" MinWidth="92" Margin="0,0,10,0"/>
        <Button Name="Review" Background="#F4B489" Foreground="#241B18"/>
      </StackPanel>
    </StackPanel>
  </ScrollViewer>
</Window>
'@)
}

function Show-SetupPlan($Ui, [string]$Mode, [string]$Version, [string]$Previous, [bool]$CloseEnabled = $false) {
    $Ui.Version.Text = "Version $Version   /   Windows 11 x64"
    $Ui.Review.Content = "Review $($Mode.ToLowerInvariant())"
    $Ui.Status.Text = 'Review checks your PC first. You can cancel before anything changes.'
    $supported = [version]$Version -ge [version]'0.1.27.0'
    $offerClose = $Mode -in 'Install','Update' -and $supported
    $Ui.AdminClose.IsChecked = $offerClose -and $Mode -eq 'Update' -and $CloseEnabled
    $Ui.CloseOption.Visibility = if ($offerClose) { 'Visible' } else { 'Collapsed' }
    $Ui.Manage.Visibility = if ($Mode -in 'Remove','Permission' -and $supported) { 'Visible' } else { 'Collapsed' }
    $Ui.Permission.Visibility = if ($Mode -eq 'Permission') { 'Visible' } else { 'Collapsed' }
    switch ($Mode) {
        'Install' {
            $Ui.TitleText.Text = 'Install Glass for this account'
            $Ui.Intro.Text = 'Glass takes over the taskbar while running. Windows Explorer stays installed. Open Glass from Start when you are ready. Launch at sign-in starts off.'
            $Ui.Caption.Text = 'A restore point first'
            $Ui.Details.Text = 'Windows asks for administrator approval to create or verify a restore point. If that fails, setup stops before installing. Glass itself runs as you.'
            $Ui.Manual.Visibility = 'Visible'
        }
        'Update' {
            $Ui.TitleText.Text = "Update Glass from $Previous"
            $Ui.Intro.Text = 'Keep your preferences and update this account. If Glass is open, it will close and restart. Unsaved timers reset. Other applications stay open.'
            $Ui.Caption.Text = 'Keep a way back'
            $Ui.Details.Text = "Setup checks the previous $Previous kit for recovery. If missing, choose Release.json from your extracted copy."
            if ([version]$Previous -ge [version]'0.1.27.0') {
                $Ui.Details.Text += ' If enabled, Windows asks to remove the previous close permission before updating.'
            }
            $Ui.OldKit.Visibility = 'Visible'
        }
        'Remove' {
            $Ui.TitleText.Text = if ($supported) { 'Manage installed Glass' } else { 'Uninstall Glass' }
            $Ui.Manage.Content = 'Manage permission'
            $Ui.Intro.Text = 'Check that the Windows taskbar is back. If Glass is still running, press Ctrl + Alt + Shift + G to exit. You can cancel to disconnect accounts first.'
            $Ui.Caption.Text = 'Keep a private recovery copy'
            $Ui.Details.Text = 'Remove Glass from this account. Setup saves the package, preferences and supported caches. Account sessions may be lost. Separate Codex hooks and Windows certificate trust stay unchanged.'
            $Ui.Details.Text += ' If enabled, approve removal of the close permission first.'
            $Ui.Review.Content = 'Review removal'
        }
        'Permission' {
            if (!$supported) { throw 'This version cannot change administrator close permission.' }
            $Ui.TitleText.Text = 'Manage close permission'
            $Ui.Intro.Text = 'Change how thumbnail X buttons handle administrator windows. Glass stays installed and can keep running.'
            $Ui.Caption.Text = 'Only for your Windows account'
            $Ui.Details.Text = 'Enable lets the signed helper run on demand to close one window without repeated approval. Disable removes this task. Windows may ask you to approve the change.'
            $Ui.EnableClose.IsChecked = $Ui.DisableClose.IsChecked = $false
            $Ui.Manage.Content = 'Back to installation options'
            $Ui.Review.Content = 'Review permission'
        }
    }
    if ($Mode -in 'Install','Update') {
        $Ui.Details.Text += ' Setup keeps a verified kit in %LOCALAPPDATA%\Glass.Updates for future updates and removal.'
    }
}

function Get-SetupReceipt($Messages, [string]$Root, [string]$Action) {
    $id = $hash = $null
    foreach ($line in $Messages) {
        if ($line -match '^Recovery ID ([a-f0-9]{32}) in ') { $id = $Matches[1] }
        if ($line -match '^Record SHA256 ([a-f0-9]{64})$') { $hash = $Matches[1] }
    }
    if (!$id -or !$hash) { throw "Could not verify the receipt. Inspect registration and retain $Root." }
    $folder = Join-Path $Root $id
    if ((Get-FileHash -LiteralPath (Join-Path $folder 'Snapshot.json')).Hash -ne $hash -or
        (Get-Content -LiteralPath (Join-Path $folder 'Completed.txt') -Raw).Trim() -ne "$Action complete") {
        throw "Could not verify the final transaction. Keep $folder for recovery."
    }
    "Recovery ID  $id" + [Environment]::NewLine + "Snapshot SHA-256  $hash"
}

function Start-SetupCheck($State, [bool]$Commit) {
    $options = $State.Arguments.Clone()
    if ($Commit) { $options.Confirm = $false }
    else { $options.WhatIf = $true }
    # Use typed arguments. Neither file names nor GUI input are evaluated as commands.
    $job = [PowerShell]::Create()
    try {
        [void]$job.AddCommand($State.Controller).AddParameters($options)
        $State.Pending = $job.BeginInvoke()
        $State.Job = $job
        $State.Commit = $Commit
    } catch {
        $job.Dispose()
        throw
    }
}

function Set-SetupBusy([bool]$Busy, [string]$Text) {
    $ui.Progress.IsIndeterminate = $Busy
    $ui.Progress.Visibility = if ($Busy) { 'Visible' } else { 'Collapsed' }
    $ui.Options.IsEnabled = $ui.Review.IsEnabled = $ui.Cancel.IsEnabled = !$Busy
    $ui.Status.Text = $Text
    if ($Busy) { $timer.Start() } else { $timer.Stop() }
}

function Confirm-SetupPlan {
    $summary = "$($ui.TitleText.Text)?"+[Environment]::NewLine+[Environment]::NewLine+
               $ui.Intro.Text+[Environment]::NewLine+[Environment]::NewLine+$ui.Details.Text
    if ($state.Arguments.Action -in 'EnableClose','DisableClose') {
        $change = if ($state.Arguments.Action -eq 'EnableClose') { 'Enable' } else { 'Disable' }
        $summary = "$change administrator close permission for this Windows account?" + [Environment]::NewLine + $ui.Details.Text
    } elseif ($state.Arguments.ContainsKey('EnableAdminClose')) {
        $summary += [Environment]::NewLine+[Environment]::NewLine+'Allow the signed helper to request closing administrator windows for this account. You can decline Windows approval and keep Glass installed.'
    }
    [Windows.MessageBox]::Show($window,$summary,'Confirm Glass Setup','YesNo','Question','No') -eq 'Yes'
}

function Complete-SetupStep {
    if (!$state.Pending.IsCompleted) { return }
    $timer.Stop()
    $job = $state.Job
    try {
        [void]$job.EndInvoke($state.Pending)
        if ($job.HadErrors) { throw $job.Streams.Error[0] }
        $messages = @($job.Streams.Information | ForEach-Object { $_.MessageData.ToString() })
    } finally {
        $job.Dispose()
        $state.Job = $null
    }
    if (!$state.Commit) {
        if (!(Confirm-SetupPlan)) {
            Set-SetupBusy $false 'Cancelled. No changes were made.'
            return
        }
        if ($state.Arguments.Action -eq 'Install') {
            $state.Kit = Save-SetupKit $PSScriptRoot $cache $ReleaseHash $Signer
        }
        Start-SetupCheck $state $true
        Set-SetupBusy $true 'Applying the verified plan. Keep setup open until the final checks finish.'
        return
    }
    if ($state.Arguments.Action -in 'EnableClose','DisableClose') {
        $message = $messages | Where-Object { $_ -like 'Administrator close *' } | Select-Object -Last 1
        if (!$message) { throw 'The permission change could not be verified.' }
        Set-SetupBusy $false $message
        return
    }
    $ui.Receipt.Text = Get-SetupReceipt $messages $recovery $state.Arguments.Action
    $ui.Receipt.Visibility = 'Visible'
    $ui.Options.Visibility = $ui.Review.Visibility = 'Collapsed'
    $ui.Cancel.Content = 'Close'
    if ($mode -eq 'Remove') {
        $ui.TitleText.Text = 'Glass was removed'
        $ui.Intro.Text = 'The package was removed from this Windows account. Keep the signed setup kit with your private receipt for recovery.'
    } else {
        $ui.TitleText.Text = 'Glass is ready'
        $ui.Intro.Text = 'Open Glass from Start. In Settings, open Plugins for Codex setup, Accounts for Spotify, Discord and Gmail, or Pills to customise your bar. Press Ctrl + Alt + Shift + G to exit Glass.'
    }
    $result = "Save this receipt privately. Keep the backup in $recovery."
    if ($state.Kit) { $result += [Environment]::NewLine + "Setup kit saved in $($state.Kit)." }
    if ($state.Arguments.ContainsKey('EnableAdminClose')) {
        $notice = $messages | Where-Object { $_ -like 'Administrator close *' } | Select-Object -Last 1
        if (!$notice) { $notice = 'Administrator close permission could not be verified.' }
        $result = $notice + [Environment]::NewLine + $result
    }
    Set-SetupBusy $false $result
}

Add-Type -AssemblyName PresentationFramework
Add-Type -AssemblyName System.IO.Compression.FileSystem
$locks = [Collections.Generic.List[IDisposable]]::new()
$state = @{ Job = $null; Previous = $null; Kit = $null; Controller = Join-Path $PSScriptRoot 'Manage-Glass.ps1' }
$recovery = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Glass.Recovery'
$cache = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Glass.Updates'
try {
    $release = Open-SetupKit $PSScriptRoot $ReleaseHash $Signer $locks
    # Import only read-only validators from the signed, hash-checked, locked controller.
    $errors = $null
    $ast = [Management.Automation.Language.Parser]::ParseFile($state.Controller,[ref]$null,[ref]$errors)
    if ($errors.Count) { throw $errors[0] }
    foreach ($item in $ast.EndBlock.Statements) {
        if ($item -is [Management.Automation.Language.FunctionDefinitionAst] -and
            $item.Name -in 'Assert-GlassPath','Assert-GlassRegistration','Assert-GlassCloseTask','Get-GlassCloseTask') {
            . ([scriptblock]::Create($item.Extent.Text))
        }
    }
    $installed = Get-AppxPackage -Name 'Glass.Desktop'
    $mode = Get-SetupMode $release $installed
    $state.Page = $mode
    $previous = if ($installed) { $installed.Version }
    $window = New-SetupWindow
    $window.MaxHeight = [Math]::Min(680, [Windows.SystemParameters]::WorkArea.Height)
    $ui = @{}
    foreach ($name in 'TitleText','Version','Intro','Options','Caption','Details','Manual','OldKit','Choose',
             'KitName','Legacy','Digest','CloseOption','AdminClose','Permission','EnableClose','DisableClose','Manage',
             'Progress','Status','Receipt','Cancel','Review') {
        $ui[$name] = $window.FindName($name)
    }
    $enabled = $mode -eq 'Update' -and (Test-SetupCloseEnabled $installed)
    Show-SetupPlan $ui $mode $release.Version $previous $enabled
    if ($mode -eq 'Update') {
        try {
            $prior = Find-PreviousSetup $cache $installed $Signer
            if ($prior) {
                $state.Previous = $prior.Folder
                $ui.Digest.Text = $prior.Hash
                $ui.KitName.Text = "Verified Glass $previous recovery kit"
            }
        } catch { $ui.Status.Text = 'Saved kit could not be verified. Choose the previous signed kit manually.' }
    }
    $timer = [Windows.Threading.DispatcherTimer]::new()
    $timer.Interval = [TimeSpan]::FromMilliseconds(140)
    $timer.Add_Tick({
        try { Complete-SetupStep }
        catch {
            Set-SetupBusy $false $_.Exception.GetBaseException().Message
            if ($state.Commit -and $state.Page -ne 'Permission') {
                $ui.Review.Visibility = 'Collapsed'
                $ui.Cancel.Content = 'Close'
                $ui.Status.Text += " Setup stopped. Check Installed apps and keep any receipt in $recovery before retrying."
            }
        }
    })
    $window.Add_Closing({ param($sender,$eventArgs) $eventArgs.Cancel = $null -ne $state.Job -or $timer.IsEnabled })
    $ui.Manage.Add_Click({
        $state.Page = if ($state.Page -eq 'Remove') { 'Permission' } else { 'Remove' }
        Show-SetupPlan $ui $state.Page $release.Version $previous
    })
    $ui.Choose.Add_Click({
        $file = [Microsoft.Win32.OpenFileDialog]::new()
        $file.Title = "Choose Release.json from Glass $previous"
        $file.Filter = 'Glass release record|Release.json'
        if (!$file.ShowDialog($window)) { return }
        $state.Previous = $null
        $ui.Digest.Clear()
        $ui.KitName.Text = ''
        $ui.Legacy.Visibility = 'Collapsed'
        try {
            $old = Get-PreviousSetup $file.FileName $Signer $previous
            if (!$old.Hash) { $ui.Legacy.Visibility = 'Visible' }
            $ui.Digest.Text = $old.Hash
            $state.Previous = $old.Folder
            $ui.KitName.Text = $old.Folder
        } catch { $ui.Status.Text = $_.Exception.Message }
    })
    $ui.Review.Add_Click({
        try {
            $selection = Get-SetupSelection $state.Page $ui
            $running = $false
            if ($installed -and $state.Page -ne 'Permission') {
                $exe = Join-Path $installed.InstallLocation 'glass.exe'
                $running = [bool](Get-Process -Name glass -ErrorAction SilentlyContinue | Where-Object Path -eq $exe)
            }
            $old = if ($state.Previous) { @{ Folder = $state.Previous; Hash = $ui.Digest.Text.Trim() } }
            $manual = if ($ui.Manual.IsChecked) { Get-ManualCheckpoint } else { 0 }
            $state.Arguments = Get-SetupArguments $selection $ReleaseHash $old $running $manual $ui.AdminClose.IsChecked
            Start-SetupCheck $state $false
            Set-SetupBusy $true 'Checking the signed files, Windows and your current installation.'
        } catch { $ui.Status.Text = $_.Exception.GetBaseException().Message }
    })
    [void]$window.ShowDialog()
} catch {
    [void][Windows.MessageBox]::Show($_.Exception.GetBaseException().Message,'Glass Setup','OK','Warning')
} finally {
    foreach ($stream in $locks) { $stream.Dispose() }
}
