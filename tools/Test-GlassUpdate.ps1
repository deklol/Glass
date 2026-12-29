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

$sha = 'a' * 40
$hash = 'B' * 64
$tag = 'v2.10.3'
$file = 'Glass-2.10.3-Windows-x64.zip'
$asset = @{ name=$file; digest="sha256:$hash"; size=99; state='uploaded' }
$revision = @{ id=123; target_commitish=$sha; tag_name=$tag; draft=$true; prerelease=$false; assets=@($asset) }
$mock = @{ Public=$false; Created=0; Uploaded=0; Published=0; Corrupt=$false; Duplicate=$false; BlankLines=$false }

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
                if ($mock.BlankLines) { Write-Output '' '  ' }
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
        "repos/$repo/releases/latest" { return ($revision | ConvertTo-Json -Depth 4) }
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
if (Get-GlassLatest) { throw 'Empty feed returned an update.' }
$mock.BlankLines = $true
if ((Get-GlassLatest) -or (Get-GlassTags)) { throw 'Blank GitHub output was treated as a release.' }
$mock.Duplicate = $true
$revision.draft = $false
if ((Get-GlassLatest).Hash -cne $hash) { throw 'Unexpected latest release hash.' }
$revision.target_commitish = 'f' * 40
Assert-Blocked { Get-GlassLatest } 'expected Glass commit'
$revision.target_commitish = $sha
$mock.Duplicate = $false

$parent = Join-Path $root 'target'
if (![IO.Directory]::Exists($parent)) { $parent = [IO.Path]::GetTempPath() }
$sandbox = New-GlassScratch $parent
$created = [Collections.Generic.List[string]]::new()
try {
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
    try {
        Save-GlassUpdate $info $installed $sandbox | Out-Null
        Assert-Blocked { Save-GlassUpdate $info $installed $sandbox } 'already exists'
        if ((Get-ChildItem -LiteralPath $final -Force).Count -ne 8) { throw 'Incomplete staged kit.' }
    } finally {
        if (Test-Path -LiteralPath $final) {
            $verified = foreach ($name in 'accounts.html','Release.json','GlassSetup.exe','Setup-Glass.ps1',
                'Manage-Glass.ps1','New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1','Glass.msix') { Join-Path $final $name }
            Clear-GlassScratch $final $verified
        }
    }
    Write-Output 'Passed signed kit retrieval fixtures. No network, installation or app launch.'
} finally { Clear-GlassScratch $sandbox $created }
