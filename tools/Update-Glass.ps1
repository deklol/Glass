#Requires -Version 5.1
#Requires -PSEdition Desktop
# Only -Publish writes to GitHub. Only a version-pinned -AppApply can restart Glass.
[CmdletBinding(DefaultParameterSetName='Check', SupportsShouldProcess)]
param(
    [Parameter(ParameterSetName='Check')][switch]$Check,
    [Parameter(Mandatory,ParameterSetName='AppCheck')][switch]$AppCheck,
    [Parameter(Mandatory,ParameterSetName='AppManage')][switch]$AppManage,
    [Parameter(Mandatory,ParameterSetName='AppStage')][switch]$AppStage,
    [Parameter(Mandatory,ParameterSetName='AppReview')][switch]$AppReview,
    [Parameter(Mandatory,ParameterSetName='AppApply')][switch]$AppApply,
    [Parameter(Mandatory,ParameterSetName='AppReview')]
    [Parameter(Mandatory,ParameterSetName='AppApply')][string]$ExpectedVersion,
    [Parameter(ParameterSetName='AppApply')][switch]$WhenIdle,
    [Parameter(Mandatory,ParameterSetName='Download')][switch]$Download,
    [Parameter(ParameterSetName='Download')][string]$Destination = [Environment]::GetFolderPath('LocalApplicationData'),
    [Parameter(Mandatory,ParameterSetName='Publish')][string]$Publish,
    [Parameter(Mandatory,ParameterSetName='Publish')][ValidatePattern('^[a-f0-9]{64}$')][string]$ZipHash,
    [Parameter(Mandatory,ParameterSetName='Publish')][ValidatePattern('^[a-f0-9]{40}$')][string]$Thumbprint
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = 'deklol/Glass'
$root = Split-Path -Parent $PSScriptRoot
$maxZip = 68MB
$appMode = $PSCmdlet.ParameterSetName -like 'App*'
$github = 'gh.exe'

if ($appMode) {
    # Never evaluate functions from a download or an unpackaged checkout in app mode.
    try {
        $package = @(Get-AppxPackage -Name Glass.Desktop)
        if ($package.Count -ne 1 -or $package[0].IsDevelopmentMode -or $package[0].InstallLocation -ne $root -or
            ![Environment]::Is64BitProcess -or !($AppCheck -or $AppStage -or $AppApply -or $AppReview -or $AppManage)) { throw 'VERIFY' }
        $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
        try {
            if ([Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
                throw 'VERIFY'
            }
        } finally { $identity.Dispose() }
        $signer = Get-AuthenticodeSignature -LiteralPath (Join-Path $root 'glass.exe')
        if ($signer.Status -ne 'Valid' -or $signer.SignerCertificate.Subject -cne $package[0].Publisher) { throw 'VERIFY' }
        foreach ($path in $PSCommandPath, (Join-Path $root 'packaging\Manage-Glass.ps1'), (Join-Path $root 'packaging\Setup-Glass.ps1')) {
            $signature = Get-AuthenticodeSignature -LiteralPath $path
            if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $signer.SignerCertificate.Thumbprint) {
                throw 'VERIFY'
            }
        }
    } catch { Write-Output 'GLASS VERIFY'; exit 1 }
}

# Import validators from the trusted checkout or installed package only.
$checks = 'Assert-GlassPath','Open-GlassInput','Read-GlassRelease','Assert-GlassStartup','Assert-GlassHelper',
    'Assert-SetupFolder','Assert-SetupSignature','Get-SetupPin','Open-SetupKit','Get-SetupArguments','Get-SetupReceipt',
    'Assert-GlassRegistration','Get-GlassCloseTask','Assert-GlassCloseTask'
foreach ($file in 'Manage-Glass.ps1','Setup-Glass.ps1') {
    $errors = $null
    $ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $root "packaging\$file"),[ref]$null,[ref]$errors)
    if ($errors.Count) { throw $errors[0] }
    foreach ($item in $ast.EndBlock.Statements) {
        if ($item -is [Management.Automation.Language.FunctionDefinitionAst] -and $item.Name -in $checks) {
            . ([scriptblock]::Create($item.Extent.Text))
        }
    }
}

function Invoke-GlassGitHub {
    try {
        $result = & $github @args
        if ($LASTEXITCODE) { throw 'GitHub CLI failed. Check your sign-in and access to the private repository.' }
    } catch {
        if ($appMode) { throw 'ACCESS' }
        throw
    }
    $result
}

function Get-GlassApi([string]$Path) {
    Invoke-GlassGitHub api --hostname github.com "repos/$repo$Path" @args | ConvertFrom-Json
}

function Assert-PrivateGlass {
    $remote = Get-GlassApi ''
    if ($remote.full_name -cne $repo -or $remote.private -ne $true -or $remote.archived) {
        throw 'Expected the active private Glass repository on github.com.'
    }
}

function Get-GlassVersion([string]$Tag) {
    if ($Tag -cnotmatch '^v([0-9]+\.[0-9]+\.[0-9]+)$') { throw 'Expected a stable Glass version tag.' }
    $version = [version]"$($Matches[1]).0"
    if ("v$($version.ToString(3))" -cne $Tag -or [math]::Max($version.Major,[math]::Max($version.Minor,$version.Build)) -gt 65535) {
        throw 'Invalid MSIX version.'
    }
    $version
}

function Get-GlassAsset($Release, [bool]$Draft) {
    $version = Get-GlassVersion $Release.tag_name
    $file = "Glass-$($version.ToString(3))-Windows-x64.zip"
    if ($Release.draft -ne $Draft -or $Release.prerelease -or $Release.assets.Count -ne 1) {
        throw 'Unexpected release status or asset count.'
    }
    $asset = $Release.assets[0]
    if ($asset.name -cne $file -or $asset.state -cne 'uploaded' -or $asset.size -le 0 -or
        $asset.size -gt $maxZip -or $asset.digest -notmatch '^sha256:([a-f0-9]{64})$') {
        throw 'Missing or invalid Windows x64 kit, size or GitHub checksum.'
    }
    [pscustomobject]@{Tag=$Release.tag_name; Version=$version; File=$file; Size=$asset.size; Hash=$Matches[1]}
}

function Get-GlassInstall {
    $installed = @(Get-AppxPackage -Name Glass.Desktop)
    if ($installed.Count -ne 1 -or $installed[0].IsDevelopmentMode -or
        $installed[0].Status -ne 'Ok' -or $installed[0].Architecture -ne 'X64') {
        throw 'Updates require a healthy, installed x64 Glass package for this account.'
    }
    $package = $installed[0]
    $path = Join-Path $package.InstallLocation 'glass.exe'
    Assert-GlassPath $path
    $signature = Get-AuthenticodeSignature -LiteralPath $path
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -cne $package.Publisher) {
        throw 'Cannot verify the installed Glass signer.'
    }
    [pscustomobject]@{Version=[version]$package.Version; Signer=$signature.SignerCertificate.Thumbprint; Publisher=$package.Publisher; Package=$package}
}

function Get-GlassTags([switch]$Stable) {
    $query = if ($Stable) { '.[] | select(.draft == false and .prerelease == false) | .tag_name' } else { '.[].tag_name' }
    Invoke-GlassGitHub api --hostname github.com "repos/$repo/releases" --paginate --jq $query |
        # Companion downloads live on their own tag. Keep validating every
        # other version, including draft update releases, before publishing.
        Where-Object { ![string]::IsNullOrWhiteSpace($_) -and $_ -cnotmatch '^downloads-v[0-9]+\.[0-9]+\.[0-9]+$' }
}

function Get-GlassLatest {
    # Avoid paging through every historical tag on every successful check.
    # The fallback distinguishes an empty release list from a failed request.
    try { $release = Get-GlassApi '/releases/latest' }
    catch {
        if (!(Get-GlassTags -Stable)) { return }
        throw
    }
    Get-GlassPublishedAsset $release
}

function Get-GlassReleaseAsset([string]$Path) {
    Get-GlassPublishedAsset (Get-GlassApi $Path)
}

function Get-GlassPublishedAsset($Release) {
    $asset = Get-GlassAsset $release $false
    if ($release.target_commitish -cnotmatch '^[0-9a-f]{40}$' -or
        (Get-GlassApi "/git/ref/tags/$($asset.Tag)").object.sha -cne $release.target_commitish) {
        throw 'The release does not point to the expected Glass commit.'
    }
    $asset
}

function New-GlassScratch([string]$Folder) {
    Assert-SetupFolder $Folder
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Folder))
    if ($drive.AvailableFreeSpace -lt 160MB) { throw 'Allow 160 MiB free for the ZIP and extracted kit.' }
    $path = Join-Path $Folder ('.Glass-' + [guid]::NewGuid().ToString('N') + '.partial')
    # Even a -WhatIf publishing rehearsal verifies the ZIP in an isolated folder.
    (New-Item -ItemType Directory -Path $path -WhatIf:$false -Confirm:$false -ErrorAction Stop).FullName
}

function Clear-GlassScratch([string]$Path, $Files) {
    # Only paths created during this call. Never recurse or follow a link.
    Assert-SetupFolder $Path
    foreach ($file in $Files) {
        if ([IO.Path]::GetDirectoryName($file) -cne $Path) { throw 'Unexpected temporary path.' }
        Assert-GlassPath $file
        [IO.File]::Delete($file)
    }
    [IO.Directory]::Delete($Path)
}

function Expand-GlassKit([IO.Stream]$Archive, [string]$Folder, $Files) {
    $limits = @{
        'GlassSetup.exe'=1MB; 'Release.json'=16KB; 'accounts.html'=1MB; 'Glass.msix'=64MB
        'Setup-Glass.ps1'=128KB; 'Manage-Glass.ps1'=128KB; 'New-GlassRestorePoint.ps1'=128KB; 'Test-GlassDeployment.ps1'=128KB
    }
    $Archive.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($Archive,'Read',$true)
    try {
        if ($zip.Entries.Count -ne $limits.Count) { throw 'Unexpected number of ZIP entries.' }
        $buffer = [byte[]]::new(64KB)
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName
            if ($name -cnotin $limits.Keys -or $entry.Length -lt 1 -or $entry.Length -gt $limits[$name]) {
                throw 'Unexpected, duplicate or oversized ZIP entry.'
            }
            $limits.Remove($name)
            $path = Join-Path $Folder $name
            Assert-SetupFolder $Folder
            $output = [IO.File]::Open($path,'CreateNew','Write','None')
            $Files.Add($path)
            try {
                $inputFile = $entry.Open()
                try {
                    while (($count = $inputFile.Read($buffer,0,$buffer.Length)) -gt 0) {
                        if ($output.Length + $count -gt $entry.Length) { throw 'ZIP data exceeds its declared size.' }
                        $output.Write($buffer,0,$count)
                    }
                    if ($output.Length -ne $entry.Length) { throw 'Incomplete ZIP entry.' }
                } finally { $inputFile.Dispose() }
            } finally { $output.Dispose() }
        }
    } finally { $zip.Dispose() }
}

function Assert-GlassArchive([IO.Stream]$Archive, [string]$Hash) {
    if ($Archive.Length -gt $maxZip -or (Get-FileHash -InputStream $Archive).Hash -ne $Hash) {
        throw 'ZIP checksum or size mismatch.'
    }
}

function Read-GlassKit([IO.Stream]$Archive, [string]$Hash, [string]$Signer, [string]$Folder, $Files) {
    Assert-GlassArchive $Archive $Hash
    Expand-GlassKit $Archive $Folder $Files
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try { (Open-GlassKit $Folder $Signer $streams).Data }
    finally { foreach ($stream in $streams) { $stream.Dispose() } }
}

# Keep verified files locked until the caller finishes, including the controller handoff.
function Open-GlassKit([string]$Folder, [string]$Signer, $Streams) {
    Assert-SetupFolder $Folder
    $launcher = Join-Path $Folder 'GlassSetup.exe'
    Assert-GlassPath $launcher
    $streams.Add([IO.File]::OpenRead($launcher))
    $pin = Get-SetupPin $launcher $Signer
    $record = Open-SetupKit $Folder $pin $Signer $streams
    Open-GlassInput (Join-Path $Folder 'Test-GlassDeployment.ps1') $record.Rehearsal 128KB $Signer
    $kit = Read-GlassRelease $Folder $pin
    $msix = [IO.Compression.ZipFile]::OpenRead($kit.Path)
    try {
        $guide = $msix.GetEntry('accounts.html')
        if (!$guide -or $guide.Length -gt 1MB) { throw 'Missing or oversized account guide.' }
        $reader = $guide.Open()
        try { Open-GlassInput (Join-Path $Folder 'accounts.html') (Get-FileHash -InputStream $reader).Hash 1MB }
        finally { $reader.Dispose() }
    } finally { $msix.Dispose() }
    $kit
}

function Save-GlassUpdate($Asset, $Installed, [string]$Parent, [switch]$Recovery, [switch]$KeepArchive) {
    if ($Recovery) {
        if ($Asset.Version -ne $Installed.Version) { throw 'Recovery must match the installed version.' }
    } elseif ($Asset.Version -le $Installed.Version) { throw 'Only a newer release can be staged.' }
    $target = Join-Path $Parent "Glass-$($Asset.Version.ToString(3))"
    Assert-GlassPath $target
    if (Test-Path -LiteralPath $target) { throw "The destination already exists. Choose another folder. $target" }
    $scratch = New-GlassScratch $Parent
    $files = [Collections.Generic.List[string]]::new()
    try {
        $archive = Join-Path $scratch $Asset.File
        $files.Add($archive)
        $null = Invoke-GlassGitHub release download $Asset.Tag --repo "github.com/$repo" --pattern $Asset.File --dir $scratch
        Assert-GlassPath $archive
        $stream = [IO.File]::OpenRead($archive)
        try {
            if ($stream.Length -ne $Asset.Size) { throw 'Downloaded size mismatch.' }
            $record = Read-GlassKit $stream $Asset.Hash $Installed.Signer $scratch $files
            if ($record.Publisher -cne $Installed.Publisher -or [version]$record.Version -ne $Asset.Version) {
                throw 'The signed publisher or package version differs from the expected update.'
            }
        } finally { $stream.Dispose() }
        Assert-SetupFolder $scratch
        Assert-GlassPath $archive
        if (!$KeepArchive) { [IO.File]::Delete($archive) }
        [IO.Directory]::Move($scratch,$target)
        $scratch = $null
        Write-Output "Verified $target\GlassSetup.exe" 'Open it when ready. Setup checks for a backup before updating.'
    } finally { if ($scratch) { Clear-GlassScratch $scratch $files } }
}

function Get-GlassGitHubClient {
    $path = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'GitHub CLI\gh.exe'
    Assert-GlassPath $path
    $signature = Get-AuthenticodeSignature -LiteralPath $path
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -cnotmatch '(?:^|, )O="GitHub, Inc\."(?:,|$)') {
        throw 'CLI'
    }
    $path
}

function Assert-GlassDetached {
    # A PowerShell child with the Glass package identity can block its own replacement.
    if (!('Glass.Update.Identity' -as [type])) {
        Add-Type -Namespace Glass.Update -Name Identity -MemberDefinition @'
        [System.Runtime.InteropServices.DllImport("kernel32.dll", ExactSpelling=true)]
        public static extern int GetCurrentPackageFullName(ref uint length, IntPtr name);
'@
    }
    [uint32]$length = 0
    if ([Glass.Update.Identity]::GetCurrentPackageFullName([ref]$length, [IntPtr]::Zero) -ne 15700) {
        throw 'ATTACHED' # Require APPMODEL_ERROR_NO_PACKAGE.
    }
}

function Test-GlassCloseInstalled($Installed) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try {
        [bool](Get-GlassCloseTask $identity.User.Value (Join-Path $Installed.Package.InstallLocation 'glass-close.exe'))
    } finally { $identity.Dispose() }
}

function Get-GlassArchivePin($Asset, [string]$Path) {
    Assert-GlassPath $path
    $archive = [IO.File]::OpenRead($path)
    try {
        if ($archive.Length -ne $Asset.Size) { throw 'VERIFY' }
        Assert-GlassArchive $archive $Asset.Hash
        $archive.Position = 0
        $zip = [IO.Compression.ZipArchive]::new($archive, 'Read', $true)
        try {
            $record = $zip.GetEntry('Release.json')
            if (!$record -or $record.Length -gt 16KB) { throw 'VERIFY' }
            $reader = $record.Open()
            try { (Get-FileHash -InputStream $reader).Hash }
            finally { $reader.Dispose() }
        } finally { $zip.Dispose() }
    } finally { $archive.Dispose() }
}

function Open-GlassStagedKit($Asset, $Installed, [string]$Folder, $Streams, [switch]$Stage) {
    # Rebind the signed launcher and unpacked files to the current release digest.
    $kit = Open-GlassKit $Folder $Installed.Signer $Streams
    if ($kit.Data.Publisher -cne $Installed.Publisher -or [version]$kit.Data.Version -ne $Asset.Version) { throw 'VERIFY' }
    $path = Join-Path $Folder $Asset.File
    Assert-GlassPath $path
    if ($Stage -and !(Test-Path -LiteralPath $path)) {
        # Setup may already have retained an extracted kit. Only add the identical release archive.
        $scratch = New-GlassScratch ([IO.Path]::GetDirectoryName($Folder))
        $incoming = Join-Path $scratch $Asset.File
        try {
            $null = Invoke-GlassGitHub release download $Asset.Tag --repo "github.com/$repo" --pattern $Asset.File --dir $scratch
            if ($kit.Hash -ne (Get-GlassArchivePin $Asset $incoming)) { throw 'VERIFY' }
            [IO.File]::Move($incoming, $path)
        } finally { Clear-GlassScratch $scratch @($incoming) }
    } elseif ($kit.Hash -ne (Get-GlassArchivePin $Asset $path)) { throw 'VERIFY' }
    $kit
}

function Start-GlassSetup([string]$Launcher) {
    $start = [Diagnostics.ProcessStartInfo]::new($Launcher)
    $start.WorkingDirectory = [Environment]::SystemDirectory
    $start.UseShellExecute = $false
    $process = [Diagnostics.Process]::Start($start)
    if (!$process) { throw 'FAILED' }
    $process.Dispose()
}

function Start-VerifiedGlassSetup([string]$Folder, [string]$Version) {
    # Both entry points hold the kit locks through process creation. Block extra
    # libraries and launcher configuration in this user-writable cache.
    $allowed = 'GlassSetup.exe','accounts.html','Release.json','Glass.msix','Setup-Glass.ps1',
        'Manage-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1',"Glass-$Version-Windows-x64.zip"
    foreach ($item in Get-ChildItem -LiteralPath $Folder -Force) {
        if ($item.PSIsContainer -or $item.Name -cnotin $allowed -or $item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'VERIFY'
        }
    }
    Start-GlassSetup (Join-Path $Folder 'GlassSetup.exe')
}

function Open-GlassManagement([string]$Cache) {
    $installed = Get-GlassInstall
    $version = $installed.Version.ToString(3)
    $folder = Join-Path $Cache "Glass-$version"
    Assert-GlassPath $folder
    if (!(Test-Path -LiteralPath $folder -PathType Container)) { throw 'RECOVERY' }
    try { Assert-GlassDetached } catch { throw 'ATTACHED' }
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        $kit = Open-GlassKit $folder $installed.Signer $streams
        Assert-GlassRegistration $installed.Package $kit
        Start-VerifiedGlassSetup $folder $version
        'MANAGE'
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
}

function Open-GlassRecovery($Installed, [string]$Cache, $Streams) {
    $version = $Installed.Version.ToString(3)
    $folder = Join-Path $Cache "Glass-$version"
    $manual = Join-Path ([IO.Path]::GetDirectoryName($Cache)) "Glass-$version"
    if (!(Test-Path -LiteralPath $folder)) {
        if (Test-Path -LiteralPath $manual) { $folder = $manual }
        else {
            $asset = Get-GlassReleaseAsset "/releases/tags/v$version"
            $null = Save-GlassUpdate $asset $Installed $Cache -Recovery
        }
    }
    $previous = Open-GlassKit $folder $Installed.Signer $Streams
    Assert-GlassRegistration $Installed.Package $previous
    @{ Folder=$folder; Hash=$previous.Hash }
}

function Get-GlassApplyOptions([string]$Hash, $Previous, [bool]$IdleOnly) {
    $options = Get-SetupArguments 'Update' $Hash $Previous $true 0
    $options.InAppUpdate = $true
    $options.WhenIdle = $IdleOnly
    $options.Confirm = $false
    $options
}

function Invoke-GlassController([string]$Folder, [string]$Hash, $Previous, [bool]$IdleOnly) {
    $options = Get-GlassApplyOptions $Hash $Previous $IdleOnly
    # Isolate all controller streams from the parent process's disappearing pipe.
    $job = [PowerShell]::Create()
    try {
        [void]$job.AddCommand((Join-Path $Folder 'Manage-Glass.ps1')).AddParameters($options)
        $null = $job.Invoke()
        if ($job.HadErrors) { throw $job.Streams.Error[0] }
        $messages = @($job.Streams.Information | ForEach-Object { $_.MessageData.ToString() })
        $recovery = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Glass.Recovery'
        $null = Get-SetupReceipt $messages $recovery 'Install'
    } catch {
        if ($_.Exception.GetBaseException().Message -ceq 'BUSY') { throw 'BUSY' }
        throw 'FAILED'
    } finally { $job.Dispose() }
}

function Invoke-GlassAppUpdate([string]$Mode, [string]$Expected, [string]$Cache) {
    if ($Mode -eq 'AppManage') { return Open-GlassManagement $Cache }
    Assert-PrivateGlass
    $installed = Get-GlassInstall
    $asset = Get-GlassLatest
    if ($Mode -in 'AppApply','AppReview') {
        if (!$asset -or $asset.Version -le $installed.Version -or $asset.Version -ne (Get-GlassVersion "v$Expected")) {
            throw 'CHANGED'
        }
    } elseif (!$asset -or $asset.Version -le $installed.Version) { return 'CURRENT' }
    $version = $asset.Version.ToString(3)
    if ($Mode -eq 'AppCheck') { return "AVAILABLE $version" }
    Assert-GlassPath $Cache
    $folder = Join-Path $Cache "Glass-$version"
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        if ($Mode -eq 'AppStage') {
            if (Test-Path -LiteralPath $folder) {
                $null = Open-GlassStagedKit $asset $installed $folder $streams -Stage
            } else {
                [void][IO.Directory]::CreateDirectory($Cache)
                $null = Save-GlassUpdate $asset $installed $Cache -KeepArchive
            }
            if (Test-GlassCloseInstalled $installed) { return "REVIEW $version" }
            return "STAGED $version"
        }
        $kit = Open-GlassStagedKit $asset $installed $folder $streams
        if ($Mode -notin 'AppApply','AppReview') { throw 'VERIFY' }
        if ($Mode -eq 'AppApply' -and (Test-GlassCloseInstalled $installed)) { throw 'HELPER' }
        try { Assert-GlassDetached } catch { throw 'ATTACHED' }
        try {
            $previous = Open-GlassRecovery $installed $Cache $streams
        } catch { throw 'RECOVERY' }
        if ($Mode -eq 'AppReview') {
            Start-VerifiedGlassSetup $folder $version
            return "OPENED $version"
        }
        Invoke-GlassController $folder $kit.Hash $previous $WhenIdle.IsPresent
        $after = Get-GlassInstall
        Assert-GlassRegistration $after.Package $kit
        "APPLIED $version"
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
}

function Get-GlassHead {
    $top = git.exe -C $root rev-parse --show-toplevel
    if ($LASTEXITCODE -or [IO.Path]::GetFullPath($top) -ne $root) { throw 'Run from the Glass source repository.' }
    $changes = git.exe -C $root status --porcelain=v1 --untracked-files=normal
    if ($LASTEXITCODE -or $changes) { throw 'Publish from a clean Glass checkout.' }
    $head = git.exe -C $root rev-parse --verify HEAD
    if ($LASTEXITCODE -or $head -cnotmatch '^[0-9a-f]{40}$' -or (Get-GlassApi '/git/ref/heads/main').object.sha -cne $head) {
        throw 'First push the reviewed source commit to the private main branch.'
    }
    $head
}

function Get-GlassFileHash([string]$Path) {
    # Windows PowerShell 5.1's path-based Get-FileHash skips ProviderPath
    # resolution under inherited -WhatIf. Hash an explicit read-only stream.
    Assert-GlassPath $Path
    $stream = [IO.File]::OpenRead($Path)
    try { (Get-FileHash -Algorithm SHA256 -InputStream $stream).Hash }
    finally { $stream.Dispose() }
}

function Assert-GlassUpload($Release, $Id, $Tag, $Sha, $Hash, $Size, [bool]$Draft) {
    $asset = Get-GlassAsset $Release $Draft
    if ($Release.id -ne $Id -or $Release.target_commitish -cne $Sha -or $asset.Tag -cne $Tag -or
        $asset.Hash -ne $Hash -or $asset.Size -ne $Size) {
        throw 'The release, source commit or uploaded ZIP differs from the reviewed build.'
    }
}

function Assert-GlassPublishProfile($Record) {
    # Previous signed kits predate this field. Never promote a manual-only
    # development kit through the release publisher.
    if ($Record.PSObject.Properties['ProviderProfile'] -and
        ($Record.ProviderProfile -isnot [string] -or $Record.ProviderProfile -cnotmatch '\ASD[G-]\z')) {
        throw 'Publishing requires the Spotify and Discord registrations in the signed kit.'
    }
}

function Publish-GlassKit([string]$File, [string]$Hash, [string]$Signer, $Controller) {
    Assert-GlassPath $File
    if ($File.Contains('#')) { throw 'Use a path without GitHub asset label characters.' }
    $head = Get-GlassHead
    $scratch = New-GlassScratch ([IO.Path]::GetDirectoryName($File))
    $files = [Collections.Generic.List[string]]::new()
    $stream = $null
    try {
        $stream = [IO.File]::OpenRead($File)
        $record = Read-GlassKit $stream $Hash $Signer $scratch $files
        Assert-GlassPublishProfile $record
        $version = [version]$record.Version
        $tag = "v$($version.ToString(3))"
        $expected = "Glass-$($version.ToString(3))-Windows-x64.zip"
        $manifest = [xml](Get-Content -Raw -LiteralPath (Join-Path $root 'packaging\AppxManifest.xml'))
        if ($version -ne (Get-GlassVersion $tag) -or $manifest.Package.Identity.Version -ne $record.Version -or
            [IO.Path]::GetFileName($File) -cne $expected -or
            (Get-GlassFileHash (Join-Path $root 'target\release\glass.exe')) -ne $record.SourceExecutable -or
            (Get-GlassFileHash (Join-Path $root 'target\release\glass-close.exe')) -ne $record.SourceCloseHelper -or
            (Get-GlassFileHash (Join-Path $root 'docs\accounts.html')) -ne (Get-GlassFileHash (Join-Path $scratch 'accounts.html'))) {
            throw 'The kit differs from the local version, guide, or reviewed release binaries.'
        }
        foreach ($existing in (Get-GlassTags)) {
            if ((Get-GlassVersion $existing) -ge $version) { throw 'An equal or newer release or draft already exists.' }
        }
        $refs = Invoke-GlassGitHub api --hostname github.com "repos/$repo/git/matching-refs/tags/$tag" --jq '.[].ref'
        if ($refs -contains "refs/tags/$tag") { throw 'The release tag already exists.' }
        if (!$Controller.ShouldProcess("$repo $tag at $head", 'Upload the signed ZIP, verify it and publish the private release')) { return }
        Assert-PrivateGlass
        $notes = "Windows 11 x64. Extract the folder and open GlassSetup.exe. ZIP SHA-256 $Hash. Source $head."
        $draft = Get-GlassApi '/releases' -X POST -f "tag_name=$tag" -f "target_commitish=$head" -F draft=true -f "name=Glass $tag" -f "body=$notes"
        if (!$draft.draft -or $draft.tag_name -cne $tag -or $draft.target_commitish -cne $head -or $draft.assets.Count) {
            throw 'Unexpected draft. No upload attempted.'
        }
        $id = [long]$draft.id
        Assert-PrivateGlass
        $null = Invoke-GlassGitHub release upload $tag $File --repo "github.com/$repo"
        $uploaded = Get-GlassApi "/releases/$id"
        Assert-GlassUpload $uploaded $id $tag $head $Hash $stream.Length $true
        if ((Get-GlassHead) -cne $head) { throw 'Source changed. The release remains a draft.' }
        Assert-PrivateGlass
        $final = Get-GlassApi "/releases/$id" -X PATCH -F draft=false -f make_latest=true
        Assert-GlassUpload $final $id $tag $head $Hash $stream.Length $false
        if ((Get-GlassApi "/git/ref/tags/$tag").object.sha -cne $head -or (Get-GlassApi '/releases/latest').id -ne $id) {
            throw 'The release was published but the tag or latest pointer did not verify. Inspect GitHub before continuing.'
        }
        Write-Output "Published https://github.com/$repo/releases/tag/$tag at $head"
    } finally {
        if ($stream) { $stream.Dispose() }
        Clear-GlassScratch $scratch $files
    }
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.IO.Compression
# Allow the offline test harness to exercise the same functions, with a fake transport.
if ($MyInvocation.InvocationName -eq '.') { return }
if ($appMode) {
    try {
        if (!$AppManage) {
            try { $github = Get-GlassGitHubClient } catch { throw 'CLI' }
            $env:GH_PROMPT_DISABLED = '1'
            $env:GH_NO_UPDATE_NOTIFIER = '1'
            $env:GH_NO_EXTENSION_UPDATE_NOTIFIER = '1'
            $env:GH_PAGER = ''
        }
        $mode = $PSCmdlet.ParameterSetName
        if ($mode -ne 'AppCheck' -and !$PSCmdlet.ShouldProcess($repo, $mode)) { throw 'FAILED' }
        $cache = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Glass.Updates'
        $result = Invoke-GlassAppUpdate $mode $ExpectedVersion $cache
        Write-Output "GLASS $result"
    } catch {
        $code = $_.Exception.Message
        if ($code -cnotin 'CLI','ACCESS','ATTACHED','RECOVERY','CHANGED','HELPER','FAILED','BUSY') { $code = 'VERIFY' }
        Write-Output "GLASS $code"
        exit 1
    }
    return
}
if (!(Get-Command gh.exe -CommandType Application -ErrorAction SilentlyContinue)) {
    throw 'This tool requires GitHub CLI. You can also open Settings > About > View updates in Glass.'
}
Assert-PrivateGlass
if ($PSCmdlet.ParameterSetName -eq 'Publish') {
    Publish-GlassKit $Publish $ZipHash $Thumbprint $PSCmdlet
    return
}
$installed = Get-GlassInstall
$asset = Get-GlassLatest
if (!$asset) { Write-Output 'No stable Glass update has been published yet.'; return }
if ($asset.Version -le $installed.Version) { Write-Output "Glass $($installed.Version) is up to date."; return }
Write-Output "Glass $($asset.Version) is available. Installed $($installed.Version)."
if (!$Download) { Write-Output 'Use -Download to verify and extract it without starting setup.'; return }
if ($PSCmdlet.ShouldProcess($Destination, "Download and verify $($asset.File)")) {
    Save-GlassUpdate $asset $installed $Destination
}
