# A one-shot example. Create only a fresh, paired file, never overwrite one.
[CmdletBinding(SupportsShouldProcess)]
param([Parameter(Mandatory)][string]$Path)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$local = [Environment]::GetFolderPath('LocalApplicationData')
$pattern = '\A' + [regex]::Escape($local) +
    '\\Packages\\Glass\.Desktop_[0-9a-z]{13}\\LocalCache\\GlassPills\\[0-9a-f]{32}\.json\z'
if ($Path -cnotmatch $pattern -or $Path -notmatch '\A[A-Z]:\\' -or
    [IO.Path]::GetFullPath($Path) -cne $Path) {
    throw 'Paste the path from Pair and copy path in Glass, without quotes.'
}

$directory = [IO.Path]::GetPathRoot($Path)
if ([IO.DriveInfo]::new($directory).DriveType -ne [IO.DriveType]::Fixed) {
    throw 'Use the paired folder on the local Windows drive.'
}
foreach ($part in [IO.Path]::GetDirectoryName($Path).Substring(3).Split('\')) {
    $directory = [IO.Path]::Combine($directory, $part)
    if ([IO.File]::GetAttributes($directory) -band [IO.FileAttributes]::ReparsePoint) {
        throw 'The path must not contain links or redirected folders.'
    }
}

$snapshot = @{
    value = [DateTime]::UtcNow.ToString('HH:mm:ss', [cultureinfo]::InvariantCulture) + ' UTC'
    detail = 'Captured once'
} | ConvertTo-Json -Compress
$bytes = [Text.Encoding]::UTF8.GetBytes($snapshot)
if ($PSCmdlet.ShouldProcess($Path, 'Create a one-time Glass reading')) {
    $file = [IO.File]::Open($Path, 'CreateNew', 'Write', 'None')
    try { $file.Write($bytes, 0, $bytes.Length) }
    finally { $file.Dispose() }
}
