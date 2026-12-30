#Requires -Version 5.1
#Requires -PSEdition Desktop
# Synthetic policy checks. Never invoke the build, sign files or use a certificate store.
[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$errors = $null
$source = Join-Path $PSScriptRoot 'Build-Glass.ps1'
$ast = [Management.Automation.Language.Parser]::ParseFile($source,[ref]$null,[ref]$errors)
if ($errors.Count) { throw $errors[0] }
foreach ($item in $ast.EndBlock.Statements) {
    if ($item -is [Management.Automation.Language.FunctionDefinitionAst] -and
        $item.Name -in 'Get-GlassProviderProfile','Assert-GlassTimestampServer','Assert-GlassPublicChain','Assert-GlassSignature','Set-GlassSignature') {
        . ([scriptblock]::Create($item.Extent.Text))
    }
}

function Assert-Refused([scriptblock]$Check, [string]$Reason) {
    try { & $Check } catch {
        if ($_.Exception.Message -notlike "*$Reason*") { throw }
        return
    }
    throw "Expected refusal for $Check"
}

$spotify = 'B'*32
$discord = '1'*18
$gmail = '32-test_15.apps.googleusercontent.com'
$sample = ('x'*65530) + $spotify + ':' + $discord + ':' + $gmail
function Test-Profile($Music,$Voice,$Mail,[bool]$Manual=$false,[bool]$Private=$false) {
    $reader = [IO.StringReader]::new($sample)
    try { Get-GlassProviderProfile $reader $Music $Voice $Mail $Manual $Private }
    finally { $reader.Dispose() }
}
if ((Test-Profile $spotify $discord $gmail) -cne 'SDG' -or (Test-Profile $spotify $discord '') -cne 'SD-' -or
    (Test-Profile '' '' '' $true $true) -cne '---') { throw 'Incorrect publisher profile.' }
Assert-Refused { Test-Profile '' $discord '' } 'required'
Assert-Refused { Test-Profile $spotify '' '' $false $true } 'required'
Assert-Refused { Test-Profile '' '' '' $true } 'private staging'
Assert-Refused { Test-Profile ('A'*32) $discord '' } 'lacks'
Assert-Refused { Test-Profile $spotify ('9'*20) '' } 'Invalid Discord'
Assert-Refused { Test-Profile $spotify $discord 'secret' } 'Invalid Google'
Assert-Refused { Test-Profile ($spotify + [char]10) $discord '' } 'Invalid Spotify'
Write-Output 'Passed synthetic publisher identity, missing configuration, stale binary and private override checks.'

$TimestampServer = 'https://timestamp.example.org/rfc3161'
Assert-GlassTimestampServer $TimestampServer $false
Assert-GlassTimestampServer 'http://timestamp.example.org' $false
Assert-GlassTimestampServer '' $true
Assert-Refused { Assert-GlassTimestampServer $TimestampServer $true } 'Private staging'
foreach ($invalid in '','ftp://example.org','http://localhost','http://127.0.0.1','https://test@example.org',
    'https://example.org/key?token=a','https://example.org/#fragment','file:///test') {
    Assert-Refused { Assert-GlassTimestampServer $invalid $false } 'RFC 3161'
}
foreach ($invalid in $null, @{Subject='CN=Test'; Issuer='CN=Test'}, @{Subject='CN=Glass Local Signing'; Issuer='CN=CA'}) {
    Assert-Refused { Assert-GlassPublicChain $invalid '1.3.6.1.5.5.7.3.3' } 'issued certificate'
}

& {
    $StageSelfSigned = $false
    $Thumbprint = 'A' * 40
    $cert = @{Thumbprint=$Thumbprint}
    $fixture = @{Status='Valid'; SignerCertificate=$cert; TimeStamperCertificate=@{Trusted=$true}}
    $calls = [Collections.Generic.List[string]]::new()
    $signCode = 0
    $verifyCode = 0
    $sign = {
        $calls.Add($args -join ' ')
        $code = if ($args[0] -eq 'sign') { $signCode } else { $verifyCode }
        Set-Variable -Scope 1 -Name LASTEXITCODE -Value $code
    }
    function Assert-GlassPublicChain($Certificate, $Purpose) {
        if (!$Certificate -or !$Certificate.Trusted -or $Purpose -ne '1.3.6.1.5.5.7.3.8') { throw 'Missing trusted timestamp' }
    }
    function Get-AuthenticodeSignature($LiteralPath) { $fixture }
    function Set-AuthenticodeSignature($LiteralPath, $Certificate, $HashAlgorithm) {
        $calls.Add("Private $LiteralPath $HashAlgorithm")
    }
    foreach ($file in 'glass.exe','glass-close.exe','Glass.msix','Update-Glass.ps1','Setup-Glass.ps1','GlassSetup.exe') {
        $calls.Clear()
        Set-GlassSignature $file
        if ($calls.Count -ne 2 -or $calls[0] -cne "sign /fd SHA256 /s My /sha1 $Thumbprint /tr $TimestampServer /td SHA256 $file" -or
            $calls[1] -cne "verify /pa /tw $file") { throw "Incorrect public signing arguments for $file" }
    }
    $signCode = 2
    Assert-Refused { Set-GlassSignature 'glass.exe' } 'Signing failed'
    $signCode = 0
    $verifyCode = 2
    Assert-Refused { Set-GlassSignature 'glass.exe' } 'timestamp validation failed'
    $verifyCode = 0
    foreach ($stamp in $null, @{Trusted=$false}) {
        $fixture.TimeStamperCertificate = $stamp
        Assert-Refused { Set-GlassSignature 'Glass.msix' } 'Missing trusted timestamp'
    }
    $fixture.SignerCertificate = @{Thumbprint='B'*40}
    Assert-Refused { Set-GlassSignature 'GlassSetup.exe' } 'publisher check failed'
    $fixture.SignerCertificate = $cert
    $fixture.Status = 'HashMismatch'
    Assert-Refused { Set-GlassSignature 'Setup-Glass.ps1' } 'publisher check failed'
    $fixture.Status = 'Valid'
    $StageSelfSigned = $true
    $calls.Clear()
    Set-GlassSignature 'Update-Glass.ps1'
    Set-GlassSignature 'Glass.msix'
    if ($calls.Count -ne 2 -or $calls[0] -cne 'Private Update-Glass.ps1 SHA256' -or
        $calls[1] -cne "sign /fd SHA256 /s My /sha1 $Thumbprint Glass.msix") { throw 'Unexpected private staging arguments.' }
}
Write-Output 'Offline Glass signing policy checks passed.'
