<#
.SYNOPSIS
Preview or reset model access for one explicitly selected configuration.
.DESCRIPTION
Defaults to the old Windows application root. The preview is read-only; -Apply removes
only the models field and listed sidecars. It does not remove system credentials,
application settings, conversations, logs, skills, or the parent directory.
#>
[CmdletBinding()]
param(
    [string]$ConfigPath,
    [switch]$Apply
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'storage-maintenance-common.ps1')
if (-not $ConfigPath) {
    if (-not $env:LOCALAPPDATA) { throw 'LOCALAPPDATA is unavailable; specify -ConfigPath.' }
    $ConfigPath = Join-Path $env:LOCALAPPDATA 'CodebaseAgent/config.json'
}
$config = Get-StorageAbsolutePath $ConfigPath
$root = [IO.Path]::GetDirectoryName($config)
Assert-StorageDirectoryRoot $root
if ([IO.Path]::GetFileName($config) -in @('settings.json', 'AGENTS.md', 'AGENTS.override.md')) {
    throw 'Application settings and instructions are not model access cleanup targets.'
}

$configJson = $null
Assert-StorageChild $config $root
if (Test-Path -LiteralPath $config) {
    Assert-StorageTree $config $root
    $value = Read-StorageConfig $config
    $value.PSObject.Properties.Remove('models')
    $configJson = ConvertTo-StorageConfigJson $value
}
$suffixes = @('.bak', '.bak.tmp', '.rejected', '.rejected.tmp', '.lock', '.tmp',
    '.model-memory.json', '.model-memory.tmp', '.model-state.json', '.model-state.tmp',
    '.model-cache.json', '.model-cache.tmp', '.siwc')
$targets = @()
$paths = @($suffixes | ForEach-Object { $config + $_ })
if (Test-Path -LiteralPath $root) {
    $backupPrefix = [IO.Path]::GetFileName($config) + '.permission-acceptance-'
    $paths += @(Get-ChildItem -LiteralPath $root -Force | Where-Object {
        $_.Name.StartsWith($backupPrefix, [StringComparison]::OrdinalIgnoreCase) -and
        $_.Name.EndsWith('.backup', [StringComparison]::OrdinalIgnoreCase)
    } | ForEach-Object { $_.FullName })
}
foreach ($path in $paths) {
    Assert-StorageChild $path $root
    if (-not (Test-Path -LiteralPath $path)) { continue }
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer -ne ($path -eq ($config + '.siwc'))) {
        throw 'A model access file or account directory has an unexpected type; nothing was removed.'
    }
    Assert-StorageTree $path $root
    $targets += $path
}
if ($Apply) { Assert-CbaStopped }
if ($null -ne $configJson) {
    if ($Apply) {
        $stage = $config + '.' + [guid]::NewGuid().ToString('N') + '.tmp'
        Assert-StorageChild $stage $root
        try {
            [IO.File]::WriteAllText($stage, $configJson, (New-Object Text.UTF8Encoding($false)))
            Assert-StorageTree $config $root
            [IO.File]::Replace($stage, $config, [NullString]::Value)
        } finally {
            if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Force }
        }
        Write-Output "RESET MODELS $config"
    } else { Write-Output "WOULD RESET MODELS $config" }
}
foreach ($path in $targets) {
    if ($Apply) {
        Assert-StorageTree $path $root
        Remove-Item -LiteralPath $path -Recurse -Force
        Write-Output "REMOVED $path"
    } else {
        Write-Output "WOULD REMOVE $path"
    }
}
if ($targets.Count -eq 0 -and $null -eq $configJson) { Write-Output 'No matching model access files.' }
Write-Output 'System credential entries and environment variables are unchanged.'
