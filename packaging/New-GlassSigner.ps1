#Requires -Version 5.1
#Requires -PSEdition Desktop
# Creates a personal signing identity only. Never grant trust on the build PC.
[CmdletBinding(SupportsShouldProcess)]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$subject = 'CN=Glass Local Signing'
if (Get-ChildItem Cert:\CurrentUser\My | Where-Object Subject -eq $subject) {
    throw 'A Glass signing identity already exists. Verify and reuse its thumbprint.'
}
if (!$PSCmdlet.ShouldProcess('CurrentUser\My', 'Create non-exportable Glass code-signing key')) { return }
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject -FriendlyName 'Glass local packages' -CertStoreLocation 'Cert:\CurrentUser\My' -Provider 'Microsoft Software Key Storage Provider' -KeyAlgorithm RSA -KeyLength 3072 -KeyExportPolicy NonExportable -KeyUsage DigitalSignature -HashAlgorithm SHA256 -NotAfter (Get-Date).AddYears(2) -TextExtension '2.5.29.19={critical}{text}CA=0'
if (!$cert.HasPrivateKey -or $cert.Subject -ne $subject) { throw 'Unexpected signing identity.' }
$cert | Format-List Subject,Thumbprint,NotAfter
