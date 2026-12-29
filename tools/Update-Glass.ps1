#Requires -Version 5.1
#Requires -PSEdition Desktop
# Only -Publish writes to GitHub. No mode runs the downloaded installer.
[CmdletBinding(DefaultParameterSetName='Check', SupportsShouldProcess)]
param(
    [Parameter(ParameterSetName='Check')][switch]$Check,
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

# Import the same validators as Test-GlassSetup from this trusted checkout.
# Never import or run a script in a release asset.
$checks = 'Assert-GlassPath','Open-GlassInput','Read-GlassRelease','Assert-GlassStartup','Assert-GlassHelper',
    'Assert-SetupFolder','Assert-SetupSignature','Get-SetupPin','Open-SetupKit'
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
    $result = & gh.exe @args
    if ($LASTEXITCODE) { throw 'GitHub CLI failed. Check your sign-in and access to the private repository.' }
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
    [pscustomobject]@{Version=[version]$package.Version; Signer=$signature.SignerCertificate.Thumbprint; Publisher=$package.Publisher}
}

function Get-GlassTags([switch]$Stable) {
    $query = if ($Stable) { '.[] | select(.draft == false and .prerelease == false) | .tag_name' } else { '.[].tag_name' }
    Invoke-GlassGitHub api --hostname github.com "repos/$repo/releases" --paginate --jq $query |
        Where-Object { ![string]::IsNullOrWhiteSpace($_) }
}

function Get-GlassLatest {
    if (!(Get-GlassTags -Stable)) { return }
    $latest = Get-GlassApi '/releases/latest'
    $asset = Get-GlassAsset $latest $false
    if ($latest.target_commitish -cnotmatch '^[0-9a-f]{40}$' -or
        (Get-GlassApi "/git/ref/tags/$($asset.Tag)").object.sha -cne $latest.target_commitish) {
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

function Read-GlassKit([IO.Stream]$Archive, [string]$Hash, [string]$Signer, [string]$Folder, $Files) {
    if ($Archive.Length -gt $maxZip -or (Get-FileHash -InputStream $Archive).Hash -ne $Hash) {
        throw 'ZIP checksum or size mismatch.'
    }
    Expand-GlassKit $Archive $Folder $Files
    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        $launcher = Join-Path $Folder 'GlassSetup.exe'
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
        $record
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
}

function Save-GlassUpdate($Asset, $Installed, [string]$Parent) {
    if ($Asset.Version -le $Installed.Version) { throw 'Only a newer release can be staged.' }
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
        [IO.File]::Delete($archive)
        [IO.Directory]::Move($scratch,$target)
        $scratch = $null
        Write-Output "Verified $target\GlassSetup.exe" 'Open it when ready. Choose the previous kit for recovery and review the update.'
    } finally { if ($scratch) { Clear-GlassScratch $scratch $files } }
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
        $notes = "Windows 11 x64. Keep your previous kit for recovery. ZIP SHA-256 $Hash. Source $head."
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
