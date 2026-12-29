#Requires -Version 5.1
#Requires -PSEdition Desktop
# Read-only check. Never start the installer, load it for execution or extract its contents.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Kit,
    [Parameter(Mandatory)][string]$Standalone,
    [Parameter(Mandatory)][ValidatePattern('\A[a-f0-9]{64}\z')][string]$SetupHash,
    [Parameter(Mandatory)][ValidatePattern('\A[a-f0-9]{64}\z')][string]$ReleaseHash,
    [Parameter(Mandatory)][ValidatePattern('\A[a-f0-9]{40}\z')][string]$Thumbprint,
    [ValidatePattern('\A[a-f0-9]{64}\z')][string]$StandaloneHash
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Use the reviewed path check without running the deployment script.
$errors = $null
$source = Join-Path $PSScriptRoot 'Manage-Glass.ps1'
$ast = [Management.Automation.Language.Parser]::ParseFile($source,[ref]$null,[ref]$errors)
if ($errors.Count) { throw $errors[0] }
$check = @($ast.EndBlock.Statements | Where-Object {
    $_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -ceq 'Assert-GlassPath'
})
if ($check.Count -ne 1) { throw 'Expected a single path validator.' }
. ([scriptblock]::Create($check[0].Extent.Text))

$files = [ordered]@{
    'GlassSetup.exe' = 1MB
    'Release.json' = 16KB
    'Setup-Glass.ps1' = 128KB
    'Manage-Glass.ps1' = 128KB
    'New-GlassRestorePoint.ps1' = 128KB
    'Test-GlassDeployment.ps1' = 128KB
    'Glass.msix' = 64MB
    'accounts.html' = 1MB
}
Assert-GlassPath $Kit
Assert-GlassPath $Standalone
$held = @{}
$installer = [IO.File]::OpenRead($Standalone)
try {
    if ($installer.Length -gt 72MB -or [IO.Path]::GetExtension($Standalone) -ine '.exe') {
        throw 'Expected a standalone Glass installer.'
    }
    if ($StandaloneHash -and (Get-FileHash -InputStream $installer).Hash -ne $StandaloneHash) {
        throw 'Standalone installer hash mismatch.'
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $Standalone
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $Thumbprint) {
        throw 'Windows could not verify the standalone installer and expected signer.'
    }
    foreach ($name in $files.Keys) {
        $path = Join-Path $Kit $name
        Assert-GlassPath $path
        $held[$name] = [IO.File]::OpenRead($path)
        if (!$held[$name].Length -or $held[$name].Length -gt $files[$name]) { throw "Invalid size for $name." }
    }
    & (Join-Path $PSScriptRoot 'Test-GlassSetup.ps1') -Kit $Kit -SetupHash $SetupHash -ReleaseHash $ReleaseHash -Thumbprint $Thumbprint
    $record = Get-Content -LiteralPath (Join-Path $Kit 'Release.json') -Encoding UTF8 -Raw | ConvertFrom-Json
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($Standalone)
    if ($record.PSObject.Properties['RecoveryHash'] -or $record.PSObject.Properties['RecoveryVersion'] -or
        $info.ProductName -cne 'Glass' -or $info.FileDescription -cne 'Glass Setup' -or
        $info.FileVersion -cne $record.Version -or $info.Comments -cne "Glass.Desktop Standalone SHA256 $($ReleaseHash.ToUpperInvariant())") {
        throw 'Standalone setup must match the standard signed release.'
    }

    # Reflection-only bytes avoid invoking the entry point or binding a file by assembly name.
    $assembly = [Reflection.Assembly]::ReflectionOnlyLoad([IO.File]::ReadAllBytes($Standalone))
    $names = $assembly.GetManifestResourceNames()
    if ($names.Length -ne $files.Count) { throw 'Unexpected standalone resource count.' }
    $embedded = [Reflection.ResourceLocation]::Embedded -bor [Reflection.ResourceLocation]::ContainedInManifestFile
    foreach ($name in $files.Keys) {
        if ($name -cnotin $names -or $assembly.GetManifestResourceInfo($name).ResourceLocation -ne $embedded) {
            throw "Missing or linked installer resource $name."
        }
        $resource = $assembly.GetManifestResourceStream($name)
        try {
            if ($resource.Length -ne $held[$name].Length -or
                (Get-FileHash -InputStream $resource).Hash -ne (Get-FileHash -InputStream $held[$name]).Hash) {
                throw "Standalone contents differ from the signed kit at $name."
            }
        } finally { $resource.Dispose() }
    }
    Write-Output "Verified the signed Glass $($record.Version) installer and all eight embedded files without launching Setup."
} finally {
    foreach ($file in $held.Values) { $file.Dispose() }
    $installer.Dispose()
}
