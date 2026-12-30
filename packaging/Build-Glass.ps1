#Requires -Version 5.1
#Requires -PSEdition Desktop
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExecutableHash,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$CloseHelperHash,
    [string]$TimestampServer,
    [switch]$StageSelfSigned,
    [switch]$AllowManualClients,
    [ValidateNotNullOrEmpty()][string]$PreviousRelease,
    [ValidatePattern('\A[a-fA-F0-9]{64}\z')][string]$PreviousHash,
    [switch]$Standalone
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Get-GlassProviderProfile([IO.TextReader]$Binary, [string]$Spotify, [string]$Discord, [string]$Gmail,
                                  [bool]$Manual, [bool]$Staging) {
    if ($Manual -and !$Staging) { throw 'Only private staging may allow manual Spotify or Discord registration.' }
    if (!$Manual -and (!$Spotify -or !$Discord)) {
        throw 'Spotify and Discord publisher IDs are required. Set them before compiling and packaging. See docs/provider-setup.md.'
    }
    if ($Spotify -and $Spotify -cnotmatch '\A[0-9a-fA-F]{32}\z') { throw 'Invalid Spotify public client ID.' }
    [uint64]$number = 0
    if ($Discord -and ($Discord -cnotmatch '\A[1-9][0-9]{16,19}\z' -or ![uint64]::TryParse($Discord, [ref]$number))) {
        throw 'Invalid Discord public application ID.'
    }
    if ($Gmail -and ($Gmail.Length -gt 192 -or $Gmail -cnotmatch '\A[0-9]+(?:-[a-zA-Z0-9_-]+)?\.apps\.googleusercontent\.com\z')) {
        throw 'Invalid Google desktop client ID.'
    }
    # Search the reviewed binary, never its launch environment. Keep enough
    # overlap for the longest supported ID, including across buffer boundaries.
    $ids = @($Spotify, $Discord, $Gmail)
    $profile = [char[]]'---'
    $buffer = [char[]]::new(65536)
    $tail = ''
    while (($count = $Binary.ReadBlock($buffer, 0, $buffer.Length)) -gt 0) {
        $block = $tail + [string]::new($buffer,0,$count)
        foreach ($i in 0..2) {
            if ($ids[$i] -and $block.Contains($ids[$i])) { $profile[$i] = 'SDG'[$i] }
        }
        $tail = $block.Substring([Math]::Max(0, $block.Length - 191))
    }
    foreach ($i in 0..2) {
        if ($ids[$i] -and $profile[$i] -eq '-') {
            $service = @('Spotify','Discord','Gmail')[$i]
            throw "The reviewed executable lacks the configured $service ID. Recompile before packaging."
        }
    }
    -join $profile
}

function Assert-GlassTimestampServer([string]$Server, [bool]$Staging) {
    if ($Staging) {
        if ($Server) { throw 'Private staging does not contact a timestamp service.' }
        return
    }
    $uri = $null
    if (![Uri]::TryCreate($Server, 'Absolute', [ref]$uri) -or !$uri.IsWellFormedOriginalString() -or
        $uri.Scheme -notin 'https','http' -or $uri.HostNameType -ne 'Dns' -or !$uri.Host.Contains('.') -or
        $uri.IsLoopback -or $uri.UserInfo -or $uri.Fragment -or $uri.Query) {
        throw 'Supply the approved RFC 3161 timestamp URL via -TimestampServer without credentials or query parameters.'
    }
}

function Assert-GlassPublicChain($Certificate, [string]$Purpose) {
    if (!$Certificate -or $Certificate.Subject -eq $Certificate.Issuer -or
        $Certificate.Subject -eq 'CN=Glass Local Signing') {
        throw 'Publisher builds require an issued certificate.'
    }
    # Use machine trust. A locally trusted test signer or private root does not qualify.
    $chain = [Security.Cryptography.X509Certificates.X509Chain]::new($true)
    try {
        $chain.ChainPolicy.RevocationMode = 'Online'
        $chain.ChainPolicy.RevocationFlag = 'ExcludeRoot'
        $chain.ChainPolicy.UrlRetrievalTimeout = [TimeSpan]::FromSeconds(20)
        [void]$chain.ChainPolicy.ApplicationPolicy.Add([Security.Cryptography.Oid]::new($Purpose))
        if (!$chain.Build($Certificate) -or $chain.ChainElements.Count -lt 2) {
            throw 'Windows could not validate the certificate chain, purpose and revocation status.'
        }
        $anchor = $chain.ChainElements[$chain.ChainElements.Count - 1].Certificate
        if (!(Test-Path -LiteralPath "Cert:\LocalMachine\AuthRoot\$($anchor.Thumbprint)")) {
            throw 'The signing chain must end at a third-party authority in the Windows AuthRoot store.'
        }
    } finally { $chain.Dispose() }
}

function Assert-GlassSignature([string]$Path) {
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    if ($StageSelfSigned -and $signature.SignerCertificate -and
        $signature.SignerCertificate.Thumbprint -eq $Thumbprint -and
        $signature.Status -in 'UnknownError','NotTrusted' -and
        $signature.StatusMessage.TrimEnd('.') -eq ([ComponentModel.Win32Exception]::new(-2146762487).Message.TrimEnd('.'))) {
        # CERT_E_UNTRUSTEDROOT is expected only for a staging build.
        Write-Warning "Signed, Windows trust pending: $Path"
        return
    }
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Thumbprint) {
        throw "Signature or publisher check failed for $Path"
    }
    if (!$StageSelfSigned) {
        Assert-GlassPublicChain $signature.TimeStamperCertificate '1.3.6.1.5.5.7.3.8'
    }
}

function Set-GlassSignature([string]$Path) {
    if ($StageSelfSigned -and [IO.Path]::GetExtension($Path) -eq '.ps1') {
        $null = Set-AuthenticodeSignature -LiteralPath $Path -Certificate $cert -HashAlgorithm SHA256
    } else {
        $stamp = @()
        if (!$StageSelfSigned) { $stamp = @('/tr', $TimestampServer, '/td', 'SHA256') }
        & $sign sign /fd SHA256 /s My /sha1 $Thumbprint @stamp $Path
        if ($LASTEXITCODE -ne 0) { throw "Signing failed or returned a warning for $Path" }
        if (!$StageSelfSigned) {
            & $sign verify /pa /tw $Path
            if ($LASTEXITCODE -ne 0) { throw "Trust or timestamp validation failed for $Path" }
        }
    }
    Assert-GlassSignature $Path
}

function New-GlassSetup([string]$Source, [string]$OutputFile, [string]$Version,
                        [string]$Signer, [string]$ReleaseHash, [string]$ScriptHash, [string]$Icon) {
    if ($Version -notmatch '^\d+\.\d+\.\d+\.\d+$' -or $Signer -notmatch '^[0-9a-f]{40}$' -or
        $ReleaseHash -notmatch '^[0-9a-f]{64}$' -or $ScriptHash -notmatch '^[0-9a-f]{64}$' -or
        (Test-Path -LiteralPath $OutputFile)) { throw 'Invalid setup build inputs.' }
    $code = [IO.File]::ReadAllText($Source).Replace('@VERSION@', $Version).Replace('@SIGNER@', $Signer).
        Replace('@RELEASE@', $ReleaseHash.ToUpperInvariant()).Replace('@SCRIPT@', $ScriptHash.ToUpperInvariant())
    New-GlassLauncher $code $OutputFile -Icon $Icon
}

function New-GlassLauncher([string]$Code, [string]$OutputFile, [string[]]$Resources = @(), [string]$Icon) {
    if (Test-Path -LiteralPath $OutputFile) { throw "Refusing to overwrite $OutputFile." }
    $options = [CodeDom.Compiler.CompilerParameters]::new()
    $options.GenerateExecutable = $true
    $options.OutputAssembly = $OutputFile
    $options.CompilerOptions = '/target:winexe /platform:x64 /optimize+'
    if ($Icon) { $options.CompilerOptions += ' /win32icon:"' + $Icon + '"' }
    $options.ReferencedAssemblies.AddRange([string[]]@('System.dll','System.Windows.Forms.dll'))
    if ($Resources.Count) { $options.EmbeddedResources.AddRange($Resources) }
    $compiler = [Microsoft.CSharp.CSharpCodeProvider]::new()
    try {
        $result = $compiler.CompileAssemblyFromSource($options, $Code)
        if ($result.Errors.HasErrors) { throw "Glass Setup build failed. $($result.Errors[0])" }
    } finally { $compiler.Dispose() }
}

function New-GlassStandalone([string]$Kit, [string]$OutputFile, [version]$Version, [string]$Icon,
                             [string]$Thumbprint, [string]$SetupHash, [string]$ReleaseHash) {
    if ($Version.Revision -ne 0 -or $Thumbprint -notmatch '\A[0-9a-f]{40}\z') { throw 'Invalid standalone setup identity.' }
    $source = Join-Path $PSScriptRoot 'GlassStandalone.cs'
    $code = [IO.File]::ReadAllText($source).Replace('@VERSION@', $Version.ToString()).Replace('@SIGNER@', $Thumbprint)
    $held = [Collections.Generic.List[IO.FileStream]]::new()
    try {
        # Keep these exact bytes locked through kit verification and compilation.
        foreach ($name in 'GlassSetup.exe','Release.json','Setup-Glass.ps1','Manage-Glass.ps1',
                 'New-GlassRestorePoint.ps1','Test-GlassDeployment.ps1','Glass.msix','accounts.html') {
            $path = Join-Path $Kit $name
            if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) { throw "Linked setup file $name." }
            $held.Add([IO.File]::OpenRead($path))
        }
        & (Join-Path $PSScriptRoot 'Test-GlassSetup.ps1') -Kit $Kit -SetupHash $SetupHash -ReleaseHash $ReleaseHash -Thumbprint $Thumbprint
        foreach ($file in $held) {
            $name = [IO.Path]::GetFileName($file.Name)
            $code = $code.Replace("@$name@", (Get-FileHash -InputStream $file -Algorithm SHA256).Hash)
        }
        New-GlassLauncher $code $OutputFile $held.Name -Icon $Icon
    } finally { foreach ($file in $held) { $file.Dispose() } }
}

function Copy-GlassRecovery([string]$Folder, [string]$Hash, [string]$Destination, $Identity, [string]$Signer) {
    # Load only the reviewed local validators, never code from the previous kit.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $checks = 'Assert-GlassPath','Open-GlassInput','Read-GlassRelease','Assert-GlassStartup','Assert-GlassHelper','Assert-GlassUpgrade'
    $errors = $null
    $source = Join-Path $PSScriptRoot 'Manage-Glass.ps1'
    $ast = [Management.Automation.Language.Parser]::ParseFile($source,[ref]$null,[ref]$errors)
    if ($errors.Count) { throw $errors[0] }
    foreach ($name in $checks) {
        $definitions = @($ast.EndBlock.Statements | Where-Object {
            $_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -ceq $name
        })
        if ($definitions.Count -ne 1) { throw "Expected one local validator for $name." }
        . ([scriptblock]::Create($definitions[0].Extent.Text))
    }

    $streams = [Collections.Generic.List[IDisposable]]::new()
    try {
        Assert-GlassPath $Folder
        $previous = Read-GlassRelease $Folder $Hash
        Assert-GlassUpgrade $previous @{ Data = @{
            Publisher = $Identity.GetAttribute('Publisher')
            Signer = $Signer
            Version = $Identity.GetAttribute('Version')
        } }
        if ($previous.Data.Version -notmatch '\A[0-9]+\.[0-9]+\.[0-9]+\.0\z' -or
            $previous.Data.Name -cne $Identity.GetAttribute('Name') -or
            $previous.Data.Architecture -cne $Identity.GetAttribute('ProcessorArchitecture')) {
            throw 'Use the same x64 Glass identity with a recovery version ending in .0.'
        }
        # The original record is shipped verbatim. Refuse extra fields or local paths.
        $digests = 'SourceExecutable','SourceCloseHelper','CloseHelper','Executable','Package','Controller',
                   'RestorePoint','Rehearsal','Setup','RecoveryHash'
        foreach ($field in $previous.Data.PSObject.Properties) {
            if ($field.Value -isnot [string]) { throw 'Unexpected recovery record value.' }
            if ($field.Name -cin 'Name','Version','Publisher','Signer','Architecture','StartupTask') { continue }
            if ($field.Name -ceq 'ProviderProfile' -and $field.Value -cmatch '\A[S-][D-][G-]\z') { continue }
            if ($field.Name -ceq 'RecoveryVersion' -and $field.Value -match '\A[0-9]+\.[0-9]+\.[0-9]+\.0\z') { continue }
            if ($field.Name -cnotin $digests -or $field.Value -notmatch '\A[a-f0-9]{64}\z') {
                throw 'Unexpected recovery record field or digest.'
            }
        }

        Assert-GlassPath $Destination
        [void](New-Item -ItemType Directory -Path $Destination -ErrorAction Stop)
        # Copy just the locked primary streams. Leave any other files and alternate streams behind.
        foreach ($inputFile in $streams) {
            $name = [IO.Path]::GetFileName($inputFile.Name)
            if ($name -cnotin 'Release.json','Glass.msix') { throw 'Unexpected recovery input.' }
            $path = Join-Path $Destination $name
            Assert-GlassPath $path
            $writer = [IO.File]::Open($path, 'CreateNew', 'Write', 'None')
            try {
                $inputFile.Position = 0
                $inputFile.CopyTo($writer)
            } finally { $writer.Dispose() }
        }
        $staged = Read-GlassRelease $Destination $Hash
        if ([IO.Directory]::GetFileSystemEntries($Destination).Length -ne 2) { throw 'Unexpected recovery files.' }
        $staged.Data.Version
    } finally { foreach ($stream in $streams) { $stream.Dispose() } }
}

function New-GlassLogo([string]$Path, [int]$Size) {
    $image = [Drawing.Bitmap]::new($Size, $Size)
    $canvas = [Drawing.Graphics]::FromImage($image)
    $pen = [Drawing.Pen]::new([Drawing.Color]::FromArgb(244, 180, 137), 9)
    $base = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(22, 22, 25))
    try {
        $canvas.SmoothingMode = 'AntiAlias'
        $canvas.ScaleTransform($Size / 100, $Size / 100)
        $canvas.FillEllipse($base, 2, 2, 96, 96)
        $canvas.DrawArc($pen, 23, 23, 54, 54, 0, 310)
        $canvas.DrawLine($pen, 81, 50, 50, 50)
        $image.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $base.Dispose()
        $pen.Dispose()
        $canvas.Dispose()
        $image.Dispose()
    }
}

if (-not [Environment]::Is64BitProcess) { throw 'Use 64-bit Windows PowerShell.' }
if ($PSBoundParameters.ContainsKey('PreviousRelease') -or $PSBoundParameters.ContainsKey('PreviousHash')) {
    if ($Standalone) { throw 'Standalone setup requires the standard eight-file kit without bundled recovery.' }
    if (!$StageSelfSigned -or [string]::IsNullOrWhiteSpace($PreviousRelease) -or !$PreviousHash) {
        throw 'Supply both -PreviousRelease and -PreviousHash only for a private -StageSelfSigned upgrade.'
    }
}
Assert-GlassTimestampServer $TimestampServer $StageSelfSigned
$root = Split-Path -Parent $PSScriptRoot
$binary = Join-Path $root 'target\release\glass.exe'
$kit = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\bin\10.0.26100.0\x64'
$pack = Join-Path $kit 'makeappx.exe'
$sign = Join-Path $kit 'signtool.exe'
foreach ($tool in $pack, $sign) {
    $trust = Get-AuthenticodeSignature -LiteralPath $tool
    if ($trust.Status -ne 'Valid' -or $trust.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(,|$)') {
        throw "Untrusted SDK tool $tool"
    }
}
$cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$Thumbprint"
$uses = foreach ($extension in $cert.Extensions) {
    if ($extension -is [Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]) {
        foreach ($usage in $extension.EnhancedKeyUsages) { $usage.Value }
    }
}
if ($StageSelfSigned) {
    $key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($cert)
    try {
        if ($cert.Subject -cne 'CN=Glass Local Signing' -or $cert.Issuer -cne $cert.Subject -or
            $cert.NotAfter -le (Get-Date) -or $cert.NotBefore -gt (Get-Date) -or
            $key.Key.ExportPolicy -ne 'None' -or $key.KeySize -lt 3072 -or
            @($uses).Count -ne 1 -or '1.3.6.1.5.5.7.3.3' -notin $uses) {
            throw 'Stage only with the non-exportable Glass local signing identity.'
        }
    } finally { if ($key) { $key.Dispose() } }
} else {
    if (!$cert.HasPrivateKey -or '1.3.6.1.5.5.7.3.3' -notin $uses) {
        throw 'Choose an existing code signing certificate with an accessible private key.'
    }
    Assert-GlassPublicChain $cert '1.3.6.1.5.5.7.3.3'
}
[xml]$manifest = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'AppxManifest.xml')
$identity = $manifest.Package.Identity
$project = Get-Content -Raw -LiteralPath (Join-Path $root 'Cargo.toml')
if ($project -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"\s*$' -or $identity.Version -ne "$($Matches[1]).0") {
    throw 'The MSIX version must match the workspace release.'
}
$identity.SetAttribute('Publisher', $cert.Subject)
$manifest.Package.Properties.PublisherDisplayName = $cert.GetNameInfo('SimpleName', $false)

# Sign copies only. Use one new private build directory and never overwrite a release.
$target = Join-Path $root 'target'
foreach ($folder in $root, $target, (Join-Path $target 'release')) {
    if ((Get-Item -LiteralPath $folder -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing linked build folder $folder"
    }
}
$drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($target))
$buildSpace = 256MB
if ($PreviousRelease) { $buildSpace += 64MB + 16KB }
if ($Standalone) { $buildSpace += 72MB }
if ($drive.DriveType -ne 'Fixed' -or $drive.AvailableFreeSpace -lt $buildSpace -or
    [IO.DriveInfo]::new([IO.Path]::GetPathRoot([IO.Path]::GetTempPath())).AvailableFreeSpace -lt 256MB) {
    throw "Allow $([Math]::Ceiling($buildSpace / 1MB)) MiB on the fixed build volume and 256 MiB on the temporary volume."
}
$prefix = if ($StageSelfSigned) { 'Pending-Glass' } else { 'Glass' }
$output = Join-Path $target ("$prefix-$($identity.Version)-" + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $output 'payload'
$assets = Join-Path $stage 'Assets'
$exe = Join-Path $stage 'glass.exe'
$helper = Join-Path $stage 'glass-close.exe'
$msix = Join-Path $output 'Glass.msix'
[void][IO.Directory]::CreateDirectory($assets)
if ($PreviousRelease) {
    $previousVersion = Copy-GlassRecovery $PreviousRelease $PreviousHash (Join-Path $output 'Recovery') $identity $cert.Thumbprint
}
function Copy-GlassBinary($Source, $Target, $Hash) {
    [IO.File]::Copy($Source, $Target)
    if ((Get-FileHash -LiteralPath $Target -Algorithm SHA256).Hash -ne $Hash) {
        throw 'Release executable differs from the reviewed build.'
    }
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Target))
    try {
        if ($reader.ReadUInt16() -ne 0x5A4D) { throw 'Missing DOS header.' }
        $reader.BaseStream.Position = 0x3C
        $pe = $reader.ReadUInt32()
        $reader.BaseStream.Position = $pe
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) { throw 'Expected an x64 PE file.' }
        $reader.BaseStream.Position = $pe + 24
        if ($reader.ReadUInt16() -ne 0x20B) { throw 'Expected a PE32+ executable.' }
        $reader.BaseStream.Position = $pe + 24 + 68
        if ($reader.ReadUInt16() -ne 2) { throw 'Expected the Windows GUI subsystem.' }
    } finally { $reader.Dispose() }
}
Copy-GlassBinary $binary $exe $ExecutableHash
$reader = [IO.StreamReader]::new($exe, [Text.Encoding]::ASCII, $false)
try {
    $providers = Get-GlassProviderProfile $reader $env:GLASS_SPOTIFY_CLIENT_ID $env:GLASS_DISCORD_APPLICATION_ID `
        $env:GLASS_GOOGLE_CLIENT_ID $AllowManualClients.IsPresent $StageSelfSigned.IsPresent
} finally { $reader.Dispose() }
if ($providers -cnotlike 'SD*') { Write-Warning 'Manual registration enabled for a private development build.' }
if ($providers[2] -eq '-') { Write-Warning 'Gmail needs a user-supplied Google Desktop client ID.' }
Copy-GlassBinary (Join-Path $root 'target\release\glass-close.exe') $helper $CloseHelperHash
$guide = Join-Path $root 'docs\accounts.html'
$helpFile = Get-Item -LiteralPath $guide
if ($helpFile.PSIsContainer -or $helpFile.Length -gt 1MB -or
    ($helpFile.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid account guide.' }
$guideHash = (Get-FileHash -LiteralPath $guide).Hash
$guideTarget = Join-Path $stage 'accounts.html'
[IO.File]::Copy($guide, $guideTarget)
if ((Get-FileHash -LiteralPath $guideTarget).Hash -ne $guideHash) { throw 'Guide changed during staging.' }
[IO.File]::Copy($guideTarget, (Join-Path $output 'accounts.html'))
# Keep the in-app verifier and its two validator sources in the signed MSIX.
foreach ($relative in 'tools\Update-Glass.ps1','packaging\Manage-Glass.ps1','packaging\Setup-Glass.ps1') {
    $source = Get-Item -LiteralPath (Join-Path $root $relative)
    if ($source.PSIsContainer -or $source.Length -gt 128KB -or
        ($source.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Invalid update component $relative" }
    $copy = Join-Path $stage $relative
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($copy))
    [IO.File]::Copy($source.FullName, $copy)
    if ((Get-FileHash -LiteralPath $copy).Hash -ne (Get-FileHash -LiteralPath $source.FullName).Hash) {
        throw "Update component changed during staging: $relative"
    }
}
Add-Type -AssemblyName System.Drawing
New-GlassLogo (Join-Path $assets 'Small.png') 44
New-GlassLogo (Join-Path $assets 'Store.png') 50
New-GlassLogo (Join-Path $assets 'Tile.png') 150
# Both launchers use the same high-resolution artwork as the installed app.
# An ICO directory can reference the PNG directly, with its payload at byte 22.
$icon = Join-Path $output 'GlassSetup.ico'
$tile = [IO.File]::ReadAllBytes((Join-Path $assets 'Tile.png'))
$ico = [IO.BinaryWriter]::new([IO.File]::Open($icon, 'CreateNew', 'Write', 'None'))
try {
    $ico.Write([byte[]](0,0,1,0,1,0,150,150,0,0,1,0,32,0))
    $ico.Write([int]$tile.Length)
    $ico.Write([int]22)
    $ico.Write($tile)
} finally { $ico.Dispose() }
$manifest.Save((Join-Path $stage 'AppxManifest.xml'))

Set-GlassSignature $exe
Set-GlassSignature $helper
Set-GlassSignature (Join-Path $stage 'tools\Update-Glass.ps1')
foreach ($file in 'Manage-Glass.ps1', 'Setup-Glass.ps1') {
    $scriptPath = Join-Path $stage "packaging\$file"
    Set-GlassSignature $scriptPath
    # Keep the kit and packaged validators byte-identical, including timestamps.
    $copy = Join-Path $output $file
    [IO.File]::Copy($scriptPath, $copy)
    Assert-GlassSignature $copy
}
& $pack pack /d $stage /p $msix /h SHA256
if ($LASTEXITCODE -ne 0) { throw 'MSIX validation or packing failed.' }
Set-GlassSignature $msix
foreach ($file in 'New-GlassRestorePoint.ps1', 'Test-GlassDeployment.ps1') {
    $copy = Join-Path $output $file
    [IO.File]::Copy((Join-Path $PSScriptRoot $file), $copy)
    Set-GlassSignature $copy
}

if ($StageSelfSigned) {
    [IO.File]::WriteAllBytes((Join-Path $output 'Glass.cer'), $cert.RawData)
    Write-Warning 'Staging only. Trust verification must pass on the intended test system before deployment.'
}
$record = Join-Path $output 'Release.json'
$setupHash = (Get-FileHash -LiteralPath (Join-Path $output 'Setup-Glass.ps1')).Hash
$metadata = [ordered]@{
    Name = $identity.GetAttribute('Name')
    Version = $identity.Version
    Publisher = $cert.Subject
    Signer = $cert.Thumbprint
    Architecture = $identity.ProcessorArchitecture
    StartupTask = 'GlassDesktop'
    ProviderProfile = $providers
    SourceExecutable = $ExecutableHash
    SourceCloseHelper = $CloseHelperHash
    CloseHelper = (Get-FileHash -LiteralPath $helper).Hash
    Executable = (Get-FileHash -LiteralPath $exe).Hash
    Package = (Get-FileHash -LiteralPath $msix).Hash
    Controller = (Get-FileHash -LiteralPath (Join-Path $output 'Manage-Glass.ps1')).Hash
    RestorePoint = (Get-FileHash -LiteralPath (Join-Path $output 'New-GlassRestorePoint.ps1')).Hash
    Rehearsal = (Get-FileHash -LiteralPath (Join-Path $output 'Test-GlassDeployment.ps1')).Hash
    Setup = $setupHash
}
if ($PreviousRelease) {
    $metadata['RecoveryVersion'] = $previousVersion
    $metadata['RecoveryHash'] = $PreviousHash.ToUpperInvariant()
}
$metadata | ConvertTo-Json | Out-File -LiteralPath $record -Encoding UTF8 -NoClobber
$setup = Join-Path $output 'GlassSetup.exe'
$releaseHash = (Get-FileHash -LiteralPath $record).Hash
New-GlassSetup (Join-Path $PSScriptRoot 'GlassSetup.cs') $setup $identity.Version $cert.Thumbprint $releaseHash $setupHash -Icon $icon
Set-GlassSignature $setup
if ($Standalone) {
    $version = [version]$identity.Version
    $single = Join-Path $output "Glass-Setup-$($version.ToString(3)).exe"
    $checks = @{
        Kit = $output
        Thumbprint = $cert.Thumbprint
        SetupHash = (Get-FileHash -LiteralPath $setup).Hash
        ReleaseHash = $releaseHash
    }
    New-GlassStandalone @checks -OutputFile $single -Version $version -Icon $icon
    Set-GlassSignature $single
    & (Join-Path $PSScriptRoot 'Test-GlassStandalone.ps1') @checks -Standalone $single
    Get-FileHash -LiteralPath $single -Algorithm SHA256 | Format-List Path, Hash
}
Get-FileHash -LiteralPath $setup -Algorithm SHA256 | Format-List Path, Hash
Get-FileHash -LiteralPath $record -Algorithm SHA256 | Format-List Path, Hash
