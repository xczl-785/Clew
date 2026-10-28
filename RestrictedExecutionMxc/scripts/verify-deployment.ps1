[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$StageRoot,
    [switch]$Offline,
    [switch]$ValidateOnly
)

$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$stage = (Resolve-Path -LiteralPath $StageRoot).ProviderPath.TrimEnd('\', '/')
$prefix = $stage + [IO.Path]::DirectorySeparatorChar
$comparison = [StringComparison]::OrdinalIgnoreCase
$manifest = Join-Path $stage 'SHA256SUMS.txt'
$helper = Join-Path $stage 'bin/mxc-helper.exe'
if (-not (Test-Path -LiteralPath $helper -PathType Leaf)) { throw 'Staged bin/mxc-helper.exe is missing.' }
if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) { throw 'SHA256SUMS.txt is missing.' }
# Inventory integrity is not a publisher signature. Reject aliases and traversal
# so every checked byte belongs to the explicitly selected deployment directory.
$items = @((Get-Item -LiteralPath $stage -Force)) + @(Get-ChildItem -LiteralPath $stage -Recurse -Force)
foreach ($item in $items) {
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Deployment must not contain reparse points.' }
}
$listed = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
function Get-PayloadHash([string]$Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($Path)
    try { [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
    finally { $stream.Dispose(); $sha.Dispose() }
}
foreach ($line in Get-Content -LiteralPath $manifest -Encoding UTF8) {
    if ($line -notmatch '^([0-9a-fA-F]{64})  (.+)$') { throw 'Malformed SHA256SUMS entry.' }
    $expectedHash = $Matches[1]
    $relative = $Matches[2]
    if ([IO.Path]::IsPathRooted($relative) -or $relative.Contains(':') -or
        (($relative -split '[\\/]') -contains '..')) { throw 'Invalid inventory path.' }
    $file = [IO.Path]::GetFullPath((Join-Path $stage $relative))
    if (-not $file.StartsWith($prefix, $comparison) -or $file.Equals($manifest, $comparison)) { throw 'Inventory path escapes payload.' }
    if (-not $listed.Add($file)) { throw 'Duplicate inventory path.' }
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Inventory file missing: $relative" }
    if ((Get-PayloadHash $file) -ne $expectedHash) { throw "SHA256 mismatch: $relative" }
}
foreach ($file in $items | Where-Object { -not $_.PSIsContainer }) {
    if (-not $file.FullName.Equals($manifest, $comparison) -and -not $listed.Contains($file.FullName)) {
        throw "Unlisted deployment file: $($file.FullName)"
    }
}
if (-not $listed.Contains($helper)) { throw 'Helper is absent from the inventory.' }
Write-Output "Deployment inventory verified: $($listed.Count) files at $stage"
if ($ValidateOnly) { return }
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'Deployment execution requires Windows.' }
$previousHelper = $env:MXC_TEST_DEPLOYMENT_HELPER
$previousCargoHome = $env:CARGO_HOME
Push-Location $projectRoot
try {
    $env:MXC_TEST_DEPLOYMENT_HELPER = $helper
    $env:CARGO_HOME = Join-Path $projectRoot 'local/cargo-home'
    $cargoArguments = @('test', '--locked', '--test', 'deployment')
    if ($Offline) { $cargoArguments += '--offline' }
    $cargoArguments += @('staged_helper_arguments_exit_output_and_reclamation', '--', '--exact', '--ignored', '--nocapture', '--test-threads=1')
    & cargo @cargoArguments
    if ($LASTEXITCODE -ne 0) { throw "Deployment smoke failed (exit $LASTEXITCODE)." }
}
finally {
    $env:MXC_TEST_DEPLOYMENT_HELPER = $previousHelper
    $env:CARGO_HOME = $previousCargoHome
    Pop-Location
}
