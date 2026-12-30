#Requires -Version 5.1
#Requires -PSEdition Desktop
# Local fixtures only. A matching signed release ZIP additionally exercises the
# publisher and downloader together, with all GitHub and git calls replaced.
[CmdletBinding()]
param(
    [string]$Sample,
    [ValidatePattern('^[a-f0-9]{40}$')][string]$ExpectedSigner
)
. (Join-Path $PSScriptRoot 'Update-Glass.ps1')
if ([bool]$Sample -ne [bool]$ExpectedSigner) { throw 'Supply both signed fixture arguments.' }

function Assert-Blocked([scriptblock]$Call, [string]$Reason) {
    try { & $Call | Out-Null } catch {
        if ($_.Exception.Message -notlike "*$Reason*") { throw }
        return
    }
    throw "Expected refusal for $Reason"
}

Assert-GlassPublishProfile ([pscustomobject]@{Version='0.1.37.0'})
foreach ($profile in 'SDG','SD-') { Assert-GlassPublishProfile ([pscustomobject]@{ProviderProfile=$profile}) }
foreach ($profile in '---','S-G','-D-','bad') {
    Assert-Blocked { Assert-GlassPublishProfile ([pscustomobject]@{ProviderProfile=$profile}) } 'registrations'
}
$sha = 'a' * 40
$hash = 'B' * 64
$tag = 'v2.10.3'
$file = 'Glass-2.10.3-Windows-x64.zip'
$asset = @{ name=$file; digest="sha256:$hash"; size=99; state='uploaded' }
$revision = @{ id=123; target_commitish=$sha; tag_name=$tag; draft=$true; prerelease=$false; assets=@($asset) }
$mock = @{ Public=$false; Created=0; Uploaded=0; Published=0; Corrupt=$false; Duplicate=$false; BlankLines=$false
    Downloads=0; Applied=0; Helper=$false; Detached=$true; Idle=$true; Managed=0 }

function Get-GlassHead { $sha }
function Test-GlassPublishPreview {
    [CmdletBinding(SupportsShouldProcess)]
    param()
    if (!$WhatIfPreference) { throw 'Expected a publishing rehearsal.' }
    Publish-GlassKit $Sample $hash $ExpectedSigner $PSCmdlet
    if (!$WhatIfPreference -or $mock.Created -or $mock.Uploaded -or $mock.Published) {
        throw 'A publishing rehearsal changed the release or disabled WhatIf.'
    }
}

function Invoke-GlassGitHub {
    if ($args[0] -eq 'release') {
        if ($args -cnotcontains "github.com/$repo" -or $args -contains '--clobber') { throw 'Unexpected asset arguments.' }
        if ($args[1] -eq 'upload' -and $args[3] -ceq $Sample) { $mock.Uploaded++; return }
        if ($args[1] -eq 'download' -and $args -ccontains $file) {
            $mock.Downloads++
            [IO.File]::Copy($Sample,(Join-Path $args[-1] $file))
            return
        }
        throw 'Unexpected asset operation.'
    }
    if ($args[0] -cne 'api' -or $args[1] -cne '--hostname' -or $args[2] -cne 'github.com') { throw 'Unexpected host.' }
    $route = $args[3]
    switch ($route) {
        "repos/$repo" { return (@{full_name=$repo; private=!$mock.Public; archived=$false} | ConvertTo-Json) }
        "repos/$repo/releases" {
            if ($args -contains '--paginate') {
                if ($mock.BlankLines) { Write-Output '' '  ' 'downloads-v0.1.38' }
                if ($mock.Duplicate) { return $tag }
                return
            }
            if ($args -cnotcontains 'POST' -or $args -cnotcontains "tag_name=$tag" -or
                $args -cnotcontains "target_commitish=$sha" -or $args -cnotcontains 'draft=true') { throw 'Invalid draft.' }
            $mock.Created++
            $revision.draft = $true
            $empty = $revision.Clone()
            $empty.assets = @()
            return ($empty | ConvertTo-Json -Depth 4)
        }
        "repos/$repo/git/matching-refs/tags/$tag" { return }
        "repos/$repo/releases/123" {
            if ($args -contains 'PATCH') {
                if ($args -cnotcontains 'draft=false' -or $args -cnotcontains 'make_latest=true') { throw 'Unexpected publication.' }
                $mock.Published++
                $revision.draft = $false
            }
            $asset.digest = if ($mock.Corrupt) { 'sha256:' + ('0'*64) } else { "sha256:$hash" }
            return ($revision | ConvertTo-Json -Depth 4)
        }
        "repos/$repo/git/ref/tags/$tag" { return (@{object=@{sha=$sha}} | ConvertTo-Json) }
        "repos/$repo/releases/latest" {
            if (!$mock.Duplicate -and !$mock.Published) { throw 'No release' }
            return ($revision | ConvertTo-Json -Depth 4)
        }
        "repos/$repo/releases/tags/$tag" { return ($revision | ConvertTo-Json -Depth 4) }
        default { throw "Unexpected request $route" }
    }
}

$guidePath = Join-Path $root 'docs\accounts.html'
$guideHash = Get-GlassFileHash $guidePath
& {
    $WhatIfPreference = $true
    if ($guideHash -notmatch '^[a-f0-9]{64}$' -or (Get-GlassFileHash $guidePath) -cne $guideHash -or !$WhatIfPreference) {
        throw 'An inherited WhatIf changed file verification.'
    }
}
Assert-PrivateGlass
$mock.Public = $true
Assert-Blocked { Assert-PrivateGlass } 'private Glass repository'
$mock.Public = $false
if ((Get-GlassVersion $tag) -le [version]'2.9.9.0') { throw 'Release ordering must be numeric.' }
foreach ($invalid in 'v1.0','v1.00.4','v1.2.4.1','v1.2.4-alpha','v1.2.3/..','v1.70000.4') {
    Assert-Blocked { Get-GlassVersion $invalid } 'version'
}
Assert-GlassUpload $revision 123 $tag $sha $hash 99 $true
Assert-Blocked { Assert-GlassUpload $revision 123 $tag ('f' * 40) $hash 99 $true } 'reviewed build'
Assert-Blocked { Get-GlassAsset $revision $false } 'release status'
foreach ($field in 'name','digest','size','state') {
    $before = $asset[$field]
    $asset[$field] = if ($field -eq 'size') { 100MB } else { 'invalid' }
    Assert-Blocked { Get-GlassAsset $revision $true } 'invalid Windows'
    $asset[$field] = $before
}
$revision.assets = @($asset,$asset)
Assert-Blocked { Get-GlassAsset $revision $true } 'asset count'
$revision.assets = @($asset)
$info = Get-GlassAsset $revision $true
Assert-Blocked { Save-GlassUpdate $info @{Version=$info.Version} '' } 'newer release'
Assert-Blocked { Save-GlassUpdate $info @{Version=[version]'10.0.0.0'} '' } 'newer release'
Assert-Blocked { Save-GlassUpdate $info @{Version=[version]'1.0.0.0'} '' -Recovery } 'match the installed'
if (Get-GlassLatest) { throw 'Empty feed returned an update.' }
$mock.BlankLines = $true
if ((Get-GlassLatest) -or (Get-GlassTags)) { throw 'Blank output or companion downloads were treated as a release.' }
$mock.Duplicate = $true
$revision.draft = $false
if ((Get-GlassLatest).Hash -cne $hash) { throw 'Unexpected latest release hash.' }
$revision.target_commitish = 'f' * 40
Assert-Blocked { Get-GlassLatest } 'expected Glass commit'
$revision.target_commitish = $sha
$installed = @{ Version=[version]'1.0.0.0' }
function Get-GlassInstall { $installed }
function Start-GlassSetup([string]$Launcher) {
    if ($Launcher -cne (Join-Path $stage 'GlassSetup.exe') -or $args.Count) { throw 'Unexpected setup invocation.' }
    $mock.Managed++
}
function Test-GlassCloseInstalled { $mock.Helper }
function Assert-GlassDetached { if (!$mock.Detached) { throw 'packaged' } }
function Assert-GlassRegistration($Package, $Kit) {
    if ([version]$Kit.Data.Version -ne $Package.Version -or $Kit.Data.Signer -ne $ExpectedSigner) { throw 'registration mismatch' }
}
function Invoke-GlassController([string]$Folder, [string]$Hash, $Previous, [bool]$IdleOnly) {
    $options = Get-GlassApplyOptions $Hash $Previous $IdleOnly
    if (!$options.InAppUpdate -or !$options.Restart -or $options.Action -cne 'Install' -or $options.Confirm -or
        $options.ContainsKey('EnableAdminClose') -or !$options.WhenIdle -or $options.PreviousHash -ne ('C'*64) -or
        $options.ReleaseHash -ne (Get-GlassFileHash (Join-Path $Folder 'Release.json'))) { throw 'Unsafe controller options.' }
    if (!$mock.Idle) { throw 'BUSY' }
    $mock.Applied++
    $installed.Version = $installed.Package.Version = (Get-GlassVersion $tag)
}
if ((Invoke-GlassAppUpdate 'AppCheck' '' '') -cne 'AVAILABLE 2.10.3' -or $mock.Downloads) {
    throw 'A metadata check initiated staging or returned an unexpected version.'
}
Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' '2.10.2' '' } 'CHANGED'
$installed.Version = $info.Version
Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' '2.10.3' '' } 'CHANGED'
if ((Invoke-GlassAppUpdate 'AppStage' '' '') -cne 'CURRENT' -or $mock.Downloads) { throw 'An equal version was staged.' }
$mock.Duplicate = $false
if ((Invoke-GlassAppUpdate 'AppCheck' '' '') -cne 'CURRENT') { throw 'Empty feed offered a version.' }
Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' '2.10.3' '' } 'CHANGED'
foreach ($invalidBackup in $null, @{Hash='bad';Folder='old'}, @{Hash='C'*64;Folder=''}) {
    Assert-Blocked { Get-GlassApplyOptions $hash $invalidBackup $false } 'could not verify a backup of the installed version'
}
$click = Get-GlassApplyOptions $hash @{Hash='C'*64;Folder='old'} $false
if ($click.WhenIdle -or !$click.InAppUpdate -or !$click.Restart -or $click.Confirm) { throw 'Unexpected interactive options.' }
Write-Output 'Passed metadata-only checks, no-release handling, stale version and missing rollback pin refusals.'

$parent = Join-Path $root 'target'
if (![IO.Directory]::Exists($parent)) { $parent = [IO.Path]::GetTempPath() }
$sandbox = New-GlassScratch $parent
$created = [Collections.Generic.List[string]]::new()
try {
    $mock.Public = $true
    Assert-Blocked { Invoke-GlassAppUpdate 'AppManage' '' $sandbox } 'RECOVERY'
    $mock.Public = $false
    if ($mock.Managed) { throw 'Management started without cached media.' }
    foreach ($first in '../outside.txt','GlassSetup.exe','accounts.html:payload','ACCOUNTS.HTML') {
        $memory = [IO.MemoryStream]::new()
        $folder = New-GlassScratch $sandbox
        $files = [Collections.Generic.List[string]]::new()
        try {
            $zip = [IO.Compression.ZipArchive]::new($memory,'Create',$true)
            foreach ($name in $first,'GlassSetup.exe','Glass.msix','Release.json','Setup-Glass.ps1',
                'Manage-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1') {
                $entry = $zip.CreateEntry($name).Open()
                $entry.WriteByte(0)
                $entry.Dispose()
            }
            $zip.Dispose()
            Assert-Blocked { Expand-GlassKit $memory $folder $files } 'ZIP entry'
            if (Test-Path -LiteralPath (Join-Path $sandbox 'outside.txt')) { throw 'Zip wrote outside staging.' }
        } finally {
            $memory.Dispose()
            Clear-GlassScratch $folder $files
        }
    }
    Write-Output 'Passed private target, release and digest checks, downgrade refusal and unsafe ZIP fixtures.'
    if (!$Sample) { return }

    Assert-GlassPath $Sample
    $file = [IO.Path]::GetFileName($Sample)
    if ($file -cnotmatch '^Glass-([0-9.]+)-Windows-x64.zip$') { throw 'Expected the original exported ZIP name.' }
    $tag = "v$($Matches[1])"
    $hash = Get-GlassFileHash $Sample
    $asset.name = $file
    $asset.size = [IO.FileInfo]::new($Sample).Length
    $revision.tag_name = $tag
    $decision = [pscustomobject]@{Approve=$false}
    $decision | Add-Member ScriptMethod ShouldProcess { $this.Approve }
    $manifest = [xml](Get-Content -Raw -LiteralPath (Join-Path $root 'packaging\AppxManifest.xml'))
    if ([version]$manifest.Package.Identity.Version -ne (Get-GlassVersion $tag)) {
        Assert-Blocked { Publish-GlassKit $Sample $hash $ExpectedSigner $decision } 'kit differs'
        if ($mock.Created) { throw 'A signed kit for another version created a draft.' }
        Write-Output 'Mismatched source version was refused. Use the current signed build to exercise publication.'
        $revision.draft = $false
        $asset.digest = "sha256:$hash"
    } else {
        $mock.Duplicate = $true
        Assert-Blocked { Publish-GlassKit $Sample $hash $ExpectedSigner $decision } 'already exists'
        $mock.Duplicate = $false
        Test-GlassPublishPreview -WhatIf
        Publish-GlassKit $Sample $hash $ExpectedSigner $decision
        if ($mock.Created) { throw 'Cancellation created a draft.' }
        $decision.Approve = $true
        $mock.Corrupt = $true
        Assert-Blocked { Publish-GlassKit $Sample $hash $ExpectedSigner $decision } 'reviewed build'
        if ($mock.Published) { throw 'Published a draft with the wrong checksum.' }
        $mock.Corrupt = $false
        Publish-GlassKit $Sample $hash $ExpectedSigner $decision | Out-Null
        if ($mock.Created -ne 2 -or $mock.Uploaded -ne 2 -or $mock.Published -ne 1) { throw 'Unexpected release sequence.' }
        Write-Output 'Passed signed kit publication and draft checksum rejection.'
    }

    $info = Get-GlassAsset $revision $false
    $installed = @{Version=[version]'0.0.0.0'; Signer='0'*40; Publisher=''}
    Assert-Blocked { Save-GlassUpdate $info $installed $sandbox } 'Glass publisher'
    $installed.Signer = $ExpectedSigner
    $reader = [IO.Compression.ZipFile]::OpenRead($Sample)
    try {
        $stream = [IO.StreamReader]::new($reader.GetEntry('Release.json').Open())
        try { $installed.Publisher = ($stream.ReadToEnd() | ConvertFrom-Json).Publisher }
        finally { $stream.Dispose() }
    } finally { $reader.Dispose() }
    $final = Join-Path $sandbox "Glass-$($info.Version.ToString(3))"
    $entries = 'accounts.html','Release.json','GlassSetup.exe','Setup-Glass.ps1',
        'Manage-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1','Glass.msix'
    $verified = foreach ($name in $entries) { Join-Path $final $name }
    try {
        Save-GlassUpdate $info $installed $sandbox | Out-Null
        Assert-Blocked { Save-GlassUpdate $info $installed $sandbox } 'already exists'
        if ((Get-ChildItem -LiteralPath $final -Force).Count -ne 8) { throw 'Incomplete staged kit.' }
    } finally {
        if (Test-Path -LiteralPath $final) {
            Clear-GlassScratch $final $verified
        }
    }
    Write-Output 'Passed signed kit retrieval fixtures. No network, installation or app launch.'

    $mock.Duplicate = $true
    $mock.Downloads = 0
    $version = $info.Version.ToString(3)
    $installed.Package = @{Version=$installed.Version}
    $cache = Join-Path $sandbox 'Glass.Updates'
    $stage = Join-Path $cache "Glass-$version"
    $staged = foreach ($name in $entries + $file) { Join-Path $stage $name }
    try {
        for ($i=0; $i -lt 2; $i++) {
            if ((Invoke-GlassAppUpdate 'AppStage' '' $cache) -cne "STAGED $version") { throw 'Expected a verified staged version.' }
        }
        if ($mock.Downloads -ne 1 -or $mock.Applied -or $mock.Created -gt 2) { throw 'Unexpected staging side effect.' }
        $asset.digest = 'sha256:' + ('f'*64)
        Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' $version $cache } 'checksum'
        $asset.digest = "sha256:$hash"
        $mock.Helper = $true
        if ((Invoke-GlassAppUpdate 'AppStage' '' $cache) -cne "REVIEW $version" -or $mock.Managed) {
            throw 'Administrator helper must require an explicit Setup review.'
        }
        Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' $version $cache } 'HELPER'
        Assert-Blocked { Invoke-GlassAppUpdate 'AppReview' '0.0.0' $cache } 'CHANGED'
        Assert-Blocked { Invoke-GlassAppUpdate 'AppReview' $version $cache } 'RECOVERY'
        & {
            function Open-GlassRecovery { @{Hash='C'*64;Folder='old'} }
            $extra = Join-Path $stage 'GlassSetup.exe.config'
            [IO.File]::WriteAllText($extra,'fixture')
            try { Assert-Blocked { Invoke-GlassAppUpdate 'AppReview' $version $cache } 'VERIFY' }
            finally { [IO.File]::Delete($extra) }
            if ((Invoke-GlassAppUpdate 'AppReview' $version $cache) -cne "OPENED $version" -or $mock.Managed -ne 1 -or
                $mock.Applied -or $mock.Downloads -ne 1) { throw 'Expected only a verified update Setup review.' }
            $mock.Managed = 0
        }
        $mock.Helper = $false
        $mock.Detached = $false
        Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' $version $cache } 'ATTACHED'
        $mock.Detached = $true
        Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' $version $cache } 'RECOVERY'
        if ($mock.Applied) { throw 'Applied without a verified recovery kit.' }
        & {
            function Open-GlassRecovery { @{Hash='C'*64;Folder='old'} }
            [switch]$WhenIdle = $true
            $mock.Idle = $false
            Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' $version $cache } 'BUSY'
            $mock.Idle = $true
            if ((Invoke-GlassAppUpdate 'AppApply' $version $cache) -cne "APPLIED $version" -or $mock.Applied -ne 1) {
                throw 'Expected one simulated update.'
            }
        }
        $locks = [Collections.Generic.List[IDisposable]]::new()
        try {
            $old = Open-GlassRecovery $installed $cache $locks
            if ($old.Folder -cne $stage -or $old.Hash -ne (Get-GlassFileHash (Join-Path $stage 'Release.json'))) {
                throw 'Did not reuse the previously verified kit.'
            }
        } finally { foreach ($lock in $locks) { $lock.Dispose() } }
        $alternate = New-GlassScratch $sandbox
        $retrieved = Join-Path $alternate "Glass-$version"
        $locks = [Collections.Generic.List[IDisposable]]::new()
        try {
            $remote = Open-GlassRecovery $installed $alternate $locks
            if ($remote.Folder -cne $retrieved -or $remote.Hash -ne $old.Hash -or $mock.Downloads -ne 2) {
                throw 'Exact-version rollback retrieval failed.'
            }
        } finally {
            foreach ($lock in $locks) { $lock.Dispose() }
            if (Test-Path -LiteralPath $retrieved) {
                $files = foreach ($name in $entries) { Join-Path $retrieved $name }
                Clear-GlassScratch $retrieved $files
            }
            Clear-GlassScratch $alternate @()
        }
        [IO.File]::Delete((Join-Path $stage $file))
        $mock.Public = $true
        $extra = Join-Path $stage 'GlassSetup.exe.config'
        [IO.File]::WriteAllText($extra,'fixture')
        try { Assert-Blocked { Invoke-GlassAppUpdate 'AppManage' '' $cache } 'VERIFY' }
        finally { [IO.File]::Delete($extra) }
        if ((Invoke-GlassAppUpdate 'AppManage' '' $cache) -cne 'MANAGE' -or $mock.Managed -ne 1) {
            throw 'The mock setup did not receive the verified installed kit offline.'
        }
        $mock.Public = $false
        $installed.Version = [version]'0.0.0.0'
        if ((Invoke-GlassAppUpdate 'AppStage' '' $cache) -cne "STAGED $version" -or $mock.Downloads -ne 3) {
            throw 'Expected a signed archive to be added to the matching extracted kit.'
        }
        [IO.File]::AppendAllText((Join-Path $stage 'Manage-Glass.ps1'),'# altered')
        $installed.Version = $info.Version
        Assert-Blocked { Invoke-GlassAppUpdate 'AppManage' '' $cache } 'differ'
        if ($mock.Managed -ne 1) { throw 'Changed setup kit was launched.' }
        $installed.Version = [version]'0.0.0.0'
        Assert-Blocked { Invoke-GlassAppUpdate 'AppApply' $version $cache } 'differ'
        Write-Output 'Passed offline management handoff, tampered cache refusal and signed archive replenishment with mock setup.'
        Write-Output 'Passed staged reuse, digest and controller tampering, helper, package identity, recovery and idle checks with simulated apply.'
    } finally {
        if (Test-Path -LiteralPath $stage) { Clear-GlassScratch $stage $staged }
        if (Test-Path -LiteralPath $cache) { Clear-GlassScratch $cache @() }
    }
} finally { Clear-GlassScratch $sandbox $created }
