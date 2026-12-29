#requires -Version 7.2
<#
.SYNOPSIS
Registers the optional status helper in an otherwise unused user hooks.json.
.DESCRIPTION
Enable requires a scanned executable and its SHA-256. Remove accepts the same
hash and refuses to touch changed registration or helper files. Codex handles
its own trust review. Never edit config.toml, trust entries or plugin hooks.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Enable','Remove')][string]$Action,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$Hash,
    [string]$Executable
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows -or !$env:CODEX_HOME) { throw 'Expected an explicit Codex home on Windows.' }
$user = [Security.Principal.WindowsIdentity]::GetCurrent()
if ([Security.Principal.WindowsPrincipal]::new($user).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run as the desktop user.'
}
function Assert-GlassPath([string]$Path) {
    $entry = Get-Item -LiteralPath $Path -Force
    if ($entry.FullName -ne $Path -or $entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Unexpected path $Path"
    }
}
$programs = Join-Path $env:LOCALAPPDATA 'Programs'
$dir = Join-Path $programs 'Glass-Codex'
$target = Join-Path $dir 'glass-codex.exe'
$file = Join-Path $env:CODEX_HOME 'hooks.json'
Assert-GlassPath $env:CODEX_HOME
Assert-GlassPath $env:LOCALAPPDATA
Assert-GlassPath $programs
if ($target -notmatch '^[A-Za-z]:\\[a-zA-Z0-9_.\\-]+$') {
    throw 'Expected a simple absolute executable path with no shell metacharacters.'
}
$events = [ordered]@{}
foreach ($name in 'UserPromptSubmit','Stop','Interrupt') {
    $handler = [ordered]@{type='command';command=$target;async=$true;timeout=2}
    $events[$name] = @(@{hooks=@($handler)})
}
$json = ConvertTo-Json -InputObject @{hooks=$events} -Depth 8
if ($Action -eq 'Remove') {
    foreach ($item in $dir,$file,$target) { Assert-GlassPath $item }
    if ([IO.File]::ReadAllText($file) -cne $json -or (Get-FileHash -LiteralPath $target).Hash -ne $Hash) {
        throw 'The registration or binary changed. Preserve the modified files for review.'
    }
    Remove-Item -LiteralPath $file
    Remove-Item -LiteralPath $target
    if (!(Get-ChildItem -LiteralPath $dir -Force)) { [IO.Directory]::Delete($dir) }
    return
}
if ((Test-Path -LiteralPath $file) -or (Test-Path -LiteralPath $dir)) {
    throw 'Registration or program directory already present. No changes made.'
}
Assert-GlassPath $Executable
if ((Get-FileHash -LiteralPath $Executable).Hash -ne $Hash) { throw 'Unexpected build.' }

# Restrict the two new locations to this user, SYSTEM and local administrators.
$folder = [Security.AccessControl.DirectorySecurity]::new()
$config = [Security.AccessControl.FileSecurity]::new()
$folder.SetAccessRuleProtection($true,$false)
$config.SetAccessRuleProtection($true,$false)
foreach ($sid in $user.User.Value,'S-1-5-18','S-1-5-32-544') {
    $id = [Security.Principal.SecurityIdentifier]::new($sid)
    $folder.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $id,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
    $config.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($id,'FullControl','Allow'))
}
[IO.FileSystemAclExtensions]::Create([IO.DirectoryInfo]::new($dir),$folder)
Assert-GlassPath $dir
[IO.File]::Copy($Executable,$target,$false)
Assert-GlassPath $target
if ((Get-FileHash -LiteralPath $target).Hash -ne $Hash) { throw 'Copy verification failed.' }
$stream = [IO.FileSystemAclExtensions]::Create([IO.FileInfo]::new($file),
    'CreateNew','Write','None',4096,'None',$config)
try { $stream.Write([Text.Encoding]::UTF8.GetBytes($json)) } finally { $stream.Dispose() }
if ([IO.File]::ReadAllText($file) -cne $json) { throw 'Registration verification failed.' }
Write-Output 'Registered. Review the three status hooks in Codex.'
