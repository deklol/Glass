#Requires -Version 5.1
#Requires -PSEdition Desktop
[CmdletBinding(SupportsShouldProcess, ConfirmImpact='High')]
param(
    [Parameter(Mandatory)][ValidateSet('Inspect','Verify','Install','Remove','Rollback','EnableClose','DisableClose')][string]$Action,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ReleaseHash,
    [string]$PreviousRelease,
    [switch]$Restart,
    [switch]$CloseForRemoval,
    [switch]$InAppUpdate,
    [switch]$WhenIdle,
    [switch]$EnableAdminClose,
    [switch]$EnableSignIn,
    [switch]$DisableSignIn,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$PreviousHash,
    [string]$TrialSettings,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$TrialSettingsHash,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$TrialPhotosHash,
    [switch]$RemoveCodex,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$CodexHash,
    [guid]$Snapshot,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$SnapshotHash,
    [switch]$VerifyPoint,
    [switch]$SkipRestorePoint,
    [ValidateRange(1,9223372036854775807)][long]$ManualPointRecord
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$local = [Environment]::GetFolderPath('LocalApplicationData')
$recovery = Join-Path $local 'Glass.Recovery'
$user = [Security.Principal.WindowsIdentity]::GetCurrent()
$streams = [Collections.Generic.List[IDisposable]]::new()

function Assert-GlassPath([string]$Path) {
    if ($Path -notmatch '^[a-z]:\\' -or $Path.Substring(2).Contains(':') -or
        [IO.Path]::GetFullPath($Path) -ne $Path -or [Management.Automation.WildcardPattern]::ContainsWildcardCharacters($Path) -or
        [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Path)).DriveType -ne 'Fixed') {
        throw "Use a fully qualified local path on a fixed drive without wildcards: $Path"
    }
    for ($item = $Path; $item; $item = [IO.Path]::GetDirectoryName($item)) {
        if ((Test-Path -LiteralPath $item) -and
            ((Get-Item -LiteralPath $item -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing a linked path: $item"
        }
    }
}

# The optional helper was registered by tools/Set-GlassCodexHook.ps1 in
# PowerShell 7. Reconstruct its exact three entries without parsing away
# duplicate keys, unrelated hooks or extra fields in Windows PowerShell 5.
function Get-GlassHookText([string]$Executable) {
    $command = $Executable.Replace('\','\\')
    $entries = foreach ($event in 'UserPromptSubmit','Stop','Interrupt') {
        @"
    "$event": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "$command",
            "async": true,
            "timeout": 2
          }
        ]
      }
    ]
"@
    }
    $newline = [Environment]::NewLine
    (@('{','  "hooks": {',($entries -join ",$newline"),'  }','}') -join $newline) -replace '\r?\n',$newline
}

function Assert-GlassHook([string]$Path, [string]$Executable) {
    Assert-GlassPath $Path
    $expected = Get-GlassHookText $Executable
    if ((Get-Item -LiteralPath $Path).Length -ne $expected.Length -or
        -not [string]::Equals([IO.File]::ReadAllText($Path), $expected, [StringComparison]::Ordinal)) {
        throw 'The Codex hooks changed. Preserve the entire file for manual review.'
    }
}

function Get-GlassCodex([string]$HomeFolder, [string]$Hash) {
    if (-not $HomeFolder) { throw 'Set CODEX_HOME to the original hook location.' }
    Assert-GlassPath $HomeFolder
    $folder = Join-Path $local 'Programs\Glass-Codex'
    $exe = Join-Path $folder 'glass-codex.exe'
    $hooks = Join-Path $HomeFolder 'hooks.json'
    foreach ($path in $exe, $hooks) { Assert-GlassPath $path }
    if (-not (Test-Path -LiteralPath $exe) -and -not (Test-Path -LiteralPath $hooks)) { return }
    foreach ($path in $exe, $hooks) {
        $entry = Get-Item -LiteralPath $path -Force
        $owner = (Get-Acl -LiteralPath $path).GetOwner([Security.Principal.SecurityIdentifier])
        if ($entry.PSIsContainer -or $entry.Attributes -band [IO.FileAttributes]::ReadOnly -or
            $owner.Value -ne $user.User.Value) { throw "Expected a writable file owned by this user: $path" }
    }
    if ($exe -notmatch '^[A-Za-z]:\\[a-zA-Z0-9_.\\-]+$' -or
        (Get-Item -LiteralPath $exe).Length -gt 64MB -or (Get-FileHash -LiteralPath $exe).Hash -ne $Hash) {
        throw 'The Codex helper differs from the approved build.'
    }
    Assert-GlassHook $hooks $exe
    [pscustomobject]@{ Folder = $folder; Executable = $exe; Hooks = $hooks }
}

function Remove-GlassCodex([string]$HomeFolder, [string]$Hash) {
    # Repeat all checks after operator confirmation and package removal.
    $helper = Get-GlassCodex $HomeFolder $Hash
    if (-not $helper) { return }
    # A same-directory rename preserves the private ACL for rollback.
    $registration = Join-Path $HomeFolder ("glass-removal-" + [guid]::NewGuid().ToString('N') + ".tmp")
    [IO.File]::Move($helper.Hooks, $registration)
    try {
        Assert-GlassHook $registration $helper.Executable
        Assert-GlassPath $helper.Executable
        if ((Get-FileHash -LiteralPath $helper.Executable).Hash -ne $Hash) { throw 'Helper changed during removal.' }
        [IO.File]::Delete($helper.Executable)
    } catch {
        # Never overwrite a registration created in the meantime.
        Assert-GlassPath $helper.Hooks
        [IO.File]::Move($registration, $helper.Hooks)
        throw
    }
    Assert-GlassHook $registration $helper.Executable
    [IO.File]::Delete($registration)
    Assert-GlassPath $helper.Folder
    if (-not (Get-ChildItem -LiteralPath $helper.Folder -Force)) {
        [IO.Directory]::Delete($helper.Folder, $false)
    }
    if ((Test-Path -LiteralPath $helper.Hooks) -or (Test-Path -LiteralPath $helper.Executable)) {
        throw 'Codex helper removal could not be confirmed.'
    }
}

# Deny writes and replacements until Windows has finished reading each verified input.
function Open-GlassInput([string]$Path, [string]$Hash, [long]$Limit, [string]$Signer) {
    Assert-GlassPath $Path
    $stream = [IO.File]::OpenRead($Path)
    $streams.Add($stream)
    if ($stream.Length -gt $Limit -or $Hash -notmatch '^[a-f0-9]{64}$' -or
        (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne $Hash) {
        throw "Content differs from the trusted record: $Path"
    }
    if ($Signer) {
        $signature = Get-AuthenticodeSignature -LiteralPath $Path
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Signer) {
            throw "Untrusted or unexpected signer: $Path"
        }
    }
}

function Assert-GlassStartup([xml]$Xml, $Release) {
    $extensions = $Xml.SelectNodes('//*[local-name()="Extension"]')
    $tasks = $Xml.SelectNodes('//*[local-name()="StartupTask"]')
    if (-not $Release.PSObject.Properties['StartupTask']) {
        if ($extensions.Count -or $tasks.Count) { throw 'Legacy releases cannot declare extensions.' }
        return
    }
    $ns = [Xml.XmlNamespaceManager]::new($Xml.NameTable)
    $ns.AddNamespace('p','http://schemas.microsoft.com/appx/manifest/foundation/windows10')
    $ns.AddNamespace('u','http://schemas.microsoft.com/appx/manifest/uap/windows10/5')
    $extension = $Xml.SelectSingleNode('/p:Package/p:Applications/p:Application/p:Extensions/u:Extension', $ns)
    if ($Release.StartupTask -cne 'GlassDesktop' -or $extensions.Count -ne 1 -or $tasks.Count -ne 1 -or
        -not $extension -or $extension.Attributes.Count -ne 3 -or $extension.SelectNodes('*').Count -ne 1 -or
        $extension.Category -cne 'windows.startupTask' -or $extension.Executable -cne 'glass.exe' -or
        $extension.EntryPoint -cne 'Windows.FullTrustApplication') { throw 'Unexpected Glass extension.' }
    $task = $extension.SelectSingleNode('u:StartupTask', $ns)
    if (-not $task -or $task.Attributes.Count -ne 3 -or $task.SelectNodes('*').Count -or
        $task.TaskId -cne 'GlassDesktop' -or $task.Enabled -cne 'false' -or $task.DisplayName -cne 'Glass') {
        throw 'Only the disabled Glass sign-in task is allowed.'
    }
}

function Assert-GlassHelper($Zip, [xml]$Xml, $Release) {
    $entry = $Zip.GetEntry('glass-close.exe')
    $capability = $Xml.SelectNodes('//*[local-name()="Capability" and @Name="allowElevation"]')
    if (-not $Release.PSObject.Properties['CloseHelper']) {
        if ($entry -or $capability.Count) { throw 'Undeclared elevated capability or helper.' }
        return
    }
    if ($capability.Count -ne 1 -or $capability[0].NamespaceURI -cne 'http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities' -or
        -not $entry -or $entry.Length -gt 16MB -or $Release.CloseHelper -notmatch '^[a-f0-9]{64}$') {
        throw 'The approved close helper or its capability is missing.'
    }
    $stream = $entry.Open()
    try {
        if ((Get-FileHash -InputStream $stream).Hash -ne $Release.CloseHelper) {
            throw 'The packaged close helper differs from the approved release.'
        }
    } finally { $stream.Dispose() }
}

function Read-GlassRelease([string]$Folder, [string]$Hash) {
    $index = Join-Path $Folder 'Release.json'
    Open-GlassInput $index $Hash 16KB
    $release = Get-Content -Raw -LiteralPath $index -Encoding UTF8 | ConvertFrom-Json
    if ($release.Name -cne 'Glass.Desktop' -or $release.Architecture -cne 'x64' -or
        $release.Signer -notmatch '^[a-f0-9]{40}$' -or $release.Version -notmatch '^\d+\.\d+\.\d+\.\d+$') {
        throw 'Expected a versioned x64 Glass.Desktop release.'
    }
    $file = Join-Path $Folder 'Glass.msix'
    Open-GlassInput $file $release.Package 64MB $release.Signer
    $zip = [IO.Compression.ZipFile]::OpenRead($file)
    try {
        $manifest = $zip.GetEntry('AppxManifest.xml')
        $exe = $zip.GetEntry('glass.exe')
        if ($manifest.Length -gt 32KB -or $exe.Length -gt 64MB) { throw 'Unexpected payload size.' }
        $xml = [xml]::new()
        $xml.XmlResolver = $null
        $inputXml = $manifest.Open()
        try { $xml.Load($inputXml) } finally { $inputXml.Dispose() }
        $identity = $xml.Package.Identity
        $app = $xml.Package.Applications.Application
        if ($identity.GetAttribute('Name') -cne $release.Name -or $identity.Publisher -cne $release.Publisher -or
            $identity.Version -ne $release.Version -or $identity.ProcessorArchitecture -cne 'x64' -or
            $app.Id -cne 'Glass' -or $app.Executable -cne 'glass.exe' -or $app.EntryPoint -cne 'Windows.FullTrustApplication' -or
            $xml.SelectNodes('//*[local-name()="Application"]').Count -ne 1) {
            throw 'The package identity or entry point differs from the reviewed release.'
        }
        Assert-GlassStartup $xml $release
        Assert-GlassHelper $zip $xml $release
        $payload = $exe.Open()
        try {
            if ((Get-FileHash -InputStream $payload).Hash -ne $release.Executable) {
                throw 'The packaged executable differs from the release record.'
            }
        } finally { $payload.Dispose() }
    } finally { $zip.Dispose() }
    [pscustomobject]@{ Hash = $Hash; Path = $file; Index = $index; Data = $release }
}

function Get-GlassRegistration {
    $packages = @(Get-AppxPackage -Name 'Glass.Desktop')
    if (-not $packages.Count) { return }
    $item = $packages[0]
    if ($packages.Count -ne 1 -or $item.Name -cne 'Glass.Desktop' -or $item.Publisher -cne $current.Data.Publisher -or
        $item.Architecture -ne 'x64' -or $item.PackageFamilyName -notmatch '^Glass\.Desktop_[a-z0-9]{13}$' -or
        $item.IsDevelopmentMode) { throw 'Ambiguous, developer or unrelated package registration.' }
    $item
}

function Assert-GlassRegistration($Package, $Release) {
    if (-not $Package -or [version]$Package.Version -ne [version]$Release.Data.Version -or
        $Package.Status -ne 'Ok' -or $Package.Publisher -cne $Release.Data.Publisher) {
        throw 'Glass registration is missing, unhealthy or has a different version or publisher.'
    }
    $exe = Join-Path $Package.InstallLocation 'glass.exe'
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $Release.Data.Executable) {
        throw 'The installed executable differs from the reviewed release.'
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $exe
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Release.Data.Signer) {
        throw 'Installed executable signature could not be verified.'
    }
    if ($Release.Data.PSObject.Properties['CloseHelper']) {
        $helper = Join-Path $Package.InstallLocation 'glass-close.exe'
        $signature = Get-AuthenticodeSignature -LiteralPath $helper
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Release.Data.Signer -or
            (Get-FileHash -LiteralPath $helper).Hash -ne $Release.Data.CloseHelper) {
            throw 'Installed close helper signature or hash mismatch.'
        }
    }
}

function Test-GlassCloseSupport($Release) {
    $null -ne $Release -and [version]$Release.Data.Version -ge [version]'0.1.27.0' -and
        $Release.Data.PSObject.Properties['CloseHelper'] -and $Release.Data.CloseHelper -match '^[a-f0-9]{64}$'
}

# Only the signed installed helper can change the task. The controller checks
# its identity and observed state independently before allowing removal.
function Assert-GlassCloseTask($Task, [string]$Sid, [string]$Executable) {
    $definition = $Task.Definition
    $principal = $definition.Principal.UserId
    if ($principal -notmatch '^S-1-') {
        $principal = [Security.Principal.NTAccount]::new($principal).Translate([Security.Principal.SecurityIdentifier]).Value
    }
    $owner = [Security.AccessControl.RawSecurityDescriptor]::new($Task.GetSecurityDescriptor(1)).Owner.Value
    if ($Task.Path -cne "\Glass.Close.$Sid" -or $owner -notin 'S-1-5-18','S-1-5-32-544' -or
        $definition.RegistrationInfo.Source -cne 'Glass.Desktop.Close.v1' -or
        $principal -ne $Sid -or $definition.Principal.LogonType -ne 3 -or $definition.Principal.RunLevel -ne 1 -or
        $definition.Triggers.Count -ne 0 -or $definition.Actions.Count -ne 1) {
        throw 'The administrator close task has an unexpected owner, principal or configuration. No task was changed.'
    }
    $command = $definition.Actions.Item(1)
    if ($command.Type -ne 0 -or $command.Path -ne $Executable -or $command.Arguments -or $command.WorkingDirectory) {
        throw 'The administrator close task does not point to this installed Glass helper. No task was changed.'
    }
}

function Get-GlassCloseTask([string]$Sid, [string]$Executable) {
    $scheduler = New-Object -ComObject 'Schedule.Service'
    $scheduler.Connect()
    $folder = $scheduler.GetFolder('\')
    try { $task = $folder.GetTask("Glass.Close.$Sid") }
    catch {
        if ($_.Exception.GetBaseException().HResult -eq -2147024894) { return } # File not found
        throw 'Windows could not inspect the administrator close task. Check Task Scheduler before continuing.'
    }
    Assert-GlassCloseTask $task $Sid $Executable
    $task
}

function Set-GlassClosePermission($Release, [bool]$Enable) {
    if (!(Test-GlassCloseSupport $Release)) { throw 'This release cannot change administrator close permission.' }
    $package = Get-GlassRegistration
    Assert-GlassRegistration $package $Release
    $sid = $user.User.Value
    $exe = Join-Path $package.InstallLocation 'glass-close.exe'
    if (!$Enable -and !(Get-GlassCloseTask $sid $exe)) { return }
    if ($InAppUpdate) { throw 'Use Glass Setup to change administrator window closing.' }
    $verb = if ($Enable) { '--enable' } else { '--disable' }
    # Pin only until the helper exits. A longer lock could obstruct MSIX removal.
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        Open-GlassInput $exe $Release.Data.CloseHelper 16MB $Release.Data.Signer
        $process = Start-Process -FilePath $exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList $verb,$sid
        try {
            if ($process.ExitCode -ne 0) { throw "Glass close permission change failed ($($process.ExitCode))." }
        } finally { $process.Dispose() }
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
    $registered = Get-GlassCloseTask $sid $exe
    if ($Enable -and (!$registered -or !$registered.Enabled)) {
        throw 'The administrator close task is missing or disabled.'
    }
    if (!$Enable -and $registered) { throw 'The administrator close task is still registered.' }
}

function Enable-GlassCloseAfterInstall($Release) {
    try {
        Set-GlassClosePermission $Release $true
        Write-Host 'Administrator close enabled for this Windows account.'
    } catch {
        Write-Host "Administrator close was declined or could not be verified. Glass is installed. $($_.Exception.GetBaseException().Message)"
    }
}

function Invoke-GlassClosePlan($Package, $Release, $Options, $Controller) {
    if (!(Test-GlassCloseSupport $Release) -or !$Package -or $Options.Action -notin 'EnableClose','DisableClose') {
        throw 'Use the signed setup kit for an installed Glass version that supports administrator close.'
    }
    foreach ($key in $Options.Keys) {
        if ($key -notin 'Action','ReleaseHash','WhatIf','Confirm' -and $key -notin [Management.Automation.PSCmdlet]::CommonParameters) {
            throw "Cannot combine an administrator close change with -$key."
        }
    }
    Assert-GlassRegistration $Package $Release
    $enable = $Options.Action -eq 'EnableClose'
    $change = if ($enable) { 'Enable' } else { 'Disable' }
    if (!$Controller.ShouldProcess($Package.PackageFullName, "$change administrator close for this account")) { return }
    Lock-GlassDeployment
    Set-GlassClosePermission $Release $enable
    if ($enable) { Write-Host 'Administrator close enabled for this Windows account.' }
    else { Write-Host 'Administrator close disabled for this Windows account.' }
}

function Assert-GlassPhotos([string]$Path) {
    # Match the bounded GLASSP01 record layout without decoding public images.
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        $stream = $reader.BaseStream
        if ($stream.Length -gt 8000000 -or [Text.Encoding]::ASCII.GetString($reader.ReadBytes(8)) -cne 'GLASSP01') {
            throw 'Unrecognised Glass photo cache.'
        }
        $count = $reader.ReadUInt32()
        if ($count -gt 72) { throw 'Unexpected number of newspaper photos.' }
        for ($i = 0; $i -lt $count; $i++) {
            $key = $reader.ReadUInt32()
            $size = $reader.ReadUInt32()
            if ($key -lt 1 -or $key -gt 32768 -or $size -lt 24 -or $size -gt 480000) {
                throw 'Invalid newspaper photo record.'
            }
            $stream.Position += $key + $size
        }
        if ($stream.Position -ne $stream.Length) { throw 'Unexpected newspaper cache length.' }
    } finally { $reader.Dispose() }
}

function Get-GlassSettings($Package) {
    if (-not $Package) { return }
    $folder = Join-Path $local "Packages\$($Package.PackageFamilyName)\LocalState"
    Assert-GlassPath $folder
    if (-not (Test-Path -LiteralPath $folder)) { return }
    $pending = [ordered]@{}
    foreach ($entry in Get-ChildItem -LiteralPath $folder -Force | Sort-Object Name) {
        Assert-GlassPath $entry.FullName
        if ($entry.PSIsContainer -and $entry.Name -ceq 'Errors') {
            foreach ($log in Get-ChildItem -LiteralPath $entry.FullName -Force) {
                Assert-GlassPath $log.FullName
                if ($log.PSIsContainer -or $log.Name -cnotmatch '^error-[0-2]\.log$' -or $log.Length -gt 1MB) {
                    throw 'Unknown diagnostics data needs manual preservation.'
                }
            }
            continue
        }
        if ($entry.PSIsContainer) { throw 'Unexpected LocalState directory needs manual preservation.' }
        if ($entry.Name -ceq 'news-photos.cache') {
            Assert-GlassPhotos $entry.FullName
            $pending[$entry.Name] = (Get-FileHash -LiteralPath $entry.FullName).Hash
            continue
        }
        $photoWrite = $entry.Name -cmatch '^news-photos\.[0-9]{1,10}\.tmp$'
        if ($entry.Length -gt 8000000 -or (-not $photoWrite -and $entry.Length -gt 1MB)) {
            throw 'Unexpected LocalState data needs manual preservation.'
        }
        if (($photoWrite -or $entry.Name -cmatch '^settings\.[0-9]{1,10}\.tmp$') -and $pending.Count -lt 16) {
            $pending[$entry.Name] = (Get-FileHash -LiteralPath $entry.FullName).Hash
            continue
        }
        if ($entry.Name -notin 'settings.json','settings.lock') {
            throw 'Unrecognised data in LocalState. Preserve and review it before continuing.'
        }
        if ($entry.Name -eq 'settings.lock') {
            if ($entry.Length) { throw 'Unexpected data in the settings lock file.' }
            $lock = [IO.File]::Open($entry.FullName, 'Open', 'Read', 'None')
            $lock.Dispose()
        }
    }
    $path = Join-Path $folder 'settings.json'
    $hash = if (Test-Path -LiteralPath $path) { (Get-FileHash -LiteralPath $path).Hash }
    if ($hash -or $pending.Count) {
        [pscustomobject]@{ Path = $path; Hash = $hash; Pending = $pending }
    }
}

function Read-GlassSettings([string]$Path) {
    $doc = [IO.File]::ReadAllText($Path, [Text.UTF8Encoding]::new($false, $true)) | ConvertFrom-Json
    if ($doc.version -ne 1 -or [uint64]$doc.revision -lt 1 -or
        $doc.settings.order -isnot [array] -or $doc.settings.values -isnot [pscustomobject] -or
        $doc.settings.pill_opacity -isnot [pscustomobject] -or $doc.settings.extra -isnot [pscustomobject]) {
        throw 'Unrecognised preferences format.'
    }
    $doc.settings.extra
}

function Copy-GlassVerified([string]$Source, [string]$Target, [string]$Hash) {
    [IO.File]::Copy($Source, $Target, $false)
    if ((Get-FileHash -LiteralPath $Target).Hash -ne $Hash) { throw "Copy verification failed: $Target" }
}

function Read-GlassSnapshot([guid]$Id, [string]$Digest) {
    $key = $Id.ToString('N')
    $folder = Join-Path $recovery $key
    $receipt = Join-Path $folder 'Snapshot.json'
    Open-GlassInput $receipt $Digest 16KB
    $record = Get-Content -Raw -LiteralPath $receipt -Encoding UTF8 | ConvertFrom-Json
    if ($record.Id -ne $key -or $record.User -ne $user.User.Value -or $record.Controller -ne $ReleaseHash) {
        throw 'The snapshot belongs to a different transaction, account or controller.'
    }
    $previous = if ($record.Previous) {
        $kit = Read-GlassRelease $folder $record.Previous
        if ($kit.Data.Publisher -cne $current.Data.Publisher -or $kit.Data.Signer -ne $current.Data.Signer) {
            throw 'Snapshot publisher or signer changed.'
        }
        $kit
    }
    $preferences = Join-Path $folder 'settings.json'
    if ($record.Settings) { Open-GlassInput $preferences $record.Settings 1MB }
    if ($record.PSObject.Properties['Notes'] -and $record.Notes) {
        Open-GlassInput (Join-Path $folder 'Notes.json') $record.Notes 8MB
    }
    if ($record.Pending) {
        foreach ($pending in $record.Pending.PSObject.Properties) {
            $path = Join-Path $folder $pending.Name
            if ($pending.Name -ceq 'news-photos.cache') {
                Open-GlassInput $path $pending.Value 8000000
                Assert-GlassPhotos $path
            } elseif ($pending.Name -cmatch '^news-photos\.[0-9]{1,10}\.tmp$') {
                Open-GlassInput $path $pending.Value 8000000
            } elseif ($pending.Name -cmatch '^settings\.[0-9]{1,10}\.tmp$') {
                Open-GlassInput $path $pending.Value 1MB
            } else { throw 'Unexpected pending file name.' }
        }
    }
    [pscustomobject]@{ Record = $record; Folder = $folder; Previous = $previous; Settings = $preferences }
}

function Save-GlassSnapshot($Previous, $Settings) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetAccessRuleProtection($true, $false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $user.User, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
    [void][IO.Directory]::CreateDirectory($destination, $acl)
    $record = [ordered]@{
        Format = 2
        Id = $transaction.ToString('N')
        User = $user.User.Value
        CreatedUtcTicks = [DateTime]::UtcNow.Ticks
        Operation = $Action
        Controller = $ReleaseHash
        Before = [string]$initialName
        Family = $null
        InstallLocation = $null
        Target = $target.Hash
        Source = $null
        RestoreHash = $restoreHash
        RequiresPoint = $requiresPoint
        Previous = $null
        Settings = $null
        Pending = $null
        Notes = $null
        Startup = 'Sign-in is controlled by Windows for this account'
        ExplorerShell = $shellBefore
    }
    if ($ManualPointRecord) { $record.ManualPointRecord = $ManualPointRecord }
    if ($SkipRestorePoint) { $record.SkipRestorePoint = $true }
    if ($Action -eq 'Rollback') { $record.Source = $Snapshot.ToString('N') }
    if ($Previous) {
        $record.Family = $installed.PackageFamilyName
        $record.InstallLocation = $installed.InstallLocation
        Copy-GlassVerified $Previous.Index (Join-Path $destination 'Release.json') $Previous.Hash
        Copy-GlassVerified $Previous.Path (Join-Path $destination 'Glass.msix') $Previous.Data.Package
        $record.Previous = $Previous.Hash
    }
    if ($Settings -and $Settings.Pending.Count) {
        $folder = Split-Path -Parent $Settings.Path
        foreach ($entry in $Settings.Pending.GetEnumerator()) {
            Copy-GlassVerified (Join-Path $folder $entry.Key) (Join-Path $destination $entry.Key) $entry.Value
        }
        $record.Pending = $Settings.Pending
    }
    if ($Settings -and $Settings.Hash) {
        $copy = Join-Path $destination 'settings.json'
        Copy-GlassVerified $Settings.Path $copy $Settings.Hash
        $record.Settings = $Settings.Hash
        try {
            $extra = Read-GlassSettings $copy
            $notes = @{}
            if ($extra.PSObject.Properties['home'] -and $extra.home.PSObject.Properties['todo']) { $notes.Tasks = $extra.home.todo }
            if ($extra.PSObject.Properties['desktops'] -and $extra.desktops.PSObject.Properties['agenda']) { $notes.Agenda = $extra.desktops.agenda }
            $notesFile = Join-Path $destination 'Notes.json'
            $notes | ConvertTo-Json -Depth 12 | Out-File -LiteralPath $notesFile -Encoding UTF8 -NoClobber
            $record.Notes = (Get-FileHash -LiteralPath $notesFile).Hash
        } catch {
            if ($Action -eq 'Install') { throw }
            Write-Warning 'The original settings bytes are preserved. A separate notes export or automatic recovery may be unavailable.'
        }
    }
    $receipt = Join-Path $destination 'Snapshot.json'
    $record | ConvertTo-Json -Depth 5 | Out-File -LiteralPath $receipt -Encoding UTF8 -NoClobber
    $recordHash = (Get-FileHash -LiteralPath $receipt).Hash
    # Convenience copy only. Verification and rollback require an independently retained digest.
    $recordHash | Out-File -LiteralPath (Join-Path $destination 'Snapshot.sha256') -Encoding ASCII -NoClobber
    Write-Host "Recovery ID $($record.Id) in $destination"
    Write-Host "Record SHA256 $recordHash"
    # Hold the verified backup open during UAC and the package operation.
    [void](Read-GlassSnapshot $transaction $recordHash)
}

function Start-GlassCheckpoint([string]$Arguments) {
    # Keep the native Win32 error when the user declines UAC.
    $start = [Diagnostics.ProcessStartInfo]::new((Join-Path $PSHOME 'powershell.exe'), $Arguments)
    $start.WorkingDirectory = [Environment]::SystemDirectory
    $start.UseShellExecute = $true
    $start.Verb = 'runas'
    $start.WindowStyle = 'Hidden'
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        $process.ExitCode
    } finally { $process.Dispose() }
}

function Invoke-GlassCheckpoint([guid]$Id, [ValidateSet('Verify','Create')][string]$Mode, [int]$Sequence, [long]$Earliest, [long]$ManualId) {
    $tool = Join-Path $PSScriptRoot 'New-GlassRestorePoint.ps1'
    Open-GlassInput $tool $current.Data.RestorePoint 64KB $current.Data.Signer
    $arguments = '-NoProfile -NonInteractive -File "{0}" -Mode {1} -Transaction {2}' -f $tool, $Mode, $Id
    if ($Mode -eq 'Verify') { $arguments += " -Sequence $Sequence -EarliestUtc $Earliest" }
    if ($ManualId -gt 0) { $arguments += " -ManualPointRecord $ManualId" }
    try {
        $code = Start-GlassCheckpoint $arguments
        if ($code -gt 0x47000000 -and $code -le 0x47ffffff) { return $code - 0x47000000 }
        # Only the signed helper's explicit recovery statuses qualify for retry.
        $reason = switch ($code) {
            0x46000001 { if ($ManualId) { 'Manual' } else { 'Unavailable' } }
            0x46000002 { 'Disabled' }
            0x46000003 { 'Throttled' }
            default { throw "The Windows restore point helper stopped unexpectedly ($code)." }
        }
    } catch {
        $cause = $_.Exception.GetBaseException()
        if ($cause -isnot [ComponentModel.Win32Exception] -or $cause.NativeErrorCode -ne 1223) { throw }
        $reason = 'Cancelled'
    }
    $failure = [InvalidOperationException]::new("Windows restore point verification failed ($reason). No package change was attempted.")
    if ($Action -eq 'Install' -and !$installed -and $Mode -eq 'Create') { $failure.Data['GlassCheckpoint'] = $reason }
    throw $failure
}

function Assert-GlassClosed($Package) {
    if (-not $Package) { return }
    if (Get-Process -Name glass-close -ErrorAction SilentlyContinue) {
        throw 'Wait for the current Glass window close request to finish.'
    }
    $exe = Join-Path $Package.InstallLocation 'glass.exe'
    foreach ($process in [Diagnostics.Process]::GetProcessesByName('glass')) {
        try {
            if (-not $process.HasExited -and $process.MainModule.FileName -eq $exe) {
                throw 'Close the packaged copy of Glass before changing it.'
            }
        } finally { $process.Dispose() }
    }
}

# Inspect only Explorer taskbars and the packaged UI. The supervisor already
# owns hiding and restoring Explorer. Never send a close to Explorer itself.
function Initialize-GlassDesktop {
    if ('Glass.Update.Desktop' -as [type]) { return }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Glass.Update {
    public static class Desktop {
        [StructLayout(LayoutKind.Sequential)]
        struct LastInput { public uint Size, Time; }
        [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LastInput info);
        public static bool Idle() {
            var input = new LastInput { Size = (uint)Marshal.SizeOf(typeof(LastInput)) };
            if (!GetLastInputInfo(ref input)) return false;
            uint elapsed = unchecked((uint)Environment.TickCount - input.Time);
            return elapsed >= 300000 && elapsed <= Int32.MaxValue;
        }
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(
            IntPtr parent, IntPtr after, string name, string title);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint id);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
        [DllImport("user32.dll")] static extern bool IsHungAppWindow(IntPtr w);
        [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr w, int field);
        [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr w, uint flags);
        [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr w, uint msg, IntPtr a, IntPtr b);
        [DllImport("user32.dll")] static extern bool AllowSetForegroundWindow(uint pid);
        [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr w, uint msg,
            UIntPtr page, IntPtr unused, uint flags, uint timeout, out UIntPtr result);

        static IntPtr Bar(uint ui, IntPtr monitor) {
            var w = IntPtr.Zero;
            while ((w = FindWindowEx(IntPtr.Zero, w, "Glass.Preview", null)) != IntPtr.Zero) {
                uint owner;
                GetWindowThreadProcessId(w, out owner);
                if (owner == ui && (GetWindowLongW(w, -20) & 8) != 0 &&
                    !IsHungAppWindow(w) && IsWindowVisible(w) &&
                    (monitor == IntPtr.Zero || MonitorFromWindow(w, 0) == monitor)) return w;
            }
            return IntPtr.Zero;
        }
        public static bool Ready(uint ui) {
            var primary = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Shell_TrayWnd", null);
            if (primary == IntPtr.Zero) return false;
            uint explorer;
            GetWindowThreadProcessId(primary, out explorer);
            var tray = primary;
            var secondary = IntPtr.Zero;
            do {
                uint owner;
                GetWindowThreadProcessId(tray, out owner);
                var monitor = MonitorFromWindow(tray, 0);
                if (owner != explorer || IsWindowVisible(tray) != (ui == 0)) return false;
                if (ui != 0 && (monitor == IntPtr.Zero || Bar(ui, monitor) == IntPtr.Zero)) return false;
                secondary = FindWindowEx(IntPtr.Zero, secondary, "Shell_SecondaryTrayWnd", null);
                tray = secondary;
            } while (tray != IntPtr.Zero);
            return true;
        }
        public static bool SetupPage(uint ui, int page) {
            if (ui == 0 || page < 1 || page > 5) return false;
            var tray = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Shell_TrayWnd", null);
            if (tray == IntPtr.Zero) return false;
            var primary = MonitorFromWindow(tray, 0);
            if (primary == IntPtr.Zero) return false;
            var bar = Bar(ui, primary);
            uint owner;
            if (bar == IntPtr.Zero || GetWindowThreadProcessId(bar, out owner) == 0 || owner != ui)
                return false;
            if (page < 5) AllowSetForegroundWindow(ui);
            const uint block = 1, abortIfHung = 2, errorOnExit = 32;
            UIntPtr result;
            return SendMessageTimeoutW(bar, 0x8014, (UIntPtr)(uint)page, IntPtr.Zero,
                block | abortIfHung | errorOnExit, 600, out result) != IntPtr.Zero && result.ToUInt64() == 1;
        }
        public static bool Quit(uint ui) {
            var bar = Bar(ui, IntPtr.Zero);
            uint owner;
            return bar != IntPtr.Zero && GetWindowThreadProcessId(bar, out owner) != 0 &&
                owner == ui && PostMessageW(bar, 0x0010, IntPtr.Zero, IntPtr.Zero);
        }
    }
}
'@
}

function Get-GlassPair($Package) {
    $exe = Join-Path $Package.InstallLocation 'glass.exe'
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    $pair = @(Get-CimInstance Win32_Process -Filter "Name='glass.exe' AND SessionId=$session" |
        Where-Object ExecutablePath -eq $exe)
    if (-not $pair.Count) { return }
    $children = @($pair | Where-Object { $_.ParentProcessId -in $pair.ProcessId })
    if ($pair.Count -ne 2 -or $children.Count -ne 1) { throw 'Unexpected Glass process pair.' }
    $child = $children[0]
    if ($child.CommandLine -cnotmatch ('\s--supervised\s+' + $child.ParentProcessId + '$')) {
        throw 'Glass supervisor did not match its child.'
    }
    $child
}

function Get-GlassReadyDesktop($Package) {
    Initialize-GlassDesktop
    $child = Get-GlassPair $Package
    if (!$child -or ![Glass.Update.Desktop]::Ready($child.ProcessId) -or
        (Get-Process -Name glass-close -ErrorAction SilentlyContinue)) {
        throw 'Wait for Glass to cover all taskbars and finish any pending window close request.'
    }
    $child
}

function Stop-GlassDesktop($Package, $Expected = $null) {
    $child = Get-GlassReadyDesktop $Package
    if ($Expected -and ($child.ProcessId -ne $Expected.ProcessId -or $child.ParentProcessId -ne $Expected.ParentProcessId -or
        $child.CreationDate -ne $Expected.CreationDate)) {
        throw 'Glass restarted during approval. Review the operation again.'
    }
    $parent = [Diagnostics.Process]::GetProcessById($child.ParentProcessId)
    try {
        # Windows PowerShell 5 needs an open process handle before exit
        # to read the exit code of a process it did not launch itself.
        [void]$parent.Handle
        if ($parent.MainModule.FileName -ne (Join-Path $Package.InstallLocation 'glass.exe')) {
            throw 'The supervisor changed before the close request.'
        }
        if (-not [Glass.Update.Desktop]::Quit($child.ProcessId) -or -not $parent.WaitForExit(12000)) {
            throw 'Glass did not exit normally. No forced shutdown.'
        }
        if ($parent.ExitCode -ne 0) {
            throw "Glass did not exit cleanly. Supervisor exit code [$($parent.ExitCode)]."
        }
        if (-not [Glass.Update.Desktop]::Ready(0)) {
            throw 'Explorer taskbar restoration could not be confirmed.'
        }
    } finally { $parent.Dispose() }
    Assert-GlassClosed $Package
}

function Invoke-GlassRemovalExit($Package, $Release, $Controller) {
    if ($Action -ne 'Remove' -or !$Package) { throw 'CloseForRemoval requires an installed Glass package and Remove.' }
    $running = Get-GlassReadyDesktop $Package
    $plan = 'Exit Glass, restore the Windows taskbar, back up and uninstall Glass'
    if ($retireClose) { $plan += ' and retire any administrator close permission' }
    if ($RemoveCodex -and $helper) { $plan += " and remove the Glass Codex helper and $($helper.Hooks)" }
    if (!$Controller.ShouldProcess($Package.PackageFullName, $plan)) { return $false }
    Lock-GlassDeployment
    $active = Get-GlassRegistration
    Assert-GlassRegistration $active $Release
    if ($active.PackageFullName -cne $Package.PackageFullName -or $active.InstallLocation -ne $Package.InstallLocation) {
        throw 'Glass registration changed during approval. Review the operation again.'
    }
    Stop-GlassDesktop $active $running
    $true
}

function Start-GlassDesktop($Package) {
    Assert-GlassClosed $Package
    if (-not [Glass.Update.Desktop]::Ready(0)) { throw 'Explorer is not ready.' }
    $app = "shell:AppsFolder\$($Package.PackageFamilyName)!Glass"
    Start-Process -FilePath (Join-Path $env:WINDIR 'explorer.exe') -ArgumentList $app -WindowStyle Hidden
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 250
        if ([Glass.Update.Desktop]::Ready(0)) { continue }
        $child = Get-GlassPair $Package
        if ($child -and [Glass.Update.Desktop]::Ready($child.ProcessId)) {
            Start-Sleep -Milliseconds 800
            if ([Glass.Update.Desktop]::Ready($child.ProcessId)) { return }
        }
    } while ($watch.Elapsed.TotalSeconds -lt 25)
    throw 'Glass did not complete the desktop handoff.'
}

function Send-GlassSetupPage($Package, $Child, [ValidateRange(1,5)][int]$Page) {
    # Pin the verified process while directing an integer-only request to its primary bar.
    $process = [Diagnostics.Process]::GetProcessById($Child.ProcessId)
    try {
        [void]$process.Handle
        if ($process.MainModule.FileName -ne (Join-Path $Package.InstallLocation 'glass.exe')) {
            throw 'Glass changed before the setup page could open.'
        }
        # The bar queues requests on its UI thread. Only the completed route returns success.
        $watch = [Diagnostics.Stopwatch]::StartNew()
        while (!$process.HasExited -and $watch.ElapsedMilliseconds -lt 1500) {
            if ([Glass.Update.Desktop]::SetupPage($Child.ProcessId, $Page)) { return }
            Start-Sleep -Milliseconds 150
        }
        throw 'Glass did not confirm the selected page. Open Settings > Accounts in Glass.'
    } finally { $process.Dispose() }
}

function Open-GlassAfterSetup($Release, [ValidateRange(0,5)][int]$Page) {
    $current = @{Data=$Release}
    $package = Get-GlassRegistration
    Assert-GlassRegistration $package $current
    if ($Page -and [version]$Release.Version -lt [version]'0.1.35.0') {
        throw 'Open Settings > Accounts in this version of Glass.'
    }
    Initialize-GlassDesktop
    if (!(Get-GlassPair $package)) { Start-GlassDesktop $package }
    $child = Get-GlassReadyDesktop $package
    if ($Page) { Send-GlassSetupPage $package $child $Page }
}

function Get-GlassSignInPlan($Options, $Installed, $Release) {
    $enable = $Options['EnableSignIn']
    $disable = $Options['DisableSignIn']
    if (!$enable -and !$disable) { return '' }
    if ($Options['Action'] -ne 'Install' -or $Options['InAppUpdate'] -or $Options['WhenIdle'] -or
        ($enable -and $disable) -or !$Release.PSObject.Properties['StartupTask'] -or
        $Release.StartupTask -cne 'GlassDesktop') {
        throw 'Choose one startup preference during a manual installation or update.'
    }
    if ($Installed) {
        if ([version]$Release.Version -lt [version]'0.1.35.0') {
            throw 'This update cannot change Windows startup.'
        }
    } elseif ($disable -or $Options['PreviousRelease'] -or $Options['Restart'] -or
              [version]$Release.Version -lt [version]'0.1.33.0') {
        throw 'A new installation can only request startup at sign-in.'
    }
    if ($enable) { return ' and request Glass startup at sign-in for this account' }
    ' and turn off Glass startup at sign-in for this account'
}

function Initialize-GlassSignIn {
    if ('Glass.Setup.SignIn' -as [type]) { return }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Threading;

namespace Glass.Setup {
    public static class SignIn {
        [ComImport, Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")]
        private class ActivationManager { }

        [ComImport, Guid("2E941141-7F97-4756-BA1D-9DECDE894A3D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IApplicationActivationManager {
            [PreserveSig]
            int ActivateApplication([MarshalAs(UnmanagedType.LPWStr)] string id,
                                    [MarshalAs(UnmanagedType.LPWStr)] string arguments,
                                    uint options, out uint processId);
        }

        public static bool Request(string family, bool enable) {
            string token = Guid.NewGuid().ToString("N");
            string prefix = @"Local\Glass.SignIn." + token;
            string command = enable ? "--setup-sign-in " : "--setup-disable-sign-in ";
            bool newResult, newUnavailable;
            using (var confirmed = new EventWaitHandle(false, EventResetMode.ManualReset,
                prefix + (enable ? ".Enabled" : ".Disabled"), out newResult))
            using (var unavailable = new EventWaitHandle(false, EventResetMode.ManualReset, prefix + ".Unavailable", out newUnavailable)) {
                if (!newResult || !newUnavailable) return false;
                var manager = (IApplicationActivationManager)new ActivationManager();
                try {
                    uint pid;
                    int hr = manager.ActivateApplication(family + "!Glass", command + token, 0, out pid);
                    Marshal.ThrowExceptionForHR(hr);
                    if (pid == 0) return false;
                    int result = WaitHandle.WaitAny(new WaitHandle[] { confirmed, unavailable }, 20000);
                    if (result == WaitHandle.WaitTimeout) return false;
                    // Avoid counting the activation as a third desktop process on the next step.
                    try {
                        using (var request = System.Diagnostics.Process.GetProcessById((int)pid))
                            request.WaitForExit(1000);
                    } catch (ArgumentException) { } // Already exited.
                    return result == 0;
                } finally { Marshal.ReleaseComObject(manager); }
            }
        }
    }
}
'@
}

function Set-GlassSignInAfterInstall($Package, [bool]$Enable) {
    # Activate the registered package so StartupTask runs with this account's
    # package identity. The signed, non-elevated setup mode has no desktop UI.
    try {
        Initialize-GlassSignIn
        if ([Glass.Setup.SignIn]::Request($Package.PackageFamilyName, $Enable)) {
            if ($Enable) { Write-Host 'Sign-in startup is enabled.' }
            else { Write-Host 'Sign-in startup is disabled.' }
            return
        }
    } catch {
        # Registration is optional. Keep the verified installation and receipt.
        Write-Warning "Windows startup registration failed. $($_.Exception.GetBaseException().Message)"
    }
    Write-Host 'Sign-in startup could not be confirmed. Check Settings > Apps > Startup > Glass in Windows.'
}

function Lock-GlassDeployment {
    Assert-GlassPath $recovery
    [void][IO.Directory]::CreateDirectory($recovery)
    $lock = Join-Path $recovery 'Deployment.lock'
    Assert-GlassPath $lock
    $streams.Add([IO.File]::Open($lock, 'OpenOrCreate', 'Write', 'None'))
}

function Assert-GlassUpgrade($Old, $New) {
    if ($Old.Data.Publisher -cne $New.Data.Publisher -or $Old.Data.Signer -ne $New.Data.Signer) {
        throw 'Routine upgrades require the same publisher and signing certificate.'
    }
    if ([version]$New.Data.Version -le [version]$Old.Data.Version) { throw 'The update must increase the version.' }
}

function Assert-GlassCheckpointOptions([string]$Operation, $Package, [long]$Manual, [bool]$Skip) {
    if ($Manual -and $Skip) { throw 'Choose either a manual restore point or SkipRestorePoint.' }
    if (($Manual -or $Skip) -and ($Operation -ne 'Install' -or $Package)) {
        throw 'A manual restore point or SkipRestorePoint applies only to a first installation.'
    }
}

function Test-GlassCheckpointRequired([string]$Operation, [bool]$Register, $PreviousKit, [bool]$Skip = $false) {
    # The caller has validated the previous registration, signer and version.
    $Register -and -not ($Operation -eq 'Install' -and ($PreviousKit -or $Skip))
}

function Restore-GlassUpdate($Old, $New, $Baseline, $CanRevert) {
    $active = Get-GlassRegistration
    if (-not $active) { throw 'Registration missing. Retain the private recovery snapshot.' }
    if ([version]$active.Version -eq [version]$New.Data.Version -and $CanRevert) {
        Assert-GlassRegistration $active $New
        if (Get-GlassPair $active) { Stop-GlassDesktop $active }
        Assert-GlassClosed $active
        $actual = Get-GlassSettings $active
        if ((ConvertTo-Json $actual -Compress) -cne (ConvertTo-Json $Baseline -Compress)) {
            throw 'Settings changed. Preserve both versions and inspect the snapshot before rollback.'
        }
        # The pinned old MSIX stays locked through the transaction. Never
        # uninstall the registered package to recover from a failed update.
        Add-AppxPackage -Path $Old.Path -ForceUpdateFromAnyVersion
        $active = Get-GlassRegistration
    }
    Assert-GlassRegistration $active $Old
    if (-not (Get-GlassPair $active)) { Start-GlassDesktop $active }
    Write-Warning 'The previous signed Glass version is active.'
}

function Assert-GlassPlatform {
    if (-not [Environment]::Is64BitProcess -or
        [Security.Principal.WindowsPrincipal]::new($user).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run the controller as the intended standard user in 64-bit Windows PowerShell.'
    }
    if ([int](Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' CurrentBuildNumber) -lt 22000) {
        throw 'Glass requires Windows 11.'
    }
    if ($Action -notin 'Install','Rollback') { return }
    $runtime = Get-AuthenticodeSignature -LiteralPath (Join-Path ([Environment]::SystemDirectory) 'VCRUNTIME140.dll')
    if ($runtime.Status -ne 'Valid' -or $runtime.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(,|$)') {
        throw 'The trusted x64 Visual C++ runtime is unavailable.'
    }
    $store = (Get-AppxDefaultVolume).PackageStorePath
    foreach ($path in $store, $local, ([IO.Path]::GetTempPath()), ([Environment]::SystemDirectory)) {
        $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($path))
        if ($drive.DriveType -ne 'Fixed' -or $drive.AvailableFreeSpace -lt 256MB) {
            throw "Need a fixed volume with at least 256 MiB available for $path"
        }
    }
}

function Restore-GlassSettings($Package, $Source, $Hash) {
    $existing = Get-GlassSettings $Package
    if ($existing -and $existing.Hash) {
        if ($existing.Hash -eq $Hash) { return }
        throw 'Settings already exist. Preserving both copies for review.'
    }
    if (-not $Hash) { return }
    $dir = Join-Path $local "Packages\$($Package.PackageFamilyName)\LocalState"
    Assert-GlassPath $dir
    [void][IO.Directory]::CreateDirectory($dir)
    $pending = Join-Path $dir "settings.$PID.tmp"
    Copy-GlassVerified $Source $pending $Hash
    [IO.File]::Move($pending, (Join-Path $dir 'settings.json'))
    if ((Get-GlassSettings $Package).Hash -ne $Hash) { throw 'Settings restoration could not be verified.' }
}

function Restore-GlassPhotos($Package, [string]$Folder, [string]$Hash) {
    if (-not $Hash) { return }
    $dir = Join-Path $local "Packages\$($Package.PackageFamilyName)\LocalState"
    $target = Join-Path $dir 'news-photos.cache'
    Assert-GlassPath $target
    if (Test-Path -LiteralPath $target) {
        if ((Get-FileHash -LiteralPath $target).Hash -eq $Hash) { return }
        throw 'Different newspaper pictures already exist. Preserving both copies.'
    }
    [void][IO.Directory]::CreateDirectory($dir)
    $pending = Join-Path $dir "news-photos.$PID.tmp"
    Copy-GlassVerified (Join-Path $Folder 'news-photos.cache') $pending $Hash
    [IO.File]::Move($pending, $target)
    Assert-GlassPhotos $target
}

function Read-GlassTrial([string]$Path, [string]$Hash, [string]$PhotosHash) {
    if (-not $Hash -or $Path -cnotmatch '\\desktop-[a-zA-Z0-9-]+\\preferences\\settings\.json$') {
        throw 'First install requires an explicit desktop trial preferences path and digest for import.'
    }
    Open-GlassInput $Path $Hash 1MB
    [void](Read-GlassSettings $Path)
    $files = [ordered]@{}
    if ($PhotosHash) {
        $photos = Join-Path (Split-Path -Parent $Path) 'news-photos.cache'
        Open-GlassInput $photos $PhotosHash 8000000
        Assert-GlassPhotos $photos
        $files['news-photos.cache'] = $PhotosHash
    }
    [pscustomobject]@{ Path = $Path; Hash = $Hash; Pending = $files }
}

function Write-GlassStage([string]$Name) {
    $log = Join-Path $destination 'Progress.log'
    $stream = [IO.File]::Open($log, 'Append', 'Write', 'Read')
    try {
        $line = [Text.Encoding]::ASCII.GetBytes($Name + [Environment]::NewLine)
        $stream.Write($line, 0, $line.Length)
        $stream.Flush($true)
    } finally { $stream.Dispose() }
}

function Test-GlassTransaction($Backup, $Command) {
    $record = $Backup.Record
    if ($record.Format -ne 2) { throw 'This check requires a version 2 snapshot record.' }
    $progress = Join-Path $Backup.Folder 'Progress.log'
    $complete = Join-Path $Backup.Folder 'Completed.txt'
    $proof = Join-Path $Backup.Folder 'RestorePoint.txt'
    foreach ($file in $progress, $complete, $proof) { Assert-GlassPath $file }
    $stage = if (Test-Path -LiteralPath $progress) { Get-Content -LiteralPath $progress -Tail 1 } else { 'Backup' }
    $finished = Test-Path -LiteralPath $complete -PathType Leaf
    if ($finished -and ($stage -ne 'Postchecks' -or
        (Get-Content -LiteralPath $complete -Raw).Trim() -ne "$($record.Operation) complete")) {
        throw 'Inconsistent completion markers.'
    }
    if ((Get-ItemPropertyValue -LiteralPath $shellKey -Name Shell) -cne $record.ExplorerShell) {
        throw 'The Windows shell setting no longer matches the recorded baseline.'
    }
    $point = if ($record.PSObject.Properties['SkipRestorePoint'] -and $record.SkipRestorePoint) { 'Skipped' } else { 'NotRequired' }
    if ($record.RequiresPoint) {
        $point = 'Missing'
        if (Test-Path -LiteralPath $proof -PathType Leaf) {
            $line = (Get-Content -LiteralPath $proof -Raw).Trim()
            if ($line -cnotmatch "^Glass $($record.Id) ([1-9][0-9]{0,7})$") { throw 'Invalid restore-point record.' }
            $sequence = [int]$Matches[1]
            $point = 'Recorded'
            if ($VerifyPoint -and $Command.ShouldProcess('Windows System Restore', 'Confirm recorded point under UAC')) {
                $manual = if ($record.PSObject.Properties['ManualPointRecord']) { [long]$record.ManualPointRecord } else { 0 }
                $observed = Invoke-GlassCheckpoint $Snapshot Verify $sequence $record.CreatedUtcTicks $manual
                if ($observed -ne $sequence) { throw 'Restore point sequence mismatch.' }
                $point = 'Verified'
            }
        } elseif ($finished -or $stage -notin 'Backup','Checkpoint') { throw 'Missing pre-install restore-point record.' }
    }
    if ($VerifyPoint -and $point -in 'NotRequired','Skipped','Missing') { throw 'No recorded restore point to verify.' }
    $expected = $current
    if ($record.Operation -eq 'Rollback') {
        $origin = Join-Path $recovery (([guid]$record.Source).ToString('N'))
        $expected = Read-GlassRelease $origin $record.Target
        if ($record.RestoreHash) { Open-GlassInput (Join-Path $origin 'settings.json') $record.RestoreHash 1MB }
    }
    $registration = 'Absent'
    if ($installed) {
        Assert-GlassClosed $installed
        if ([version]$installed.Version -eq [version]$expected.Data.Version) {
            Assert-GlassRegistration $installed $expected
            $registration = 'Target'
        } elseif ($Backup.Previous) {
            Assert-GlassRegistration $installed $Backup.Previous
            $registration = 'Previous'
        } else { throw 'Unexpected package version after deployment.' }
    }
    if ($finished -and $record.Operation -eq 'Remove') {
        if ($installed -or (Get-GlassSettings ([pscustomobject]@{ PackageFamilyName = $record.Family }))) {
            throw 'Registration or packaged settings survived removal.'
        }
        Assert-GlassClosed $record
        if (Get-StartApps | Where-Object { $_.AppID -eq "$($record.Family)!Glass" }) {
            throw 'The Glass Start entry still exists. Recheck after Windows refreshes its index.'
        }
    } elseif ($finished) {
        if ($registration -ne 'Target') { throw 'Target release is missing.' }
        $settings = Get-GlassSettings $installed
        $actual = if ($settings) { $settings.Hash }
        $wanted = if ($record.Operation -eq 'Rollback') { $record.RestoreHash } else { $record.Settings }
        if ($actual -ne $wanted) { throw 'Preferences no longer match the expected snapshot.' }
    }
    $operation = if ($record.Operation -eq 'Install' -and $record.Before) { 'Upgrade' } else { $record.Operation }
    [pscustomobject]@{
        Operation = $operation; Completed = $finished; LastStage = $stage
        Registration = $registration; RestorePoint = $point; Snapshot = $record.Id
        CreatedUtcTicks = $record.CreatedUtcTicks
        PreferencesBackedUp = [bool]$record.Settings; NotesBackedUp = [bool]$record.Notes
    }
}

$resume = $false
$canRevert = $false
$settings = $null
try {
    if ($CloseForRemoval -and $Action -ne 'Remove') { throw 'Only Remove accepts CloseForRemoval.' }
    if ($WhenIdle -and !$InAppUpdate) { throw 'WhenIdle requires an in-app update.' }
    if ($InAppUpdate -and ($Action -ne 'Install' -or !$Restart -or $EnableAdminClose -or
        !$PreviousRelease -or !$PreviousHash -or $TrialSettings -or $TrialSettingsHash -or $TrialPhotosHash)) {
        throw 'An in-app update requires an installed release and its recovery kit.'
    }
    Assert-GlassPlatform
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    Assert-GlassPath $recovery
    $current = Read-GlassRelease $PSScriptRoot $ReleaseHash
    Open-GlassInput $PSCommandPath $current.Data.Controller 128KB $current.Data.Signer
    $installed = Get-GlassRegistration
    Assert-GlassCheckpointOptions $Action $installed $ManualPointRecord $SkipRestorePoint.IsPresent
    $signInPlan = Get-GlassSignInPlan $PSBoundParameters $installed $current.Data
    if ($Action -in 'EnableClose','DisableClose') {
        Invoke-GlassClosePlan $installed $current $PSBoundParameters $PSCmdlet
        return
    }
    if ($EnableAdminClose -and ($Action -ne 'Install' -or !(Test-GlassCloseSupport $current))) {
        throw 'EnableAdminClose requires installation or update of a supported Glass version.'
    }
    if ($Restart -and ($Action -ne 'Install' -or -not $installed)) {
        throw 'Restart is only available for an installed Glass upgrade.'
    }
    if ($RemoveCodex -or $CodexHash) {
        if ($Action -ne 'Remove' -or -not $RemoveCodex -or -not $CodexHash) {
            throw 'Use both -RemoveCodex and -CodexHash only with Remove.'
        }
        $codexHome = $env:CODEX_HOME
        $helper = Get-GlassCodex $codexHome $CodexHash
        if ($installed -and !$helper) { throw 'The selected Codex helper is no longer present. Review uninstall again with the option off.' }
    }
    $trial = $null
    if ($TrialSettings -or $TrialSettingsHash -or $TrialPhotosHash) {
        if ($Action -ne 'Install' -or $installed) { throw 'Trial import is only available during first install.' }
        $trial = Read-GlassTrial $TrialSettings $TrialSettingsHash $TrialPhotosHash
    }
    $previous = $null
    $target = $current
    $restoreFile = $null
    $restoreHash = $null
    $remove = $false
    $install = $false
    $initialName = if ($installed) { $installed.PackageFullName }
    $shellKey = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    if ($VerifyPoint -and $Action -ne 'Verify') { throw 'Only Verify accepts VerifyPoint.' }
    if ($Action -eq 'Verify') {
        if (-not $Snapshot -or -not $SnapshotHash) { throw 'Supply the recovery ID and trusted snapshot hash.' }
        Test-GlassTransaction (Read-GlassSnapshot $Snapshot $SnapshotHash) $PSCmdlet
        return
    }
    if ($Action -eq 'Inspect') {
        if ($installed) { Assert-GlassRegistration $installed $current }
        [pscustomobject]@{ Package = $current.Data; Registered = $initialName; BackupRoot = $recovery }
        return
    }

    if (!$Restart -and !$CloseForRemoval) { Assert-GlassClosed $installed }
    if ($Action -ne 'Rollback' -and ($PSBoundParameters.ContainsKey('Snapshot') -or $SnapshotHash)) { throw 'Only rollback accepts a snapshot.' }
    if (($Action -ne 'Install' -or -not $installed) -and ($PreviousRelease -or $PreviousHash)) {
        throw 'Specify the previous release only when upgrading an installed version.'
    }
    switch ($Action) {
        'Install' {
            if ($installed) {
                if (-not $PreviousRelease -or -not $PreviousHash) { throw 'Updates require the previous signed release and its trusted hash.' }
                $previous = Read-GlassRelease $PreviousRelease $PreviousHash
                Assert-GlassRegistration $installed $previous
                Assert-GlassUpgrade $previous $current
            }
            $install = $true
        }
        'Remove' {
            if (-not $installed) {
                if ($CloseForRemoval) { throw 'Glass is no longer installed for this account.' }
                Write-Host 'The package is absent for this user.'
                if ($RemoveCodex -and $helper -and $PSCmdlet.ShouldProcess($helper.Hooks, 'Remove Glass Codex hooks and helper')) {
                    Remove-GlassCodex $codexHome $CodexHash
                }
                return
            }
            if ([version]$installed.Version -ne [version]$current.Data.Version) { throw 'Use the release matching the installed version.' }
            $previous = $current
            $remove = $true
        }
        'Rollback' {
            if (-not $Snapshot -or -not $SnapshotHash) { throw 'Rollback requires a snapshot ID and independently retained record hash.' }
            $backup = Read-GlassSnapshot $Snapshot $SnapshotHash
            if (-not $backup.Previous) { throw 'This is a first-install snapshot. Use Remove.' }
            $target = $backup.Previous
            $restoreHash = $backup.Record.Settings
            if ($restoreHash) {
                $restoreFile = $backup.Settings
                [void](Read-GlassSettings $restoreFile)
            }
            if ($installed -and [version]$installed.Version -eq [version]$target.Data.Version) {
                Assert-GlassRegistration $installed $target
                $previous = $target
            } else {
                if ($installed) {
                    if ([version]$installed.Version -ne [version]$current.Data.Version) { throw 'A different version is installed.' }
                    $previous = $current
                    $remove = $true
                }
                $install = $true
            }
        }
    }

    if ($remove) { Assert-GlassRegistration $installed $previous }
    $retireClose = ($remove -or $install) -and (Test-GlassCloseSupport $previous)
    $requiresPoint = Test-GlassCheckpointRequired $Action $install $previous $SkipRestorePoint.IsPresent
    if ($Restart) {
        if (-not (Get-Command Add-AppxPackage).Parameters.ContainsKey('ForceUpdateFromAnyVersion')) {
            throw 'Windows does not support in-place recovery.'
        }
        [void](Get-GlassReadyDesktop $installed)
        $plan = "Back up, update to $($current.Data.Version) and restart Glass"
        $plan += $signInPlan
        if ($retireClose) { $plan += ' and retire any previous administrator close permission' }
        if ($EnableAdminClose) { $plan += ' and request administrator close permission' }
        if (-not $PSCmdlet.ShouldProcess($initialName, $plan)) { return }
        Lock-GlassDeployment
        Assert-GlassRegistration (Get-GlassRegistration) $previous
        # The user may have returned while the kit was being verified.
        if ($WhenIdle -and ![Glass.Update.Desktop]::Idle()) { throw 'BUSY' }
        $resume = $true
        Stop-GlassDesktop $installed
    } elseif ($CloseForRemoval) {
        if (!(Invoke-GlassRemovalExit $installed $previous $PSCmdlet)) { return }
    }
    $settings = Get-GlassSettings $installed
    if (-not $installed) {
        $leftovers = Get-ChildItem -LiteralPath (Join-Path $local 'Packages') -Directory -Filter 'Glass.Desktop_*'
        foreach ($entry in $leftovers) {
            if (Get-GlassSettings ([pscustomobject]@{ PackageFamilyName = $entry.Name })) {
                throw 'Found settings without a registered package. Preserve these files before proceeding.'
            }
        }
    }
    if ($Action -eq 'Rollback' -and -not $install -and $settings -and $settings.Hash) {
        if ($settings.Hash -ne $restoreHash) { throw 'The previous version is registered with different settings. Both copies have been retained.' }
        Write-Host 'The previous release and settings are already present.'
        return
    }
    $transaction = [guid]::NewGuid()
    $destination = Join-Path $recovery $transaction.ToString('N')
    $summary = "$Action Glass $($target.Data.Version) for $($user.Name)"
    if ($remove) { $summary += " and remove $initialName" }
    if ($RemoveCodex -and $helper) { $summary += " and remove Glass Codex helper and $($helper.Hooks)" }
    if ($requiresPoint) { $summary += ' after a verified restore point' }
    if ($SkipRestorePoint) { $summary += ' without a Windows restore point' }
    $summary += $signInPlan
    if ($ManualPointRecord) { $summary += " from manual System Restore event $ManualPointRecord" }
    if ($trial) { $summary += " with a copy of $TrialSettings" }
    if ($retireClose) { $summary += ' and retire any previous administrator close permission' }
    if ($EnableAdminClose) { $summary += ' and request administrator close permission' }
    if (!$Restart -and !$CloseForRemoval) {
        if (-not $PSCmdlet.ShouldProcess($summary, 'Back up and apply changes')) { return }
        Lock-GlassDeployment
    }
    $shellBefore = Get-ItemPropertyValue -LiteralPath $shellKey -Name Shell
    if ($trial) { Save-GlassSnapshot $null $trial }
    else { Save-GlassSnapshot $previous $settings }
    if ($requiresPoint) {
        Write-GlassStage 'Checkpoint'
        $sequence = Invoke-GlassCheckpoint $transaction Create -ManualId $ManualPointRecord
        "Glass $($transaction.ToString('N')) $sequence" | Out-File -LiteralPath (Join-Path $destination 'RestorePoint.txt') -Encoding UTF8 -NoClobber
    }

    # An update changes the protected MSIX path. Retire a previous binding
    # while its signed executable can still be verified and run.
    if ($retireClose) {
        try { Set-GlassClosePermission $previous $false }
        catch {
            throw "Setup stopped before changing Glass. Could not retire the previous close permission. $($_.Exception.GetBaseException().Message)"
        }
    }
    # Recheck after confirmation and UAC. Do not force-close apps or force a downgrade.
    $check = Get-GlassRegistration
    Assert-GlassClosed $check
    $name = if ($check) { $check.PackageFullName }
    $latest = Get-GlassSettings $check
    if ($name -ne $initialName -or [bool]$latest -ne [bool]$settings -or
        ($latest -and (ConvertTo-Json $latest -Compress) -cne (ConvertTo-Json $settings -Compress))) {
        throw 'Registration or preferences changed during preflight.'
    }
    if ($remove) {
        if ($RemoveCodex -and $helper -and !(Get-GlassCodex $codexHome $CodexHash)) {
            throw 'The Codex helper disappeared after review. Glass has not been uninstalled.'
        }
        Write-GlassStage 'Removing'
        Remove-AppxPackage -Package $initialName
        if (Get-GlassRegistration) { throw 'Glass is still registered. Inspect Windows deployment status.' }
        if ($RemoveCodex -and $helper) {
            Write-GlassStage 'RemovingCodex'
            try { Remove-GlassCodex $codexHome $CodexHash }
            catch { throw "Glass was uninstalled. Codex cleanup could not be verified. Keep the recovery kit and check the helper before retrying. $($_.Exception.Message)" }
        }
    }
    if ($install) {
        Write-GlassStage 'Installing'
        $canRevert = $Restart
        Add-AppxPackage -Path $target.Path
    }
    if ($Action -ne 'Remove') {
        $final = Get-GlassRegistration
        Assert-GlassRegistration $final $target
        Assert-GlassClosed $final
        if ($trial) {
            Write-GlassStage 'ImportingTrial'
            Restore-GlassSettings $final (Join-Path $destination 'settings.json') $trial.Hash
            Restore-GlassPhotos $final $destination $TrialPhotosHash
        } elseif ($Action -eq 'Rollback') {
            Write-GlassStage 'RestoringSettings'
            Restore-GlassSettings $final $restoreFile $restoreHash
            if ($backup.Record.Pending -and $backup.Record.Pending.PSObject.Properties['news-photos.cache']) {
                Restore-GlassPhotos $final $backup.Folder $backup.Record.Pending.'news-photos.cache'
            }
        } elseif ($previous -and (ConvertTo-Json (Get-GlassSettings $final) -Compress) -cne (ConvertTo-Json $settings -Compress)) {
            throw 'Settings or cached files changed during the update. Retain the snapshot for recovery.'
        }
    }
    Write-GlassStage 'Postchecks'
    if ((Get-ItemPropertyValue -LiteralPath $shellKey -Name Shell) -cne $shellBefore) {
        throw 'The Windows shell setting changed unexpectedly. Inspect before continuing.'
    }
    if ($Restart) {
        Start-GlassDesktop $final
        $resume = $false
        Write-Host "Verified updated Glass $($final.Version) and desktop handoff."
    }
    "$Action complete" | Out-File -LiteralPath (Join-Path $destination 'Completed.txt') -Encoding UTF8 -NoClobber
    if ($signInPlan) { Set-GlassSignInAfterInstall $final $EnableSignIn.IsPresent }
    if ($EnableAdminClose) { Enable-GlassCloseAfterInstall $target }
    if (-not $Restart) { Write-Host "Verified $Action for this user. The Glass desktop remains closed." }
} catch {
    if ($resume) {
        try { Restore-GlassUpdate $previous $current $settings $canRevert }
        catch { Write-Warning "Automatic recovery stopped safely: $($_.Exception.Message)" }
    }
    throw
} finally {
    foreach ($stream in $streams) { $stream.Dispose() }
    $user.Dispose()
}
