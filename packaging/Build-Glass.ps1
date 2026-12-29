#Requires -Version 5.1
#Requires -PSEdition Desktop
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExecutableHash,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$CloseHelperHash,
    [switch]$StageSelfSigned
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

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
}

function New-GlassSetup([string]$Source, [string]$OutputFile, [string]$Version,
                        [string]$Signer, [string]$ReleaseHash, [string]$ScriptHash) {
    if ($Version -notmatch '^\d+\.\d+\.\d+\.\d+$' -or $Signer -notmatch '^[0-9a-f]{40}$' -or
        $ReleaseHash -notmatch '^[0-9a-f]{64}$' -or $ScriptHash -notmatch '^[0-9a-f]{64}$' -or
        (Test-Path -LiteralPath $OutputFile)) { throw 'Invalid setup build inputs.' }
    $code = [IO.File]::ReadAllText($Source).Replace('@VERSION@', $Version).Replace('@SIGNER@', $Signer).
        Replace('@RELEASE@', $ReleaseHash.ToUpperInvariant()).Replace('@SCRIPT@', $ScriptHash.ToUpperInvariant())
    $options = [CodeDom.Compiler.CompilerParameters]::new()
    $options.GenerateExecutable = $true
    $options.OutputAssembly = $OutputFile
    $options.CompilerOptions = '/target:winexe /platform:x64 /optimize+'
    $options.ReferencedAssemblies.AddRange([string[]]@('System.dll','System.Windows.Forms.dll'))
    $compiler = [Microsoft.CSharp.CSharpCodeProvider]::new()
    try {
        $result = $compiler.CompileAssemblyFromSource($options, $code)
        if ($result.Errors.HasErrors) { throw "Glass Setup build failed. $($result.Errors[0])" }
    } finally { $compiler.Dispose() }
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
} elseif (-not $cert.HasPrivateKey -or -not $cert.Verify() -or '1.3.6.1.5.5.7.3.3' -notin $uses) {
    throw 'Choose an existing trusted code signing certificate with an accessible private key.'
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
if ($drive.DriveType -ne 'Fixed' -or $drive.AvailableFreeSpace -lt 256MB -or
    [IO.DriveInfo]::new([IO.Path]::GetPathRoot([IO.Path]::GetTempPath())).AvailableFreeSpace -lt 256MB) {
    throw 'A fixed build drive and 256 MiB free on both build and temporary volumes are required.'
}
$prefix = if ($StageSelfSigned) { 'Pending-Glass' } else { 'Glass' }
$output = Join-Path $target ("$prefix-$($identity.Version)-" + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $output 'payload'
$assets = Join-Path $stage 'Assets'
$exe = Join-Path $stage 'glass.exe'
$helper = Join-Path $stage 'glass-close.exe'
$msix = Join-Path $output 'Glass.msix'
[void][IO.Directory]::CreateDirectory($assets)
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
Copy-GlassBinary (Join-Path $root 'target\release\glass-close.exe') $helper $CloseHelperHash
$guide = Join-Path $root 'docs\accounts.html'
$helpFile = Get-Item -LiteralPath $guide
if ($helpFile.PSIsContainer -or $helpFile.Length -gt 1MB -or
    ($helpFile.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid account guide.' }
$guideHash = (Get-FileHash -LiteralPath $guide).Hash
$guideTarget = Join-Path $stage 'accounts.html'
[IO.File]::Copy($guide, $guideTarget)
if ((Get-FileHash -LiteralPath $guideTarget).Hash -ne $guideHash) { throw 'Guide changed during staging.' }
Add-Type -AssemblyName System.Drawing
New-GlassLogo (Join-Path $assets 'Small.png') 44
New-GlassLogo (Join-Path $assets 'Store.png') 50
New-GlassLogo (Join-Path $assets 'Tile.png') 150
$manifest.Save((Join-Path $stage 'AppxManifest.xml'))

foreach ($item in $exe, $helper, $msix) {
    if ($item -eq $msix) {
        & $pack pack /d $stage /p $msix /h SHA256
        if ($LASTEXITCODE -ne 0) { throw 'MSIX validation or packing failed.' }
    }
    & $sign sign /fd SHA256 /s My /sha1 $Thumbprint $item
    if ($LASTEXITCODE -ne 0) { throw "Signing failed for $item" }
    if (!$StageSelfSigned) {
        & $sign verify /pa $item
        if ($LASTEXITCODE -ne 0) { throw "Trust validation failed for $item" }
    }
    Assert-GlassSignature $item
}
foreach ($file in 'Manage-Glass.ps1', 'New-GlassRestorePoint.ps1', 'Test-GlassDeployment.ps1', 'Setup-Glass.ps1') {
    $copy = Join-Path $output $file
    [IO.File]::Copy((Join-Path $PSScriptRoot $file), $copy)
    $result = Set-AuthenticodeSignature -LiteralPath $copy -Certificate $cert -HashAlgorithm SHA256
    if (!$StageSelfSigned -and $result.Status -ne 'Valid') { throw "Script signing failed for $file" }
    Assert-GlassSignature $copy
}

if ($StageSelfSigned) {
    [IO.File]::WriteAllBytes((Join-Path $output 'Glass.cer'), $cert.RawData)
    Write-Warning 'Staging only. Trust verification must pass on the intended test system before deployment.'
}
$record = Join-Path $output 'Release.json'
$setupHash = (Get-FileHash -LiteralPath (Join-Path $output 'Setup-Glass.ps1')).Hash
[ordered]@{
    Name = $identity.GetAttribute('Name')
    Version = $identity.Version
    Publisher = $cert.Subject
    Signer = $cert.Thumbprint
    Architecture = $identity.ProcessorArchitecture
    StartupTask = 'GlassDesktop'
    SourceExecutable = $ExecutableHash
    SourceCloseHelper = $CloseHelperHash
    CloseHelper = (Get-FileHash -LiteralPath $helper).Hash
    Executable = (Get-FileHash -LiteralPath $exe).Hash
    Package = (Get-FileHash -LiteralPath $msix).Hash
    Controller = (Get-FileHash -LiteralPath (Join-Path $output 'Manage-Glass.ps1')).Hash
    RestorePoint = (Get-FileHash -LiteralPath (Join-Path $output 'New-GlassRestorePoint.ps1')).Hash
    Rehearsal = (Get-FileHash -LiteralPath (Join-Path $output 'Test-GlassDeployment.ps1')).Hash
    Setup = $setupHash
} | ConvertTo-Json | Out-File -LiteralPath $record -Encoding UTF8 -NoClobber
$setup = Join-Path $output 'GlassSetup.exe'
New-GlassSetup (Join-Path $PSScriptRoot 'GlassSetup.cs') $setup $identity.Version $cert.Thumbprint (Get-FileHash -LiteralPath $record).Hash $setupHash
& $sign sign /fd SHA256 /s My /sha1 $Thumbprint $setup
if ($LASTEXITCODE -ne 0) { throw 'Glass Setup signing failed.' }
Assert-GlassSignature $setup
Get-FileHash -LiteralPath $setup -Algorithm SHA256 | Format-List Path, Hash
Get-FileHash -LiteralPath $record -Algorithm SHA256 | Format-List Path, Hash
