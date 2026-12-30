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
    Get-SetupRecoveryFolder (Get-SetupCacheFolder $Cache $Installed.Version) $Installed $Publisher
}

function Get-SetupRecoveryFolder([string]$Folder, $Installed, [string]$Publisher) {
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

# The signed current launcher pins these two files through Release.json.
# They are for this upgrade only. Retained copies need just the normal kit.
function Get-IncludedRecovery([string]$Source, $Release) {
    $version = $Release.PSObject.Properties['RecoveryVersion']
    $digest = $Release.PSObject.Properties['RecoveryHash']
    if (!$version -and !$digest) { return }
    if (!$version -or !$digest -or $version.Value -notmatch '^\d+\.\d+\.\d+\.0$' -or
        $digest.Value -notmatch '^[0-9A-Fa-f]{64}$') { throw 'Invalid recovery version or signature record.' }
    $folder = Join-Path $Source 'Recovery'
    Assert-SetupFolder $folder
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        $previous = Read-GlassRelease $folder $digest.Value
        if ($previous.Data.Version -cne $version.Value) { throw 'The backup version differs from the signed installer.' }
        Assert-GlassUpgrade $previous @{Data=$Release}
        @{Folder=$folder; Hash=$previous.Hash; Data=$previous.Data}
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
}

function Resolve-SetupRecovery([string]$Source, [string]$Cache, $Installed, $Release) {
    # A missing or damaged local copy must not mask a separately verified backup.
    try {
        $saved = Find-PreviousSetup $Cache $Installed $Release.Signer
        if ($saved) { return $saved }
    } catch {
        Write-Verbose "Saved setup unavailable. $($_.Exception.Message)"
    }
    $version = $Release.PSObject.Properties['RecoveryVersion']
    if ($version -and $version.Value -eq $Installed.Version) {
        $prior = Get-IncludedRecovery $Source $Release
        Assert-GlassRegistration $Installed $prior
        return $prior
    }
    # Also recognise the previous extracted installer beside the new one.
    $name = 'Glass-' + ([version]$Installed.Version).ToString(3) + '-Windows-x64'
    $parent = [IO.Path]::GetDirectoryName($Source)
    if (!$parent) { return }
    foreach ($leaf in $name, "$name-Upgrade") {
        $folder = Join-Path $parent $leaf
        if (!(Test-Path -LiteralPath $folder -PathType Container)) { continue }
        try {
            $old = Get-SetupRecoveryFolder $folder $Installed $Release.Signer
            if ($old) { return $old }
        } catch { Write-Verbose "Adjacent setup unavailable. $($_.Exception.Message)" }
    }
}

function Test-SetupCloseEnabled($Installed) {
    if (!$Installed -or [version]$Installed.Version -lt [version]'0.1.27.0') { return $false }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try {
        $task = Get-GlassCloseTask $identity.User.Value (Join-Path $Installed.InstallLocation 'glass-close.exe')
        [bool]($task -and $task.Enabled)
    } finally { $identity.Dispose() }
}

function Test-SetupCodexHelper {
    # Only look for Glass's own program here. The controller inspects the exact
    # registration only when removal is explicitly selected.
    $candidate = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Glass-Codex\glass-codex.exe'
    try {
        Assert-GlassPath $candidate
        Test-Path -LiteralPath $candidate -PathType Leaf
    } catch { $false }
}

function Get-SetupCodexHash($Ui, [string]$Selection) {
    if ($Selection -ne 'Remove' -or $Ui.CodexOption.Visibility -ne 'Visible' -or !$Ui.RemoveCodex.IsChecked) { return }
    $recorded = $Ui.HelperHash.Text.Trim()
    # Pin the original reviewed helper (DEV100). Never derive the expected
    # hash from the executable about to be removed.
    if (!$recorded) { return 'A7A0F249521415140D59DE657D00AFECFF4B5DECFC53A115AF867C5BB277E076' }
    if ($recorded -notmatch '^[a-f0-9]{64}$') {
        throw 'Enter the 64-character SHA-256 recorded at registration or clear the field for the original helper.'
    }
    $recorded
}

function Get-SetupArguments([string]$Mode, [string]$Hash, $Old, [bool]$Running, [long]$Manual,
                            [bool]$AdminClose = $false, [bool]$SignIn = $false, [string]$Startup = 'Unknown',
                            [bool]$SkipRestorePoint = $false, [string]$CodexHash = '') {
    if ($CodexHash -and ($Mode -ne 'Remove' -or $CodexHash -notmatch '^[a-f0-9]{64}$')) {
        throw 'A verified helper hash is valid only when uninstalling Glass.'
    }
    if ($SkipRestorePoint -and ($Mode -ne 'Install' -or $Manual)) {
        throw 'Only a fresh install can skip a restore point. Clear the manual selection first.'
    }
    if ($Mode -in 'EnableClose','DisableClose') { return @{ ReleaseHash=$Hash; Action=$Mode } }
    $options = @{ ReleaseHash = $Hash; Action = 'Install' }
    switch ($Mode) {
        'Install' {
            if ($Manual -gt 0) { $options.ManualPointRecord = $Manual }
            if ($SkipRestorePoint) { $options.SkipRestorePoint = $true }
            if ($SignIn) { $options.EnableSignIn = $true }
        }
        'Remove' {
            if ($Running) { $options.CloseForRemoval = $true }
            if ($CodexHash) {
                $options.RemoveCodex = $true
                $options.CodexHash = $CodexHash
            }
            $options.Action = 'Remove'
        }
        'Update' {
            if (!$Old -or $Old.Hash -notmatch '^[a-f0-9]{64}$' -or !$Old.Folder) {
                throw 'Glass could not verify a backup of the installed version. The current version is unchanged.'
            }
            $options.PreviousRelease = $Old.Folder
            $options.PreviousHash = $Old.Hash
            if ($Startup -eq 'On' -and !$SignIn) { $options.DisableSignIn = $true }
            if ($Startup -eq 'Off' -and $SignIn) { $options.EnableSignIn = $true }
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
    if (!$point) { return 0 }
    $point.RecordId
}

function Test-SetupRestorePolicy {
    # No readable policy does not establish whether the system drive is protected.
    try {
        $key = 'HKEY_LOCAL_MACHINE\SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore'
        [Microsoft.Win32.Registry]::GetValue($key, 'DisableSR', 0) -eq 1
    } catch { $false }
}

function Open-SystemProtection {
    $tool = Join-Path ([Environment]::SystemDirectory) 'SystemPropertiesProtection.exe'
    Start-Process -FilePath $tool -WorkingDirectory ([Environment]::SystemDirectory) -ErrorAction Stop
}

function New-SetupContent {
    [Windows.Markup.XamlReader]::Parse(@'
<UserControl xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
             xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
             Foreground="#FAFAFA" FontFamily="Segoe UI" FontSize="14"
             UseLayoutRounding="True" TextOptions.TextFormattingMode="Display"
             HorizontalContentAlignment="Stretch" VerticalContentAlignment="Stretch">
  <UserControl.Background>
    <RadialGradientBrush Center="0.1,0" GradientOrigin="0.1,0" RadiusX="0.95" RadiusY="0.78">
      <GradientStop Offset="0" Color="#352A2A"/>
      <GradientStop Offset="0.56" Color="#1C1B21"/>
      <GradientStop Offset="1" Color="#131419"/>
    </RadialGradientBrush>
  </UserControl.Background>
  <UserControl.Resources>
    <BooleanToVisibilityConverter x:Key="CheckedVisibility"/>
    <ControlTemplate x:Key="Disclosure" TargetType="Expander">
      <StackPanel>
        <ToggleButton HorizontalAlignment="Left" Cursor="Hand" Content="{TemplateBinding Header}"
                      IsChecked="{Binding IsExpanded, RelativeSource={RelativeSource TemplatedParent}, Mode=TwoWay}">
          <ToggleButton.Template>
            <ControlTemplate TargetType="ToggleButton">
              <StackPanel Orientation="Horizontal" Background="Transparent" Margin="0,4">
                <Path Name="Chevron" Data="M0,0 L4,4 8,0" Stroke="#FFBB8B" StrokeThickness="1.6"
                      VerticalAlignment="Center" RenderTransformOrigin="0.5,0.5" Margin="1,0,10,0"/>
                <ContentPresenter TextBlock.Foreground="#FFCCA6"/>
              </StackPanel>
              <ControlTemplate.Triggers>
                <Trigger Property="IsChecked" Value="True">
                  <Setter TargetName="Chevron" Property="RenderTransform"><Setter.Value><RotateTransform Angle="180"/></Setter.Value></Setter>
                </Trigger>
              </ControlTemplate.Triggers>
            </ControlTemplate>
          </ToggleButton.Template>
        </ToggleButton>
        <ContentPresenter Name="ExpandedBody" Visibility="Collapsed"/>
      </StackPanel>
      <ControlTemplate.Triggers>
        <Trigger Property="IsExpanded" Value="True"><Setter TargetName="ExpandedBody" Property="Visibility" Value="Visible"/></Trigger>
      </ControlTemplate.Triggers>
    </ControlTemplate>
    <!-- Glass popup easing and ENTER_MS from crates/ui/src/transitions.rs and motion.rs. -->
    <Storyboard x:Key="PageIn" FillBehavior="Stop">
      <DoubleAnimationUsingKeyFrames Storyboard.TargetProperty="(UIElement.RenderTransform).(TranslateTransform.Y)">
        <LinearDoubleKeyFrame KeyTime="0" Value="8"/>
        <SplineDoubleKeyFrame KeyTime="0:0:0.14" KeySpline="0.2,0.75 0.2,1" Value="0"/>
      </DoubleAnimationUsingKeyFrames>
      <DoubleAnimationUsingKeyFrames Storyboard.TargetProperty="Opacity">
        <LinearDoubleKeyFrame KeyTime="0" Value="0.4"/>
        <SplineDoubleKeyFrame KeyTime="0:0:0.14" KeySpline="0.2,0.75 0.2,1" Value="1"/>
      </DoubleAnimationUsingKeyFrames>
    </Storyboard>
    <!-- Match the Afterglow pane and pill rims in composition/afterglow.rs. -->
    <LinearGradientBrush x:Key="PaneRim" StartPoint="0,0" EndPoint="0,1">
      <GradientStop Offset="0" Color="#78E6CFC4"/>
      <GradientStop Offset="0.52" Color="#21E6CFC4"/>
      <GradientStop Offset="1" Color="#3BE6CFC4"/>
    </LinearGradientBrush>
    <LinearGradientBrush x:Key="Pane" StartPoint="0,0" EndPoint="0.9,1">
      <GradientStop Offset="0" Color="#40D8A887"/>
      <GradientStop Offset="0.55" Color="#26A59AB2"/>
      <GradientStop Offset="1" Color="#1D948CA3"/>
    </LinearGradientBrush>
    <LinearGradientBrush x:Key="Primary" StartPoint="0,0" EndPoint="0,1">
      <GradientStop Offset="0" Color="#FFCCA6"/>
      <GradientStop Offset="1" Color="#FFB47F"/>
    </LinearGradientBrush>
    <Style TargetType="TextBlock">
      <Setter Property="TextWrapping" Value="Wrap"/>
    </Style>
    <Style x:Key="Body" TargetType="TextBlock" BasedOn="{StaticResource {x:Type TextBlock}}">
      <Setter Property="Foreground" Value="#C3C6CE"/>
      <Setter Property="LineHeight" Value="21"/>
      <Setter Property="Margin" Value="0,4,0,0"/>
    </Style>
    <Style x:Key="Card" TargetType="Border">
      <Setter Property="Background" Value="{StaticResource Pane}"/>
      <Setter Property="BorderBrush" Value="{StaticResource PaneRim}"/>
      <Setter Property="BorderThickness" Value="1"/>
      <Setter Property="Padding" Value="20,17"/>
      <Setter Property="CornerRadius" Value="18"/>
      <Setter Property="Margin" Value="0,0,0,14"/>
    </Style>
    <Style TargetType="Button">
      <Setter Property="MinHeight" Value="40"/>
      <Setter Property="Padding" Value="15,7"/>
      <Setter Property="Background" Value="#26E2D8DE"/>
      <Setter Property="Foreground" Value="#FFFFFF"/>
      <Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Grid Background="Transparent">
              <Ellipse Name="Light" Height="14" Margin="2,0,2,-6" VerticalAlignment="Bottom" Opacity="0" IsHitTestVisible="False">
                <Ellipse.Fill>
                  <RadialGradientBrush>
                    <GradientStop Color="#B8FFB57F" Offset="0"/>
                    <GradientStop Color="#00FFB57F" Offset="1"/>
                  </RadialGradientBrush>
                </Ellipse.Fill>
              </Ellipse>
              <Border Name="Frame" CornerRadius="20" Background="{TemplateBinding Background}"
                      BorderThickness="2" BorderBrush="Transparent" Padding="{TemplateBinding Padding}"
                      RenderTransformOrigin="0.5,0.5">
                <Border.RenderTransform>
                  <TransformGroup><ScaleTransform/><TranslateTransform/></TransformGroup>
                </Border.RenderTransform>
                <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center" RecognizesAccessKey="True"/>
              </Border>
            </Grid>
            <ControlTemplate.Triggers>
              <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="Frame" Property="BorderBrush" Value="White"/></Trigger>
              <!-- Stable hit area, native lift and press scale, Windows motion preference. -->
              <MultiDataTrigger>
                <MultiDataTrigger.Conditions>
                  <Condition Binding="{Binding RelativeSource={RelativeSource TemplatedParent}, Path=IsMouseOver}" Value="True"/>
                  <Condition Binding="{Binding Source={x:Static SystemParameters.ClientAreaAnimation}}" Value="True"/>
                </MultiDataTrigger.Conditions>
                <MultiDataTrigger.EnterActions>
                  <BeginStoryboard>
                    <Storyboard>
                      <DoubleAnimationUsingKeyFrames Storyboard.TargetName="Frame" Storyboard.TargetProperty="(UIElement.RenderTransform).(TransformGroup.Children)[1].(TranslateTransform.Y)">
                        <SplineDoubleKeyFrame KeyTime="0:0:0.14" KeySpline="0.16,0.8 0.2,1" Value="-3"/>
                      </DoubleAnimationUsingKeyFrames>
                      <DoubleAnimation Storyboard.TargetName="Light" Storyboard.TargetProperty="Opacity" To="0.72" Duration="0:0:0.14"/>
                    </Storyboard>
                  </BeginStoryboard>
                </MultiDataTrigger.EnterActions>
                <MultiDataTrigger.ExitActions>
                  <BeginStoryboard>
                    <Storyboard FillBehavior="Stop">
                      <DoubleAnimation Storyboard.TargetName="Frame" Storyboard.TargetProperty="(UIElement.RenderTransform).(TransformGroup.Children)[1].(TranslateTransform.Y)" To="0" Duration="0:0:0.112"/>
                      <DoubleAnimation Storyboard.TargetName="Light" Storyboard.TargetProperty="Opacity" To="0" Duration="0:0:0.112"/>
                    </Storyboard>
                  </BeginStoryboard>
                </MultiDataTrigger.ExitActions>
              </MultiDataTrigger>
              <MultiDataTrigger>
                <MultiDataTrigger.Conditions>
                  <Condition Binding="{Binding RelativeSource={RelativeSource TemplatedParent}, Path=IsPressed}" Value="True"/>
                  <Condition Binding="{Binding Source={x:Static SystemParameters.ClientAreaAnimation}}" Value="True"/>
                </MultiDataTrigger.Conditions>
                <MultiDataTrigger.EnterActions>
                  <BeginStoryboard><Storyboard>
                    <DoubleAnimation Storyboard.TargetName="Frame" Storyboard.TargetProperty="(UIElement.RenderTransform).(TransformGroup.Children)[0].(ScaleTransform.ScaleX)" To="0.955" Duration="0:0:0.075"/>
                    <DoubleAnimation Storyboard.TargetName="Frame" Storyboard.TargetProperty="(UIElement.RenderTransform).(TransformGroup.Children)[0].(ScaleTransform.ScaleY)" To="0.955" Duration="0:0:0.075"/>
                  </Storyboard></BeginStoryboard>
                </MultiDataTrigger.EnterActions>
                <MultiDataTrigger.ExitActions>
                  <BeginStoryboard><Storyboard FillBehavior="Stop">
                    <DoubleAnimation Storyboard.TargetName="Frame" Storyboard.TargetProperty="(UIElement.RenderTransform).(TransformGroup.Children)[0].(ScaleTransform.ScaleX)" To="1" Duration="0:0:0.14"/>
                    <DoubleAnimation Storyboard.TargetName="Frame" Storyboard.TargetProperty="(UIElement.RenderTransform).(TransformGroup.Children)[0].(ScaleTransform.ScaleY)" To="1" Duration="0:0:0.14"/>
                  </Storyboard></BeginStoryboard>
                </MultiDataTrigger.ExitActions>
              </MultiDataTrigger>
              <Trigger Property="IsPressed" Value="True"><Setter Property="Opacity" Value="0.68"/></Trigger>
              <Trigger Property="IsEnabled" Value="False"><Setter Property="Opacity" Value="0.55"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
    <Style TargetType="CheckBox">
      <Setter Property="Foreground" Value="#FAFAFA"/>
      <Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="CheckBox">
            <DockPanel Background="Transparent">
              <Border Name="Check" Width="20" Height="20" Margin="0,1,12,0" CornerRadius="6" BorderThickness="1"
                      BorderBrush="#A7ACB9" VerticalAlignment="Top">
                <Path Name="Mark" Data="M 4,9 L 8,13 L 15,5" Visibility="Hidden" Stroke="#201B19"
                      StrokeThickness="2" StrokeLineJoin="Round" StrokeEndLineCap="Round" StrokeStartLineCap="Round"/>
              </Border>
              <ContentPresenter VerticalAlignment="Center"/>
            </DockPanel>
            <ControlTemplate.Triggers>
              <Trigger Property="IsChecked" Value="True">
                <Setter TargetName="Check" Property="Background" Value="#FFBB8B"/>
                <Setter TargetName="Check" Property="BorderBrush" Value="#FFBB8B"/>
                <Setter TargetName="Mark" Property="Visibility" Value="Visible"/>
              </Trigger>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="Check" Property="BorderBrush" Value="White"/></Trigger>
              <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="Check" Property="BorderBrush" Value="White"/></Trigger>
              <Trigger Property="IsEnabled" Value="False"><Setter Property="Opacity" Value="0.7"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
    <!-- The Settings thumb has a three-pixel face. Keep a wider drag target. -->
    <ControlTemplate x:Key="TrackPage" TargetType="RepeatButton"><Border Background="Transparent"/></ControlTemplate>
    <Style TargetType="ScrollBar">
      <Setter Property="Width" Value="16"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ScrollBar">
            <Track Name="PART_Track" Orientation="Vertical" IsDirectionReversed="True" Margin="0,12">
              <Track.DecreaseRepeatButton>
                <RepeatButton Template="{StaticResource TrackPage}" Command="ScrollBar.PageUpCommand" Focusable="False"/>
              </Track.DecreaseRepeatButton>
              <Track.Thumb>
                <Thumb Cursor="Hand" MinHeight="20">
                  <Thumb.Template>
                    <ControlTemplate TargetType="Thumb">
                      <Grid Background="Transparent">
                        <Border Name="Handle" Background="#85C3C6CE" CornerRadius="2" Width="3"/>
                      </Grid>
                      <ControlTemplate.Triggers>
                        <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="Handle" Property="Background" Value="#FFE3CB"/></Trigger>
                        <Trigger Property="IsDragging" Value="True"><Setter TargetName="Handle" Property="Background" Value="#FFBB8B"/></Trigger>
                      </ControlTemplate.Triggers>
                    </ControlTemplate>
                  </Thumb.Template>
                </Thumb>
              </Track.Thumb>
              <Track.IncreaseRepeatButton>
                <RepeatButton Template="{StaticResource TrackPage}" Command="ScrollBar.PageDownCommand" Focusable="False"/>
              </Track.IncreaseRepeatButton>
            </Track>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
    <DataTemplate x:Key="SpotifyLogo">
      <Canvas Width="32" Height="32" VerticalAlignment="Center" Margin="0,0,14,0">
        <Ellipse Fill="#1ED760" Width="32" Height="32"/>
        <Path Stroke="#0B2313" StrokeThickness="2.5" StrokeStartLineCap="Round" StrokeEndLineCap="Round" Data="M6,11 Q16,7 26,13"/>
        <Path Stroke="#0B2313" StrokeThickness="2.1" StrokeStartLineCap="Round" StrokeEndLineCap="Round" Data="M7,16 Q16,12 24,18 M8,21 Q16,18 22,22"/>
      </Canvas>
    </DataTemplate>
    <DataTemplate x:Key="DiscordLogo">
      <Canvas Width="32" Height="32" VerticalAlignment="Center" Margin="0,0,14,0">
        <Ellipse Fill="#5865F2" Width="32" Height="32"/>
        <Path Fill="White" Data="M7,9Q10,7 13,7L14,9Q16,8.5 18,9L19,7Q22,7 25,9Q29,15 28,21Q25,24 21,24L19.5,22L22,20.5Q16,23 10,20.5L12.5,22L11,24Q7,24 4,21Q3,15 7,9Z"/>
        <Ellipse Fill="#5865F2" Canvas.Top="14" Canvas.Left="10" Width="4" Height="5"/>
        <Ellipse Fill="#5865F2" Canvas.Top="14" Canvas.Left="18" Width="4" Height="5"/>
      </Canvas>
    </DataTemplate>
    <DataTemplate x:Key="GmailLogo">
      <Canvas Width="32" Height="32" VerticalAlignment="Center" Margin="0,0,14,0">
        <Ellipse Fill="White" Width="32" Height="32"/>
        <Path Fill="#4285F4" Data="M5,12L10,15V24H6Q5,24 5,23Z"/>
        <Path Fill="#34A853" Data="M27,12L22,15V24H26Q27,24 27,23Z"/>
        <Path Fill="#EA4335" Data="M5,12V10Q5,6 9,9L16,14L23,9Q27,6 27,10V12L16,20Z"/>
        <Path Fill="#FBBC04" Data="M22,10L24,8.5Q27,7 27,10V12L22,16Z"/>
        <Path Fill="#C5221F" Data="M10,10L8,8.5Q5,7 5,10V12L10,16Z"/>
      </Canvas>
    </DataTemplate>
  </UserControl.Resources>
  <Grid>
    <Grid.RowDefinitions>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="*"/>
      <RowDefinition Height="Auto"/>
    </Grid.RowDefinitions>
    <StackPanel Margin="32,24,32,0">
      <DockPanel>
        <Viewbox Height="30" Width="30" Margin="0,0,10,0">
          <Canvas Width="32" Height="32">
            <Path Stroke="#FFBB8B" StrokeThickness="3.2" StrokeStartLineCap="Round" StrokeEndLineCap="Round"
                  Data="M25.2,6.8 A13,13 0 1 0 29,16 H17"/>
          </Canvas>
        </Viewbox>
        <TextBlock Text="Glass Setup" FontSize="21" FontWeight="SemiBold" VerticalAlignment="Center"/>
        <TextBlock Name="Version" FontSize="13" Foreground="#ADB2BF" VerticalAlignment="Center" HorizontalAlignment="Right"/>
      </DockPanel>
      <Grid Name="Track" Height="3" Margin="0,18,0,0">
        <UniformGrid Rows="1" Margin="-3,0">
          <Border/><Border/><Border/><Border/><Border/>
        </UniformGrid>
      </Grid>
    </StackPanel>
    <ScrollViewer Name="Steps" Grid.Row="1" VerticalScrollBarVisibility="Auto" HorizontalScrollBarVisibility="Disabled">
      <StackPanel Name="Body" Margin="32,22,32,10">
        <StackPanel.RenderTransform><TranslateTransform/></StackPanel.RenderTransform>
        <TextBlock Name="Stage" Foreground="#FFBB8B" FontWeight="SemiBold" FontSize="13"/>
        <TextBlock Name="TitleText" FontSize="29" FontWeight="SemiBold" Margin="0,5,0,3"/>
        <TextBlock Name="Intro" Style="{StaticResource Body}" FontSize="15" LineHeight="22" Margin="0,4,0,16"/>
        <StackPanel Name="Welcome" Visibility="Collapsed">
          <Border CornerRadius="18" Padding="0" Margin="0,1,0,18">
            <Border.Background>
              <LinearGradientBrush StartPoint="0,1" EndPoint="1,0">
                <GradientStop Offset="0" Color="#31293D"/>
                <GradientStop Offset="0.52" Color="#584656"/>
                <GradientStop Offset="1" Color="#AF7154"/>
              </LinearGradientBrush>
            </Border.Background>
            <Viewbox>
              <Canvas Width="540" Height="168" ClipToBounds="True">
                <Path Fill="#40FFB17C" Data="M38,168 C233,144 239,13 525,0 C287,31 241,163 38,168Z"/>
                <Path Fill="#99FFB587" Data="M10,152 C236,180 228,24 540,18 C279,41 223,195 10,152Z"/>
                <Path Fill="#58E2BCD8" Data="M0,141 C193,164 227,16 456,0 C244,24 201,177 0,141Z"/>
                <Path Fill="#58FFC89F" Data="M134,168 C299,134 317,60 540,46 C342,79 291,156 134,168Z"/>
                <Path Fill="#41E2D1FF" Data="M190,168 C335,152 406,78 540,80 Q417,87 289,168Z"/>
                <Border Canvas.Left="44" Canvas.Top="55" Width="452" Height="60" CornerRadius="23"
                        Background="#E217181F" BorderBrush="#65FFFFFF" BorderThickness="1">
                  <StackPanel Orientation="Horizontal" HorizontalAlignment="Center" VerticalAlignment="Center">
                    <Path Width="22" Height="22" Stretch="Fill" Fill="#FFC197" Data="M0,0H10V10H0Z M12,0H22V10H12Z M0,12H10V22H0Z M12,12H22V22H12Z"/>
                    <Border Background="#FFBE78" CornerRadius="5" Margin="22,0,0,0" Width="26" Height="21">
                      <Path Fill="#FFF1CC" Data="M3,6 L23,6 21,17 5,17Z"/>
                    </Border>
                    <Border Background="#BDB5FF" CornerRadius="13" Margin="20,0" Width="26" Height="26">
                      <Path Fill="#302D50" Data="M13,2 L16,10 24,13 16,16 13,24 10,16 2,13 10,10Z"/>
                    </Border>
                    <Border Width="1" Height="24" Background="#47FFFFFF"/>
                    <Path Margin="22,0" Stroke="#FFC197" StrokeThickness="2.8" StrokeStartLineCap="Round" StrokeEndLineCap="Round" Data="M0,10V16 M6,3V23 M12,7V19 M18,0V26 M24,5V21 M30,9V17"/>
                    <Path Fill="White" Data="M0,4H3V11L12,4V22L3,15V22H0Z M30,2H35V24H30Z M39,2H44V24H39Z M62,4L71,11V4H74V22H71V15L62,22Z"/>
                    <Border Margin="22,0" Width="1" Height="24" Background="#47FFFFFF"/>
                    <Path Stroke="#E7E7F3" StrokeThickness="2.2" StrokeStartLineCap="Round" Data="M0,7Q12,-4 24,7 M4,12Q12,5 20,12 M9,17Q12,14 15,17 M12,21V22"/>
                    <Path Fill="#F3F3F5" Margin="17,0,0,0" Data="M0,8H5L12,2V24L5,18H0Z"/>
                    <Path Stroke="#F3F3F5" StrokeThickness="2.1" Data="M3,7Q9,13 3,19 M7,3Q17,13 7,23"/>
                  </StackPanel>
                </Border>
              </Canvas>
            </Viewbox>
          </Border>
          <TextBlock Name="Overview" FontWeight="SemiBold" FontSize="15"/>
          <TextBlock Name="WelcomeNote" Style="{StaticResource Body}"/>
        </StackPanel>
        <StackPanel Name="Options" Visibility="Collapsed">
          <Border Name="Startup" Style="{StaticResource Card}">
            <StackPanel>
              <CheckBox Name="SignIn"><TextBlock Text="Start Glass when I sign in"/></CheckBox>
              <TextBlock Name="StartupNote" Style="{StaticResource Body}" Margin="32,4,0,0"/>
            </StackPanel>
          </Border>
          <Border Name="CloseOption" Style="{StaticResource Card}" Visibility="Collapsed">
            <StackPanel>
              <CheckBox Name="AdminClose"><TextBlock Text="Allow closing apps running as administrator"/></CheckBox>
              <TextBlock Style="{StaticResource Body}" Margin="32,4,0,0"
                         Text="Windows asks to add a helper. Glass still runs as a standard app."/>
            </StackPanel>
          </Border>
          <Border Style="{StaticResource Card}" Margin="0">
            <StackPanel>
              <CheckBox Name="Restore" IsChecked="True" Visibility="Collapsed">
                <TextBlock Text="Windows restore point (recommended)"/>
              </CheckBox>
              <TextBlock Name="Caption" FontWeight="SemiBold" Foreground="#FFBD92"/>
              <TextBlock Name="Details" Style="{StaticResource Body}"/>
              <StackPanel Name="CodexOption" Margin="0,14,0,0" Visibility="Collapsed">
                <CheckBox Name="RemoveCodex"><TextBlock Text="Also remove the Glass helper for Codex"/></CheckBox>
                <TextBlock Style="{StaticResource Body}" Margin="32,4,0,0" Text="Removes only Glass's three status hooks and verified helper. Codex and your chats stay in place."/>
                <Expander Name="CustomHelper" Template="{StaticResource Disclosure}" Header="Other helper build" Margin="32,8,0,0"
                          Visibility="{Binding ElementName=RemoveCodex,Path=IsChecked,Converter={StaticResource CheckedVisibility}}">
                  <StackPanel>
                    <TextBlock Style="{StaticResource Body}" Text="Paste the SHA-256 saved when registering that build. Leave blank for the original helper."/>
                    <TextBox Name="HelperHash" AutomationProperties.Name="Original helper SHA-256" Padding="8" Background="#201F26"
                             BorderBrush="#73717F" Foreground="White" TextWrapping="Wrap" FontFamily="Consolas"/>
                  </StackPanel>
                </Expander>
              </StackPanel>
              <CheckBox Name="Manual" Margin="32,10,0,0" Visibility="Collapsed">
                <TextBlock Text="Use one I created in the last hour instead"/>
              </CheckBox>
              <Button Name="Protection" HorizontalAlignment="Left" Visibility="Collapsed"
                      Content="Open System Protection" Margin="32,12,0,0"/>
              <Button Name="Locate" HorizontalAlignment="Left" Visibility="Collapsed"
                      Content="Locate original installer" Margin="0,12,0,0"/>
              <WrapPanel Name="Permission" Visibility="Collapsed" Margin="0,14,0,0">
                <RadioButton Name="EnableClose" GroupName="Permission" Foreground="White" Content="Enable" Margin="0,0,25,0"/>
                <RadioButton Name="DisableClose" GroupName="Permission" Foreground="White" Content="Disable"/>
              </WrapPanel>
              <WrapPanel>
                <Button Name="Manage" Margin="0,14,8,0" Visibility="Collapsed"/>
                <Button Name="Reconnect" Content="Set up accounts" Margin="0,14,0,0" Visibility="Collapsed"/>
              </WrapPanel>
            </StackPanel>
          </Border>
        </StackPanel>
        <Border Name="Summary" Style="{StaticResource Card}" Visibility="Collapsed">
          <StackPanel>
            <TextBlock Text="Your choices" Foreground="#FFCCA6" FontWeight="SemiBold" Margin="0,0,0,12"/>
            <TextBlock Name="SummaryText" LineHeight="22"/>
          </StackPanel>
        </Border>
        <StackPanel Name="Checkpoint" Visibility="Collapsed">
          <Border Style="{StaticResource Card}">
            <StackPanel>
              <TextBlock Text="Check System Protection" FontWeight="SemiBold" Foreground="#FFBD92"/>
              <TextBlock Name="RetryNote" Style="{StaticResource Body}"/>
              <Button Name="RetryProtection" Content="Open System Protection" HorizontalAlignment="Left" Margin="0,12,0,0"/>
              <CheckBox Name="RetryManual" Margin="0,14,0,0">
                <TextBlock Text="Use a restore point I created in the last hour"/>
              </CheckBox>
            </StackPanel>
          </Border>
          <Border Style="{StaticResource Card}" Margin="0">
            <StackPanel>
              <TextBlock Text="Use Glass recovery only" FontWeight="SemiBold"/>
              <TextBlock Style="{StaticResource Body}" Text="Glass keeps its own recovery files. You can still uninstall Glass and return to the Windows taskbar."/>
              <Button Name="SkipPoint" HorizontalAlignment="Left" Margin="0,12,0,0" Padding="10,7">
                <TextBlock Text="Continue without restore point"/>
              </Button>
            </StackPanel>
          </Border>
        </StackPanel>
        <StackPanel Name="Connections" Visibility="Collapsed">
          <Border Style="{StaticResource Card}" Padding="12,16">
            <DockPanel>
              <StackPanel Name="SpotifyActions" Orientation="Horizontal" DockPanel.Dock="Right"
                          HorizontalAlignment="Right" VerticalAlignment="Center">
                <Button Name="SpotifyGuide" Tag="2" Content="Guide" Padding="9,7" Margin="0,0,5,0"
                        Foreground="#FFD1B0" Background="Transparent" ToolTip="View illustrated Spotify guide"
                        AutomationProperties.Name="View illustrated Spotify guide"/>
                <Button Name="Spotify" Content="Open Glass" Width="100" Padding="9,7"
                        AutomationProperties.Name="Open Spotify in Glass"/>
              </StackPanel>
              <ContentControl Content="" ContentTemplate="{StaticResource SpotifyLogo}" Focusable="False" VerticalAlignment="Center"/>
              <StackPanel Margin="0,0,4,0">
                <TextBlock Text="Spotify" FontWeight="SemiBold" FontSize="16"/>
                <TextBlock Name="SpotifyNote" Style="{StaticResource Body}"/>
              </StackPanel>
            </DockPanel>
          </Border>
          <Border Style="{StaticResource Card}" Padding="12,16">
            <DockPanel>
              <StackPanel Name="DiscordActions" Orientation="Horizontal" DockPanel.Dock="Right"
                          HorizontalAlignment="Right" VerticalAlignment="Center">
                <Button Name="DiscordGuide" Tag="3" Content="Guide" Padding="9,7" Margin="0,0,5,0"
                        Foreground="#FFD1B0" Background="Transparent" ToolTip="View illustrated Discord guide"
                        AutomationProperties.Name="View illustrated Discord guide"/>
                <Button Name="Discord" Content="Open Glass" Width="100" Padding="9,7"
                        AutomationProperties.Name="Open Discord in Glass"/>
              </StackPanel>
              <ContentControl Content="" ContentTemplate="{StaticResource DiscordLogo}" Focusable="False" VerticalAlignment="Center"/>
              <StackPanel Margin="0,0,4,0">
                <TextBlock Text="Discord" FontWeight="SemiBold" FontSize="16"/>
                <TextBlock Name="DiscordNote" Style="{StaticResource Body}"/>
              </StackPanel>
            </DockPanel>
          </Border>
          <Border Style="{StaticResource Card}" Padding="12,16">
            <DockPanel>
              <StackPanel Name="GmailActions" Orientation="Horizontal" DockPanel.Dock="Right"
                          HorizontalAlignment="Right" VerticalAlignment="Center">
                <Button Name="Gmail" Content="Set up" Width="100" Padding="9,7"
                        AutomationProperties.Name="Set up Gmail"/>
              </StackPanel>
              <ContentControl Content="" ContentTemplate="{StaticResource GmailLogo}" Focusable="False" VerticalAlignment="Center"/>
              <StackPanel Margin="0,0,4,0">
                <TextBlock Text="Gmail" FontWeight="SemiBold" FontSize="16"/>
                <TextBlock Name="GmailNote" Style="{StaticResource Body}"/>
              </StackPanel>
            </DockPanel>
          </Border>
        </StackPanel>
        <StackPanel Name="GmailSetup" Visibility="Collapsed">
          <Border Style="{StaticResource Card}">
            <StackPanel>
              <DockPanel Margin="0,0,0,7">
                <ContentControl ContentTemplate="{StaticResource GmailLogo}" Focusable="False" Content=""/>
                <TextBlock Text="Before you start" VerticalAlignment="Center" FontSize="16" FontWeight="SemiBold"/>
              </DockPanel>
              <TextBlock Name="GmailDetails" Style="{StaticResource Body}"/>
              <Button Name="GmailGuide" Tag="4" HorizontalAlignment="Left" Margin="0,14,0,0" Content="View illustrated guide"/>
            </StackPanel>
          </Border>
          <DockPanel Margin="0,5,0,15">
            <TextBlock Text="&#xE72E;" FontFamily="Segoe Fluent Icons" FontSize="17" Foreground="#FFBB8B" Margin="2,3,14,0"/>
            <StackPanel>
              <TextBlock Text="Your permissions" FontWeight="SemiBold"/>
              <TextBlock Style="{StaticResource Body}" Text="The unread count requires permission to manage labels. Alerts require access to message headers. Glass does not edit your mail. Choose Disconnect in Accounts to stop updates."/>
            </StackPanel>
          </DockPanel>
        </StackPanel>
        <StackPanel Name="Finish" Visibility="Collapsed">
          <Border Style="{StaticResource Card}">
            <StackPanel>
              <CheckBox Name="Launch" IsChecked="True"><TextBlock Text="Launch Glass when finished"/></CheckBox>
              <TextBlock Name="LaunchNote" Style="{StaticResource Body}" Margin="32,5,0,0"/>
            </StackPanel>
          </Border>
          <Border Style="{StaticResource Card}">
            <StackPanel>
              <TextBlock Text="Return to Windows at any time" FontWeight="SemiBold"/>
              <TextBlock Style="{StaticResource Body}" Text="Press Ctrl + Alt + Shift + G to exit Glass and restore the Windows taskbar. To uninstall, open Glass Settings > General > Uninstall Glass."/>
            </StackPanel>
          </Border>
        </StackPanel>
        <ProgressBar Name="Progress" Height="4" Foreground="#F4B489" Background="#373942" Visibility="Collapsed" Margin="0,14,0,8"/>
        <TextBlock Name="Status" AutomationProperties.LiveSetting="Polite">
          <TextBlock.Style>
            <Style TargetType="TextBlock" BasedOn="{StaticResource Body}">
              <Style.Triggers>
                <Trigger Property="Text" Value=""><Setter Property="Visibility" Value="Collapsed"/></Trigger>
              </Style.Triggers>
            </Style>
          </TextBlock.Style>
        </TextBlock>
        <Expander Name="RecoveryDetails" Header="Backup details" Visibility="Collapsed"
                  Template="{StaticResource Disclosure}" Margin="0,12,0,0" Foreground="#DFE0E6" IsExpanded="False">
          <TextBox Name="Receipt" TextWrapping="Wrap" Margin="0,8,0,0" Padding="10"
                   AutomationProperties.Name="Private recovery receipt" FontSize="13" IsReadOnly="True"
                   Background="#24262D" Foreground="#DFE0E6" BorderThickness="0"/>
        </Expander>
      </StackPanel>
    </ScrollViewer>
    <Border Name="SetupFooter" Grid.Row="2" BorderBrush="#29EAD4C7" BorderThickness="0,1,0,0" Padding="24,12,24,18">
      <DockPanel LastChildFill="False">
        <Button Name="Cancel" DockPanel.Dock="Left" Background="Transparent" Foreground="#D1D4DD" Content="Cancel" IsCancel="True" Padding="9,7" Margin="0,6,0,0" VerticalAlignment="Bottom"/>
        <WrapPanel DockPanel.Dock="Right" HorizontalAlignment="Right">
          <Button Name="Back" Margin="0,6,8,0" Content="Back" Visibility="Collapsed"/>
          <Button Name="Review" Background="{StaticResource Primary}" Foreground="#211A17" Margin="0,6,0,0" MinWidth="110"/>
        </WrapPanel>
      </DockPanel>
    </Border>
    <!-- This in-window guide never navigates a browser or handles account credentials. -->
    <Grid Name="GuideOverlay" Grid.RowSpan="3" Visibility="Collapsed" Background="#CA090A0E"
          KeyboardNavigation.TabNavigation="Cycle" KeyboardNavigation.ControlTabNavigation="Cycle"
          AutomationProperties.Name="Illustrated account guide">
      <Border Margin="12" MaxWidth="544" MaxHeight="502" CornerRadius="24" BorderThickness="1"
              BorderBrush="{StaticResource PaneRim}">
        <Border.Background>
          <LinearGradientBrush StartPoint="0,0" EndPoint="0.95,1">
            <GradientStop Color="#332B2D" Offset="0"/>
            <GradientStop Color="#202128" Offset="0.45"/>
            <GradientStop Color="#191A20" Offset="1"/>
          </LinearGradientBrush>
        </Border.Background>
        <Grid>
          <Grid.RowDefinitions>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="*"/>
            <RowDefinition Height="Auto"/>
          </Grid.RowDefinitions>
          <StackPanel Margin="20,14,20,0">
            <DockPanel>
              <Button Name="GuideClose" DockPanel.Dock="Right" Content="Close" Padding="12,6"
                      AutomationProperties.Name="Close guide" ToolTip="Close guide (Esc)"/>
              <ContentControl Name="GuideLogo" VerticalAlignment="Center" Focusable="False" Content=""/>
              <StackPanel VerticalAlignment="Center">
                <TextBlock Name="GuideService" FontWeight="SemiBold" FontSize="16"/>
                <TextBlock Name="GuideCount" Foreground="#C7C9D1" FontSize="13"/>
              </StackPanel>
            </DockPanel>
            <UniformGrid Name="GuideTrack" Rows="1" Height="3" Margin="-2,14,-2,0"/>
          </StackPanel>
          <ScrollViewer Name="GuideScroll" Grid.Row="1" VerticalScrollBarVisibility="Auto" HorizontalScrollBarVisibility="Disabled">
            <StackPanel Name="GuideBody" Margin="20,17,20,12">
              <StackPanel.RenderTransform><TranslateTransform/></StackPanel.RenderTransform>
              <TextBlock Name="GuideHeading" FontSize="23" FontWeight="SemiBold" AutomationProperties.LiveSetting="Polite"/>
              <TextBlock Name="GuideText" Margin="0,7,0,0" LineHeight="21"/>
              <Border Background="#9A101116" BorderBrush="{StaticResource PaneRim}" BorderThickness="1"
                      CornerRadius="16" Padding="14" Margin="0,17,0,0">
                <StackPanel>
                  <DockPanel Margin="1,0,1,11">
                    <TextBlock DockPanel.Dock="Right" Text="Example" Foreground="#A2A8B6" FontSize="12" Margin="8,0,0,0"/>
                    <TextBlock Name="GuideContext" Foreground="#CCD0DB" FontSize="13" FontWeight="SemiBold"/>
                  </DockPanel>
                  <Border Background="{StaticResource Pane}" CornerRadius="12" Padding="12">
                    <StackPanel>
                      <DockPanel IsHitTestVisible="False">
                        <Grid DockPanel.Dock="Right" Margin="9,0,0,0">
                          <Border Name="GuideAction" Padding="12,7" CornerRadius="17" VerticalAlignment="Center" MaxWidth="132">
                            <TextBlock Name="GuideActionText" Foreground="#11141A" FontWeight="SemiBold" TextAlignment="Center"/>
                          </Border>
                          <Border Name="GuideToggle" VerticalAlignment="Center" Width="39" Height="22" CornerRadius="11"
                                  Background="{StaticResource Primary}">
                            <Ellipse Width="16" Height="16" Margin="3" HorizontalAlignment="Right" Fill="#211A17"/>
                          </Border>
                          <Path Data="M0,0 L1,15 L5,11 L9,18 L12,16 L8,9 L14,9 Z" Stroke="#15151B" StrokeThickness="1.4"
                                Fill="White" StrokeLineJoin="Round" Margin="0,0,-4,-9" HorizontalAlignment="Right" VerticalAlignment="Bottom"/>
                        </Grid>
                        <TextBlock Name="GuideLabel" VerticalAlignment="Center" FontSize="15" FontWeight="SemiBold"/>
                      </DockPanel>
                      <Border Name="GuideAddress" Margin="0,10,0,0" CornerRadius="8" Padding="8"
                              BorderBrush="#B9FFBB8B" BorderThickness="1" Background="#8C101116">
                        <TextBox Name="GuideValue" AutomationProperties.Name="Address to copy" FontFamily="Consolas" FontSize="13"
                                 IsReadOnly="True" TextWrapping="Wrap" Background="Transparent" Foreground="White"
                                 BorderThickness="0" SelectionBrush="#BD7A4B"/>
                      </Border>
                    </StackPanel>
                  </Border>
                </StackPanel>
              </Border>
              <DockPanel Margin="0,13,0,0">
                <TextBlock Text="&#xE946;" Foreground="#FFBB8B" FontFamily="Segoe Fluent Icons" Margin="0,4,10,0" FontSize="15"/>
                <TextBlock Name="GuideHint" Style="{StaticResource Body}" Margin="0"/>
              </DockPanel>
              <Button Name="GmailSkip" Margin="0,13,0,0" HorizontalAlignment="Left" Content="I have a desktop client ID"/>
            </StackPanel>
          </ScrollViewer>
          <Border Grid.Row="2" BorderThickness="0,1,0,0" BorderBrush="#27EAD4C7" Padding="20,12,20,16">
            <DockPanel LastChildFill="False">
              <Button Name="GuideBack" DockPanel.Dock="Left" Content="Back"/>
              <Button Name="GuideNext" DockPanel.Dock="Right" MinWidth="106" Content="Next"
                      Foreground="#211A17" Background="{StaticResource Primary}"/>
            </DockPanel>
          </Border>
        </Grid>
      </Border>
    </Grid>
  </Grid>
</UserControl>
'@)
}

function Get-SetupControls($Root, $Release) {
    $controls = @{}
    foreach ($name in ('Steps Body Version TitleText Intro Options Caption Details Manual Locate RecoveryDetails Startup ' +
        'Restore Protection Checkpoint RetryNote RetryProtection RetryManual SkipPoint ' +
        'SignIn StartupNote CloseOption AdminClose Permission EnableClose DisableClose Manage Reconnect Progress Status ' +
        'CodexOption RemoveCodex CustomHelper HelperHash ' +
        'Receipt Cancel Review Back Welcome Track Stage Overview WelcomeNote Summary SummaryText Connections Spotify Discord Gmail ' +
        'SpotifyActions DiscordActions GmailActions GmailSetup SpotifyGuide DiscordGuide GmailGuide ' +
        'SpotifyNote DiscordNote GmailNote GmailDetails ' +
        'Finish Launch LaunchNote SetupFooter ' +
        'GuideOverlay GuideLogo GuideService GuideCount GuideTrack GuideClose GuideScroll GuideBody GuideHeading ' +
        'GuideText GuideContext GuideLabel GuideAction GuideActionText GuideToggle GuideAddress GuideValue GuideHint ' +
        'GmailSkip GuideBack GuideNext').Split(' ')) {
        $controls[$name] = $Root.FindName($name)
        if (!$controls[$name]) { throw "Missing Glass Setup control $name." }
    }
    # This is the signed release record. Never inspect the user's account or
    # build environment. Older kits retain their original guide flow.
    $profile = if ($Release -and $Release.PSObject.Properties['ProviderProfile']) { $Release.ProviderProfile } else { 'SD-' }
    if ($profile -isnot [string] -or $profile -cnotmatch '\A[S-][D-][G-]\z') { throw 'Invalid account setup profile.' }
    $controls.ProviderProfile = $profile
    $controls.SpotifyNote.Text = if ($profile[0] -eq 'S') { 'Browse playlists and choose songs' } else { 'Requires your Spotify client ID' }
    $controls.DiscordNote.Text = if ($profile[1] -eq 'D') { 'See your voice channel and speakers' } else { 'Requires your Discord application ID' }
    if ($profile[2] -eq 'G') {
        $controls.GmailNote.Text = 'Unread count and optional new mail alerts'
        $controls.GmailDetails.Text = 'Enable Gmail in Glass, choose your alerts and review access with Google.'
    } else {
        $controls.GmailNote.Text = 'Requires a Google desktop client ID'
        $controls.GmailDetails.Text = 'Use your existing Google desktop client ID or follow the illustrated guide to create one. You can skip this service.'
    }
    $controls
}

# This value is for display only. Only the packaged StartupTask API may change it.
function Get-SetupStartup($Installed) {
    if (!$Installed) { return 'Fresh' }
    $family = $Installed.PackageFamilyName
    if ($family -notmatch '^Glass\.Desktop_[a-z0-9]{13}$') { return 'Unknown' }
    $key = "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$family\GlassDesktop"
    try {
        switch (Get-ItemPropertyValue -LiteralPath $key -Name State -ErrorAction Stop) {
            0 { return 'Off' }
            1 { return 'Blocked' }
            2 { return 'On' }
            3 { return 'PolicyOff' }
            4 { return 'PolicyOn' }
        }
    } catch { Write-Verbose 'Windows did not expose the saved startup choice.' }
    'Unknown'
}

function Set-SetupPage($Ui, [string]$Page, [int]$Number, [string]$Label, [string]$Title, [string]$Intro, [string]$Next) {
    foreach ($section in 'Welcome','Options','Summary','Checkpoint','Connections','GmailSetup','Finish') {
        $Ui[$section].Visibility = if ($Page -eq $section) { 'Visible' } else { 'Collapsed' }
    }
    $Ui.Stage.Text = if ($Number) { "Step $Number of 5   /   $Label" } else { $Label }
    $Ui.Track.Visibility = if ($Number) { 'Visible' } else { 'Collapsed' }
    $position = 0
    foreach ($segment in $Ui.Track.Children[0].Children) {
        $position++
        $segment.Margin = [Windows.Thickness]::new(3,0,3,0)
        $segment.CornerRadius = [Windows.CornerRadius]::new(2)
        $segment.Background = if ($position -le $Number) { '#FFB989' } else { '#31343C' }
    }
    $Ui.TitleText.Text = $Title
    $Ui.Intro.Text = $Intro
    $Ui.Status.Text = ''
    $Ui.Cancel.Content = if ($Number -ge 4 -or $Page -eq 'Complete') { 'Close' } else { 'Cancel' }
    $Ui.Cancel.Visibility = if ($Number -ge 4) { 'Collapsed' } else { 'Visible' }
    $Ui.Back.Visibility = if ($Number -in 2,3,5 -or $Page -eq 'GmailSetup') { 'Visible' } else { 'Collapsed' }
    $Ui.Review.IsEnabled = $true
    $Ui.Review.Visibility = if ($Next) { 'Visible' } else { 'Collapsed' }
    $Ui.Review.Content = $Next
    $Ui.Steps.ScrollToTop()
    if ($Ui.Body.IsVisible -and [Windows.SystemParameters]::ClientAreaAnimation) {
        $Ui.Body.FindResource('PageIn').Begin($Ui.Body)
    }
}

function Show-SetupWelcome($Ui, [string]$Mode, [string]$Previous) {
    Set-SetupPage $Ui Welcome 1 'Welcome' 'Welcome to Glass' 'Make your Windows taskbar your own. Choose what starts with Windows, then connect Spotify, Discord and Gmail if you like.' 'Get started'
    if ($Mode -eq 'Update') {
        $Ui.Overview.Text = "Glass $Previous is already installed"
        $Ui.WelcomeNote.Text = 'You can go through the full setup again. The update keeps your settings and saves a backup. No PC restart is needed.'
    } else {
        $Ui.Overview.Text = 'For your Windows account'
        $Ui.WelcomeNote.Text = 'Glass replaces the taskbar only while it runs. Exit Glass to return to the Windows taskbar. Setup can also create a Windows restore point for you.'
    }
}

function Show-SetupPlan($Ui, [string]$Mode, [string]$Version, [string]$Previous, [bool]$CloseEnabled = $false,
                        [string]$Startup = 'Unknown') {
    $Ui.Version.Text = "v$Version   /   Windows 11 x64"
    $Ui.Manual.Visibility = $Ui.Locate.Visibility = $Ui.Restore.Visibility = $Ui.Protection.Visibility = 'Collapsed'
    $Ui.Caption.Visibility = 'Visible'
    $Ui.Details.Margin = [Windows.Thickness]::new(0,4,0,0)
    $supported = [version]$Version -ge [version]'0.1.27.0'
    $installing = $Mode -in 'Install','Update'
    $fresh = $Mode -eq 'Install'
    $offer = ($fresh -and [version]$Version -ge [version]'0.1.33.0') -or
        ($Mode -eq 'Update' -and [version]$Version -ge [version]'0.1.35.0')
    $Ui.Startup.Visibility = $Ui.SignIn.Visibility = if ($offer) { 'Visible' } else { 'Collapsed' }
    $Ui.SignIn.IsEnabled = $offer -and ($fresh -or $Startup -in 'On','Off')
    $Ui.SignIn.IsChecked = $offer -and ($fresh -or $Startup -in 'On','PolicyOn')
    $Ui.StartupNote.Text = if ($fresh) {
        'Turn this off if you prefer to open Glass from Start.'
    } else {
        switch ($Startup) {
            'On' { 'Currently on. Clear this to start Glass manually.' }
            'Off' { 'Currently off. Select this to start Glass automatically.' }
            'Blocked' { 'Disabled in Windows. To allow startup again, use Windows Settings > Apps > Startup.' }
            'PolicyOn' { 'Your organisation requires Glass to start when you sign in.' }
            'PolicyOff' { 'Your organisation has disabled automatic startup.' }
            default { 'Windows did not report your preference. Setup will keep it unchanged. Check Settings > Apps > Startup in Windows.' }
        }
    }
    $Ui.AdminClose.IsChecked = $Mode -eq 'Update' -and $supported -and $CloseEnabled
    $Ui.CloseOption.Visibility = if ($installing -and $supported) { 'Visible' } else { 'Collapsed' }
    $Ui.Manage.Visibility = if (!$installing -and $supported) { 'Visible' } else { 'Collapsed' }
    $Ui.Reconnect.Visibility = if ($Mode -eq 'Remove' -and [version]$Version -ge [version]'0.1.35.0') { 'Visible' } else { 'Collapsed' }
    $Ui.Permission.Visibility = if ($Mode -eq 'Permission') { 'Visible' } else { 'Collapsed' }
    $Ui.RemoveCodex.IsChecked = $false
    $Ui.CustomHelper.IsExpanded = $false
    $Ui.HelperHash.Clear()
    $Ui.CodexOption.Visibility = if ($Mode -eq 'Remove' -and (Test-SetupCodexHelper)) { 'Visible' } else { 'Collapsed' }
    if ($installing) {
        $next = if ($fresh) { 'Review install' } else { 'Review update' }
        Set-SetupPage $Ui Options 2 'Preferences' 'Set up your desktop' 'Choose how Glass starts and which permissions to request.' $next
        if ($fresh) {
            $Ui.Caption.Visibility = 'Collapsed'
            $Ui.Restore.Visibility = $Ui.Protection.Visibility = 'Visible'
            $Ui.Details.Margin = [Windows.Thickness]::new(32,4,0,0)
            Update-SetupProtection $Ui
        } else {
            $Ui.Caption.Text = 'Automatic backup'
            $Ui.Details.Text = 'Setup saves your current version and preferences before updating.'
            if ($CloseEnabled) { $Ui.Details.Text += ' Windows will ask to remove the old close helper.' }
        }
    } elseif ($Mode -eq 'Remove') {
        Set-SetupPage $Ui Options 0 'Installed' 'Manage Glass' 'Set up your accounts or uninstall Glass for this Windows account. To disconnect an account first, open Settings > Accounts in Glass.' 'Review uninstall'
        $Ui.Manage.Content = 'Administrator window closing'
        $Ui.Caption.Text = 'If you uninstall'
        $Ui.Details.Text = 'Setup restores the Windows taskbar. Backups, saved installers, certificate trust and provider permissions stay in place.'
        if ($CloseEnabled) { $Ui.Details.Text += ' Windows will ask to remove the close helper.' }
    } else {
        if ($Mode -ne 'Permission' -or !$supported) { throw 'This version cannot change administrator close permission.' }
        Set-SetupPage $Ui Options 0 'Permissions' 'Manage close permission' 'Change how thumbnail close buttons handle administrator windows. Glass can keep running.' 'Review permission'
        $Ui.Caption.Text = 'Only for your Windows account'
        $Ui.Details.Text = 'Enable lets Glass ask a signed helper to close administrator windows without prompting each time. Disable removes the helper task. Apps can still ask you to save.'
        $Ui.EnableClose.IsChecked = $Ui.DisableClose.IsChecked = $false
        $Ui.Manage.Content = 'Back to options'
    }
}

function Update-SetupProtection($Ui) {
    $Ui.Manual.Visibility = if ($Ui.Restore.IsChecked) { 'Visible' } else { 'Collapsed' }
    $Ui.Details.Text = if (!$Ui.Restore.IsChecked) {
        'Setup will skip System Restore. Glass will still save its own recovery files.'
    } elseif (Test-SetupRestorePolicy) {
        'Windows policy disables System Restore. Clear this option to install without a restore point.'
    } elseif ($Ui.Manual.IsChecked) {
        'Windows will ask to verify your existing point instead of creating a new one.'
    } else {
        'Setup will ask Windows to create one before installing Glass.'
    }
}

function Show-SetupCheckpoint([string]$Reason, [bool]$AfterReview) {
    $state.Step = 'Checkpoint'
    $state.AfterReview = $AfterReview
    $state.Commit = $false
    Set-SetupBusy $false ''
    $intro = switch ($Reason) {
        'Cancelled' { 'Windows approval was cancelled.' }
        'Disabled' { 'Windows reports that System Restore is disabled or its service is unavailable.' }
        'Throttled' { 'Windows recently created a restore point and is limiting automatic requests.' }
        'Manual' { 'Setup could not verify a restore point created in System Protection within the last hour.' }
        default { 'Windows could not create or verify a restore point.' }
    }
    $number = if ($AfterReview) { 3 } else { 2 }
    Set-SetupPage $ui Checkpoint $number 'Recovery' 'Restore point unavailable' "$intro Setup paused before installing Glass." 'Try again'
    $ui.RetryNote.Text = if ($Reason -eq 'Disabled') {
        'If you want protection, open System Protection, select your Windows drive and choose Configure. Turn protection on, apply the change and try again.'
    } else {
        'To create one yourself, open System Protection, select your Windows drive and choose Create. Tick the box below to use it.'
    }
    $ui.RetryManual.IsChecked = $ui.Manual.IsChecked
}

function Show-SetupBackup($Ui, [string]$Previous) {
    $Ui.Review.IsEnabled = $false
    $Ui.Caption.Text = 'Backup unavailable'
    $Ui.Details.Text = "Setup could not verify a backup of Glass $Previous. Your installation is unchanged."
    if ([version]$Previous -ge [version]'0.1.26.0') {
        $Ui.Locate.Visibility = 'Visible'
        $Ui.Status.Text = "Select the original Glass $Previous installer to verify it without opening it."
    } else {
        $Ui.Status.Text = "Extract the complete upgrade for Glass $Previous, including its Recovery folder, and try again."
    }
}

function Get-SetupConfirmation($Ui, $Options) {
    $gap = [Environment]::NewLine + [Environment]::NewLine
    if ($Options.Action -in 'EnableClose','DisableClose') {
        $change = if ($Options.Action -eq 'EnableClose') { 'Enable' } else { 'Disable' }
        return "$change administrator close permission for this Windows account?" + $gap + $Ui.Details.Text
    }
    if ($Options.Action -eq 'Remove') {
        $summary = 'Remove Glass from this Windows account?' + $gap
        $summary += if ($Options.ContainsKey('RemoveCodex')) {
            'Also remove the verified Glass helper and its three Codex hooks. Keep Codex and your chats.'
        } else { 'Keep any Codex hooks and their helper.' }
        $summary += $gap + $Ui.Details.Text
        if ($Options.ContainsKey('CloseForRemoval')) {
            $summary += $gap + 'Setup will close Glass and check the Windows taskbars before uninstalling. Running timers will stop.'
        }
        return $summary
    }
    $lines = @(
        if ($Options.ContainsKey('EnableSignIn')) { 'Start Glass when I sign in. Setup will request this from Windows.' }
        elseif ($Options.ContainsKey('DisableSignIn')) { 'Turn off automatic startup. You can open Glass from Start.' }
        elseif (!$Options.ContainsKey('PreviousRelease')) { 'Startup is off. You can open Glass from Start.' }
        elseif ($Ui.SignIn.IsEnabled) {
            if ($Ui.SignIn.IsChecked) { 'Keep automatic startup on.' } else { 'Keep automatic startup off.' }
        } else { 'Keep your Windows startup preference unchanged.' }
        if ($Options.ContainsKey('EnableAdminClose')) {
            'Request a signed helper task to close administrator windows. You can decline this separate Windows approval and keep Glass installed.'
        } else { 'The close button will use standard Windows permissions.' }
        if ($Options.ContainsKey('SkipRestorePoint')) { 'Install without a Windows restore point. Glass will save its own recovery files.' }
        elseif ($Options.ContainsKey('ManualPointRecord')) { 'Use the restore point you created in the last hour. Windows will ask for permission to verify it.' }
        elseif (!$Options.ContainsKey('PreviousRelease')) { 'Ask Windows to create a restore point before installing. If it cannot, you can try again or continue without one.' }
        else { $Ui.Details.Text }
        if ($Options.ContainsKey('Restart')) { 'Only Glass will restart. Running timers will reset. Other apps stay open.' }
    )
    $lines -join $gap
}

function Show-SetupReview($Ui, $Options, [string]$Previous, [string]$Version) {
    $text = Get-SetupConfirmation $Ui $Options
    if ($Options.ContainsKey('PreviousRelease')) {
        Set-SetupPage $Ui Summary 3 'Review' 'Ready to update' "Update Glass $Previous to $Version for this account. Your settings are preserved." 'Update Glass'
    } else {
        Set-SetupPage $Ui Summary 3 'Review' 'Ready to install' "Install Glass $Version for this Windows account. No PC restart is needed." 'Install Glass'
    }
    $Ui.SummaryText.Text = $text
    $Ui.Status.Text = 'Next, choose which accounts to connect and when to launch Glass.'
}

function Show-SetupConnections($Ui, [string]$Notice) {
    Set-SetupPage $Ui Connections 4 'Accounts' 'Your apps' 'Choose a service to review access in Glass, or select Continue to skip accounts for now.' 'Continue'
    $Ui.Status.Text = $Notice
}

function Show-SetupGmail($Ui) {
    Set-SetupPage $Ui GmailSetup 4 'Accounts' 'Set up Gmail' 'See your unread count or turn on alerts for individual new messages.' 'Open Glass'
}

function Show-SetupFinish($Ui, $State) {
    Set-SetupPage $Ui Finish 5 'Finish' 'Glass is ready' 'You can manage connected apps later in Glass Settings > Accounts.' 'Finish'
    $Ui.Launch.IsEnabled = !$State.Running
    if ($State.Running) { $Ui.Launch.IsChecked = $true }
    $Ui.LaunchNote.Text = if ($State.Running) { 'Glass is already running. Finish closes Setup and keeps Glass open.' }
        else { 'Show the Glass taskbar now. Clear this to keep using the Windows taskbar.' }
    $Ui.Status.Text = $State.Notice
    if ($Ui.Receipt.Text) { $Ui.RecoveryDetails.Visibility = 'Visible' }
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

function Confirm-SetupPlan {
    $summary = Get-SetupConfirmation $ui $state.Arguments
    [Windows.MessageBox]::Show($window,$summary,'Confirm Glass Setup','YesNo','Question','No') -eq 'Yes'
}

function Set-SetupBusy([bool]$Busy, [string]$Text) {
    $ui.Progress.IsIndeterminate = $Busy
    $ui.Progress.Visibility = if ($Busy) { 'Visible' } else { 'Collapsed' }
    foreach ($key in 'Review','Cancel','Options','Checkpoint','Connections','GmailSetup','Finish','Back') { $ui[$key].IsEnabled = !$Busy }
    $ui.Status.Text = $Text
    if ($Text) { $ui.Steps.ScrollToBottom() }
    if ($Busy) { $timer.Start() } else { $timer.Stop() }
}

function Test-SetupRunning($Package) {
    if (!$Package) { return $false }
    $exe = Join-Path $Package.InstallLocation 'glass.exe'
    [bool](Get-Process -Name glass -ErrorAction SilentlyContinue | Where-Object Path -eq $exe)
}

function Get-SetupHandoff($ControllerAst) {
    # Only import function definitions from the locked, signed controller.
    $names = 'Get-GlassRegistration','Assert-GlassRegistration','Assert-GlassClosed','Initialize-GlassDesktop',
        'Get-GlassPair','Get-GlassReadyDesktop','Start-GlassDesktop','Send-GlassSetupPage','Open-GlassAfterSetup'
    $definitions = @($ControllerAst.EndBlock.Statements | Where-Object {
        $_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -in $names
    })
    if ($definitions.Count -ne $names.Count -or (Compare-Object $names $definitions.Name)) {
        throw 'The signed installer is missing a launch component.'
    }
    @('param($Record, [int]$Target)', '$ErrorActionPreference = "Stop"', 'Set-StrictMode -Version Latest',
        ($definitions.Extent.Text -join [Environment]::NewLine), 'Open-GlassAfterSetup $Record $Target') -join [Environment]::NewLine
}

function Start-SetupHandoff([int]$Target) {
    if (!$state.Installed -or $Target -notin 0,1,2,3,4,5 -or $state.Job) { throw 'Finish installation before opening Glass.' }
    $job = [PowerShell]::Create()
    try {
        [void]$job.AddScript($state.Handoff).AddArgument($release).AddArgument($Target)
        $state.Pending = $job.BeginInvoke()
        $state.Job = $job
        $state.Opening = $true
    } catch {
        $job.Dispose()
        throw
    }
    Set-SetupBusy $true 'Opening Glass and checking the taskbar on each display...'
}

function Get-SetupGuidePages([int]$Page, [string]$Profile) {
    # These examples are part of the signed Setup script. They never read account data.
    if ($Page -in 2,3 -and $Profile[$Page - 2] -eq '-') {
        $service = if ($Page -eq 2) { 'Spotify' } else { 'Discord' }
        $redirect = if ($Page -eq 2) { 'http://127.0.0.1:43817/callback' } else { 'http://127.0.0.1/callback' }
        @{
            Title="Use your $service registration"
            Text="This development build requires your own $service app. Save this redirect in its developer dashboard, then enter the public ID under Accounts in Glass."
            Context="$service  /  Developer dashboard"; Label='Redirect URI'; Address=$redirect
            Hint='Never open the redirect yourself or enter a secret. Skip this service if you do not have a registration.'
        }
    }
    if ($Page -eq 4 -and $Profile[2] -eq 'G') {
        @{
            Title='Choose your Gmail permission'
            Text='Enable Gmail in Glass. Choose an unread count or turn on New email alerts to identify individual arrivals.'
            Context='Glass  /  Accounts  /  Gmail'; Label='Enable Gmail'; Toggle=$true
            Hint='Choose which display shows the Gmail pill. You can turn it off at any time.'
        }
        @{
            Title='Review access with Google'
            Text='Select Connect. Check your account, app name and permission before approving. Alerts require access to message metadata.'
            Context='Glass  /  Accounts  /  Gmail'; Label='Gmail'; Action='Connect'
            Hint='Return to Glass to check the count. Alerts start with the next new arrival after the first inbox check.'
        }
        return
    }
    switch ($Page) {
        2 {
            @{
                Title='Open your Spotify library'
                Text='Open Spotify in Glass and choose Connect to review playlist access in your browser.'
                Context='Glass  /  Accounts  /  Spotify'; Label='Spotify playlists'; Action='Connect'
                Hint='Spotify opens in your browser. Keep Glass running while you sign in.'
            }
            @{
                Title='Review playlist access'
                Text='Check the address is accounts.spotify.com and verify the account and app name. Choose Agree only if you want to share your private and collaborative playlists.'
                Context='Spotify  /  Account access'; Label='Read your playlists'; Action='Agree'
                Hint='This permission allows browsing. Glass cannot edit your playlists with it. Return to Glass after signing in.'
            }
            @{
                Title='Choose what to play'
                Text='Open Now Playing, select Spotify, then search for a playlist. Open it to find a song or play the whole list.'
                Context='Glass  /  Now Playing  /  Spotify'; Label='Playlists'; Action='Search'
                Hint='Playback control needs separate approval, Spotify Premium and an active device. You can browse without enabling playback.'
            }
        }
        3 {
            @{
                Title='Open Discord desktop'
                Text='Sign in to Discord on this PC. Open Discord in Glass and choose Connect to review access in the desktop app.'
                Context='Glass  /  Accounts  /  Discord'; Label='Discord desktop'; Action='Connect'
                Hint='Keep the desktop app open. A browser tab alone cannot supply voice activity.'
            }
            @{
                Title='Check the request in Discord'
                Text='Check the account and app name in Discord. Review the identity and desktop control permissions. Choose Authorize only if you agree.'
                Context='Discord desktop  /  Permissions'; Label='Desktop control'; Action='Authorize'
                Hint='This gives broad control of Discord on this PC. Glass uses it for voice activity and controls. A prior approval can skip this step.'
            }
            @{
                Title='Check the voice pill'
                Text='Join a voice channel in Discord. Look for the channel name and speaker rings on the taskbar. Select the pill to see participants and time in voice.'
                Context='Glass  /  Voice activity'; Label='Voice channel'; Action='Participants'
                Hint='If Discord refuses access, leave it disconnected. To stop updates without leaving a call, choose Unlink under Accounts in Glass.'
            }
        }
        4 {
            @{
                Title='Choose your Gmail permission'
                Text='Use the unread count alone or switch on New email alerts for individual arrivals. Open Glass to enable Gmail and select a display when ready.'
                Context='Glass  /  Accounts  /  Gmail'; Label='Enable Gmail'; Toggle=$true
                Hint='If Glass already has a desktop client ID, skip the Google Cloud steps. Otherwise, follow the next five steps to create your own.'
            }
            @{
                Title='Enable the Gmail API'
                Text='In Google Cloud, select a project you control or create one. Search for Gmail API, check the project name and select Enable.'
                Context='Google Cloud  /  API library'; Label='Gmail API'; Action='Enable'
                Address='https://console.cloud.google.com/'
                Hint='Manage means the API is already on. Keep this project selected for the next steps.'
            }
            @{
                Title='Name your sign-in request'
                Text='Open Google Auth Platform, then Branding. Choose Get started if shown. Enter an app name and support email. For personal Gmail, choose External and supply your contact email.'
                Context='Google Auth Platform  /  Branding'; Label='App information'; Action='Get started'
                Hint='Pick a name you will recognise when Google asks for access.'
            }
            @{
                Title='Add your test account'
                Text='In Audience, find Test users. If the project is in Testing, choose Add users, enter the Gmail address you want to connect and save.'
                Context='Google Auth Platform  /  Audience'; Label='Test users'; Action='Add users'
                Hint='A personal test project can stay in Testing. Google may require you to sign in again when permission expires.'
            }
            @{
                Title='Match the scope to your choice'
                Text='In Data Access, choose Add or remove scopes. Select gmail.labels for count only or gmail.metadata for alerts under Gmail API. Apply and save just one.'
                Context='Google Auth Platform  /  Data Access'; Label='Gmail API scopes'; Action='Apply'
                Hint='Label access allows label edits. Metadata access allows message headers. Glass checks counts and message IDs without editing your mail.'
            }
            @{
                Title='Create a desktop ID'
                Text='In Clients, choose Create client. Select Desktop app, give it a name and choose Create. Copy the full Client ID ending in .apps.googleusercontent.com.'
                Context='Google Auth Platform  /  Clients'; Label='Desktop app'; Action='Create'
                Hint='Only copy the public ID. Leave the secret and credential file alone. A desktop client does not need a redirect address entered here.'
            }
            @{
                Title='Connect and check your inbox'
                Text='In Glass, paste your desktop client ID if requested and press Enter. Match New email alerts to your chosen scope. Click Connect and check the account, app and permission before approving in Google.'
                Context='Glass  /  Accounts  /  Gmail'; Label='Gmail'; Action='Connect'
                Hint='Return to Glass to check the unread count. Alerts start with the next new arrival after the first inbox check.'
            }
        }
        default { throw 'Select a service first.' }
    }
}

function Show-SetupGuideStep([int]$Index) {
    $guide = $state.Guide
    $count = $guide.Pages.Count
    if ($Index -lt 0 -or $Index -ge $count) { throw 'Unknown guide step.' }
    $guide.Index = $Index
    $step = $guide.Pages[$Index]
    $ui.GuideCount.Text = "Step $($Index + 1) of $count"
    $ui.GuideHeading.Text = $step.Title
    $ui.GuideText.Text = $step.Text
    $ui.GuideContext.Text = $step.Context
    $ui.GuideLabel.Text = $step.Label
    $ui.GuideHint.Text = $step.Hint
    $ui.GuideActionText.Text = $step['Action']
    $ui.GuideValue.Text = $step['Address']
    $ui.GuideAction.Visibility = if ($step['Action']) { 'Visible' } else { 'Collapsed' }
    $ui.GuideToggle.Visibility = if ($step['Toggle']) { 'Visible' } else { 'Collapsed' }
    $ui.GuideAddress.Visibility = if ($step['Address']) { 'Visible' } else { 'Collapsed' }
    $ui.GmailSkip.Visibility = if ($guide.Page -eq 4 -and $ui.ProviderProfile[2] -eq '-' -and $Index -eq 0) { 'Visible' } else { 'Collapsed' }
    $ui.GuideBack.Visibility = if ($Index) { 'Visible' } else { 'Collapsed' }
    $ui.GuideNext.Content = if ($Index -lt $count - 1) { 'Next' } else { 'Done' }
    for ($i = 0; $i -lt $count; $i++) {
        $ui.GuideTrack.Children[$i].Background = if ($i -le $Index) { '#FFB989' } else { '#49505A' }
    }
    $ui.GuideScroll.ScrollToTop()
    if ($ui.GuideBody.IsVisible -and [Windows.SystemParameters]::ClientAreaAnimation) {
        $ui.GuideBody.FindResource('PageIn').Begin($ui.GuideBody)
    }
    if (!$ui.GuideOverlay.IsKeyboardFocusWithin) { [void]$ui.GuideNext.Focus() }
}

function Open-SetupGuide([int]$Page) {
    $available = ($state.Step -eq 'Connections' -and $Page -in 2,3) -or ($state.Step -eq 'GmailSetup' -and $Page -eq 4)
    if ($state.Job -or !$available) { throw 'Select a service first.' }
    $service = @('Spotify','Discord','Gmail')[$Page - 2]
    $pages = @(Get-SetupGuidePages $Page $ui.ProviderProfile)
    $state.Guide = @{ Page=$Page; Pages=$pages; Index=0; ReturnFocus=$ui[$service + 'Guide'] }
    $ui.GuideLogo.ContentTemplate = $ui.GuideLogo.FindResource($service + 'Logo')
    $ui.GuideAction.Background = @('#72E69C','#B8C1FF','#A8CCFF')[$Page - 2]
    $ui.GuideService.Text = "$service guide"
    $ui.GuideTrack.Children.Clear()
    foreach ($step in $pages) {
        $segment = [Windows.Controls.Border]::new()
        $segment.Margin = [Windows.Thickness]::new(2,0,2,0)
        $segment.CornerRadius = [Windows.CornerRadius]::new(2)
        [void]$ui.GuideTrack.Children.Add($segment)
    }
    $ui.Steps.IsEnabled = $false
    $ui.SetupFooter.IsEnabled = $false
    $ui.GuideOverlay.Visibility = 'Visible'
    Show-SetupGuideStep 0
}

function Close-SetupGuide {
    $ui.GuideOverlay.Visibility = 'Collapsed'
    $ui.Steps.IsEnabled = $true
    $ui.SetupFooter.IsEnabled = $true
    if ($state['Guide']) { [void]$state.Guide.ReturnFocus.Focus() }
    $state.Guide = $null
}

function Move-SetupGuide([int]$Direction) {
    $guide = $state.Guide
    $next = $guide.Index + $Direction
    if ($next -ge 0 -and $next -lt $guide.Pages.Count) { Show-SetupGuideStep $next }
    else { Close-SetupGuide }
}

function Get-SetupNotice($Arguments, $Messages, [string]$Startup) {
    $lines = @(
        if ($Arguments.ContainsKey('EnableSignIn') -or $Arguments.ContainsKey('DisableSignIn')) {
            $notice = $Messages | Where-Object { $_ -like 'Sign-in startup *' } | Select-Object -Last 1
            if ($notice) { $notice }
            else { 'Sign-in startup could not be confirmed. Check Settings > Apps > Startup > Glass in Windows.' }
        } elseif (!$Arguments.ContainsKey('PreviousRelease')) { 'Startup is off. You can open Glass from Start.' }
        elseif ($Startup -eq 'On') { 'Automatic startup is on.' }
        elseif ($Startup -eq 'Off') { 'Automatic startup is off.' }
        else { 'Your Windows startup preference is unchanged.' }
        if ($Arguments.ContainsKey('EnableAdminClose')) {
            $notice = $Messages | Where-Object { $_ -like 'Administrator close *' } | Select-Object -Last 1
            if ($notice) { $notice } else { 'Administrator close permission could not be verified.' }
        }
    )
    $lines -join [Environment]::NewLine
}

function Show-SetupOptions {
    $state.Commit = $false
    $chosen = $ui.SignIn.IsChecked, $ui.AdminClose.IsChecked
    Show-SetupPlan $ui $state.Page $release.Version $previous $enabled $state.Startup
    if ($state.Configured -and $state.Page -in 'Install','Update') {
        $ui.SignIn.IsChecked = $chosen[0]
        $ui.AdminClose.IsChecked = $chosen[1]
    }
    $state.Configured = $true
    $state.Step = 'Options'
    if ($state.Page -eq 'Update' -and !$state.Previous) { Show-SetupBackup $ui $previous }
}

function Show-SetupAccounts {
    $state.Step = 'Connections'
    $ui.RecoveryDetails.Visibility = 'Collapsed'
    Show-SetupConnections $ui $state.Notice
}

function Complete-SetupStep {
    if (!$state.Pending.IsCompleted) { return }
    $timer.Stop()
    $job = $state.Job
    try {
        [void]$job.EndInvoke($state.Pending)
        if ($job.HadErrors) { throw $job.Streams.Error[0] }
        $messages = @($job.Streams.Information | ForEach-Object { $_.MessageData.ToString() })
    } catch {
        # Only the signed controller can identify a failure before registration.
        $reason = $_.Exception.GetBaseException().Data['GlassCheckpoint']
        if ($reason -in 'Disabled','Cancelled','Throttled','Manual','Unavailable' -and
            $state.Page -eq 'Install' -and $state.Commit -and !$state.Opening -and
            $state.Step -eq 'Review' -and !$state.Arguments.ContainsKey('SkipRestorePoint')) {
            Show-SetupCheckpoint $reason $true
            return
        }
        throw
    } finally {
        $job.Dispose()
        $state.Job = $null
    }
    Set-SetupBusy $false ''
    if ($state.Opening) {
        $state.Opening = $false
        $state.Running = $true
        if ($state.Step -eq 'Finish') { $window.Close(); return }
        Show-SetupAccounts
        $ui.Status.Text = 'Continue in Glass to check your connection. You can set up another app here or continue to Finish.'
        return
    }
    if (!$state.Commit) {
        if ($state.Arguments.Action -eq 'Install') {
            $retry = $state.Step -eq 'Checkpoint' -and $state.AfterReview
            $state.Step = 'Review'
            Show-SetupReview $ui $state.Arguments $previous $release.Version
            if ($retry) { Start-SetupInstall }
            return
        }
        if (!(Confirm-SetupPlan)) {
            Set-SetupBusy $false 'Cancelled. No changes were made.'
            return
        }
        Start-SetupCheck $state $true
        Set-SetupBusy $true 'Applying your changes...'
        return
    }
    if ($state.Arguments.Action -in 'EnableClose','DisableClose') {
        $message = $messages | Where-Object { $_ -like 'Administrator close *' } | Select-Object -Last 1
        if (!$message) { throw 'The permission change could not be verified.' }
        $ui.Status.Text = $message
        return
    }
    $receipt = Get-SetupReceipt $messages $recovery $state.Arguments.Action
    $ui.Receipt.Text = $recovery + [Environment]::NewLine + $receipt
    if ($state.Arguments.Action -eq 'Remove') {
        $state.Step = 'Complete'
        $result = if ($state.Arguments.ContainsKey('RemoveCodex')) {
            'The Glass helper and its Codex hooks were removed.'
        } else { 'Any Codex hooks and their helper were kept.' }
        Set-SetupPage $ui Complete 0 'Uninstall' 'Glass was removed' "$result Recovery data, installers, certificate trust and provider permissions remain." ''
        $ui.RecoveryDetails.Visibility = 'Visible'
        return
    }
    $state.Installed = $true
    $state.Notice = Get-SetupNotice $state.Arguments $messages $state.Startup
    $state.Running = $state.Arguments.ContainsKey('Restart')
    Show-SetupAccounts
}

function Show-SetupFailure([string]$Message) {
    if ($state.Opening) {
        $state.Opening = $false
        $Message = 'Glass is installed. Setup could not confirm the requested screen. ' + $Message +
            ' You can retry, or open Glass from Start and use Settings > Accounts.'
        $ui.Launch.IsEnabled = $true
    } elseif ($state.Step -eq 'Checkpoint' -or
              ($state.Commit -and $state.Step -in 'Options','Review' -and $state.Page -ne 'Permission')) {
        $state.Step = 'Stopped'
        Set-SetupPage $ui Complete 0 'Setup' 'Setup stopped' 'Check Windows Settings > Apps > Installed apps before retrying. Keep your recovery files.' ''
        $ui.Cancel.Content = 'Close'
    }
    Set-SetupBusy $false $Message
}

function Start-SetupReview {
    $selection = Get-SetupSelection $state.Page $ui
    $running = $state.Page -ne 'Permission' -and (Test-SetupRunning $installed)
    $skip = $selection -eq 'Install' -and !$ui.Restore.IsChecked
    $manual = 0
    if ($selection -eq 'Install' -and !$skip -and $ui.Manual.IsChecked) {
        $manual = Get-ManualCheckpoint
        if (!$manual) {
            Show-SetupCheckpoint 'Manual' ($state.Step -eq 'Checkpoint' -and $state.AfterReview)
            return
        }
    }
    $codexHash = Get-SetupCodexHash $ui $selection
    $state.Arguments = Get-SetupArguments $selection $ReleaseHash $state.Previous $running $manual $ui.AdminClose.IsChecked $ui.SignIn.IsChecked $state.Startup $skip $codexHash
    Start-SetupCheck $state $false
    Set-SetupBusy $true 'Checking the signed files and your current installation...'
}

function Start-SetupInstall {
    # The inline summary is the confirmation. No writes before this explicit action.
    $state.Kit = Save-SetupKit $PSScriptRoot $cache $ReleaseHash $Signer
    Start-SetupCheck $state $true
    Set-SetupBusy $true 'Saving recovery information and installing Glass. Keep Setup open until verification finishes.'
}

function Invoke-SetupNext {
    if ($state.Job) { return }
    switch ($state.Step) {
        'Welcome' { Show-SetupOptions }
        'Options' { Start-SetupReview }
        'Review' { Start-SetupInstall }
        'Checkpoint' {
            $ui.Manual.IsChecked = $ui.RetryManual.IsChecked
            Start-SetupReview
        }
        'Connections' {
            $state.Step = 'Finish'
            $state.Running = Test-SetupRunning (Get-AppxPackage -Name 'Glass.Desktop')
            Show-SetupFinish $ui $state
        }
        'GmailSetup' { Start-SetupHandoff 4 }
        'Finish' {
            if (!$ui.Launch.IsChecked) { $window.Close(); return }
            # A normal finish skips only the untouched automatic first-use account panel.
            $target = if ($state.Running) { 0 } else { 5 }
            Start-SetupHandoff $target
        }
    }
}

function Invoke-SetupBack {
    if ($state.Job) { return }
    switch ($state.Step) {
        'Options' {
            if ($state.Page -notin 'Install','Update') { return }
            $state.Step = 'Welcome'
            Show-SetupWelcome $ui $mode $previous
        }
        'Review' { Show-SetupOptions }
        'Checkpoint' { Show-SetupOptions }
        'GmailSetup' { Show-SetupAccounts }
        'Finish' { Show-SetupAccounts }
    }
}

function Connect-SetupControls {
    foreach ($choice in $ui.Restore,$ui.Manual) {
        $choice.Add_Checked({ Update-SetupProtection $ui })
        $choice.Add_Unchecked({ Update-SetupProtection $ui })
    }
    foreach ($button in $ui.Protection,$ui.RetryProtection) {
        $button.Add_Click({
            try { Open-SystemProtection }
            catch {
                $ui.Status.Text = 'To check protection manually, open Start and search for Create a restore point.'
                $ui.Steps.ScrollToBottom()
            }
        })
    }
    $ui.SkipPoint.Add_Click({
        if ($state.Job -or $state.Step -ne 'Checkpoint') { return }
        $ui.Restore.IsChecked = $false
        try { Start-SetupReview }
        catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
    })
    $timer.Add_Tick({
        try { Complete-SetupStep }
        catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
    })
    $ui.Manage.Add_Click({
        $state.Page = if ($state.Page -eq 'Remove') { 'Permission' } else { 'Remove' }
        Show-SetupOptions
    })
    $ui.Reconnect.Add_Click({ Show-SetupAccounts })
    $ui.Locate.Add_Click({
        $file = [Microsoft.Win32.OpenFileDialog]::new()
        $file.Title = "Locate Glass $previous"
        $file.Filter = 'Glass installer|GlassSetup.exe'
        if (!$file.ShowDialog($window)) { return }
        try {
            $old = Get-SetupRecoveryFolder ([IO.Path]::GetDirectoryName($file.FileName)) $installed $Signer
            if (!$old) { throw 'Missing signed installer.' }
            $state.Previous = $old
            Show-SetupOptions
        } catch {
            $ui.Status.Text = "This installer could not be verified. Choose the complete, original Glass $previous installer."
            $ui.Steps.ScrollToBottom()
        }
    })
    $ui.Connections.Add_SizeChanged({
        param($sender,$eventArgs)
        if (!$eventArgs.WidthChanged) { return }
        $dock = if ($eventArgs.NewSize.Width -lt 430) { 'Bottom' } else { 'Right' }
        foreach ($actions in $ui.SpotifyActions,$ui.DiscordActions,$ui.GmailActions) {
            [Windows.Controls.DockPanel]::SetDock($actions, $dock)
            $actions.Margin = if ($dock -eq 'Bottom') { [Windows.Thickness]::new(0,10,0,0) } else { [Windows.Thickness]::new(0) }
        }
    })
    $ui.Spotify.Add_Click({
        try { Start-SetupHandoff 2 }
        catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
    })
    $ui.Discord.Add_Click({
        try { Start-SetupHandoff 3 }
        catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
    })
    $ui.Gmail.Add_Click({
        $state.Step = 'GmailSetup'
        Show-SetupGmail $ui
    })
    foreach ($button in $ui.SpotifyGuide,$ui.DiscordGuide,$ui.GmailGuide) {
        $button.Add_Click({
            param($sender,$eventArgs)
            try { Open-SetupGuide ([int]$sender.Tag) }
            catch {
                Close-SetupGuide
                $ui.Status.Text = 'The illustrated guide could not open. You can also find it in Glass Settings under Accounts.'
                $ui.Steps.ScrollToBottom()
            }
        })
    }
    $ui.GuideClose.Add_Click({ Close-SetupGuide })
    $ui.GuideOverlay.Add_PreviewKeyDown({
        param($sender,$eventArgs)
        if ($eventArgs.Key -eq 'Escape') {
            $eventArgs.Handled = $true
            Close-SetupGuide
        }
    })
    $ui.GmailSkip.Add_Click({ Show-SetupGuideStep ($state.Guide.Pages.Count - 1) })
    $ui.GuideBack.Add_Click({ Move-SetupGuide -1 })
    $ui.GuideNext.Add_Click({ Move-SetupGuide 1 })
    $ui.Back.Add_Click({ Invoke-SetupBack })
    $ui.Review.Add_Click({
        try { Invoke-SetupNext }
        catch { Show-SetupFailure $_.Exception.GetBaseException().Message }
    })
}

Add-Type -AssemblyName PresentationFramework
Add-Type -AssemblyName System.IO.Compression.FileSystem
$locks = [Collections.Generic.List[IDisposable]]::new()
$state = @{
    Job=$null; Previous=$null; Kit=$null; Opening=$false; Commit=$false; Notice=''
    Configured=$false; Running=$false; Controller=(Join-Path $PSScriptRoot 'Manage-Glass.ps1')
}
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
            $item.Name -in 'Assert-GlassPath','Assert-GlassRegistration','Assert-GlassCloseTask','Get-GlassCloseTask',
                           'Read-GlassRelease','Open-GlassInput','Assert-GlassStartup','Assert-GlassHelper','Assert-GlassUpgrade') {
            . ([scriptblock]::Create($item.Extent.Text))
        }
    }
    $installed = Get-AppxPackage -Name 'Glass.Desktop'
    $mode = Get-SetupMode $release $installed
    $state.Page = $mode
    $previous = if ($installed) { $installed.Version }
    $state.Handoff = Get-SetupHandoff $ast
    $state.Startup = Get-SetupStartup $installed
    $state.Installed = $mode -eq 'Remove'
    $enabled = $mode -in 'Update','Remove' -and (Test-SetupCloseEnabled $installed)
    $content = New-SetupContent
    $ui = Get-SetupControls $content $release
    $window = [Windows.Window]::new()
    $window.Title = 'Glass Setup'
    $logo = [Windows.Media.Geometry]::Parse('M25.2,6.8 A13,13 0 1 0 29,16 H17')
    $ink = [Windows.Media.Pen]::new([Windows.Media.Brushes]::SandyBrown, 3.2)
    $window.Icon = [Windows.Media.DrawingImage]::new([Windows.Media.GeometryDrawing]::new($null,$ink,$logo))
    $window.Width = [Math]::Min(696, [Windows.SystemParameters]::WorkArea.Width)
    $window.Height = [Math]::Min(788, [Windows.SystemParameters]::WorkArea.Height)
    $window.ResizeMode = 'CanMinimize'
    $window.WindowStartupLocation = 'CenterScreen'
    $window.Background = $content.Background
    $window.Content = $content
    $timer = [Windows.Threading.DispatcherTimer]::new()
    $timer.Interval = [TimeSpan]::FromMilliseconds(140)
    $window.Add_Closing({ param($sender,$eventArgs) $eventArgs.Cancel = $null -ne $state.Job -or $timer.IsEnabled })
    if ($mode -eq 'Update') {
        try { $state.Previous = Resolve-SetupRecovery $PSScriptRoot $cache $installed $release }
        catch { Write-Verbose "Recovery check failed. $($_.Exception.Message)" }
    }
    if ($state.Installed) { Show-SetupOptions }
    else {
        $ui.Version.Text = "v$($release.Version)   /   Windows 11 x64"
        $state.Step = 'Welcome'
        Show-SetupWelcome $ui $mode $previous
    }
    Connect-SetupControls
    [void]$window.ShowDialog()
} catch {
    [void][Windows.MessageBox]::Show($_.Exception.GetBaseException().Message,'Glass Setup','OK','Warning')
} finally {
    foreach ($stream in $locks) { $stream.Dispose() }
}
