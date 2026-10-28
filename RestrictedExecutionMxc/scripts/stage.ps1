[CmdletBinding()]
param(
    [string]$Destination = 'local/stage',
    [ValidateSet('debug', 'release')][string]$Profile = 'debug',
    [switch]$ValidateOnly
)

$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$workspaceRoot = [IO.Path]::GetFullPath((Split-Path -Parent $projectRoot))
$separator = [IO.Path]::DirectorySeparatorChar
$workspacePrefix = $workspaceRoot.TrimEnd('\', '/') + $separator
$projectPrefix = $projectRoot.TrimEnd('\', '/') + $separator
$localPrefix = (Join-Path $projectRoot 'local').TrimEnd('\', '/') + $separator
$stageRoot = if ([IO.Path]::IsPathRooted($Destination)) {
    [IO.Path]::GetFullPath($Destination)
} else { [IO.Path]::GetFullPath((Join-Path $projectRoot $Destination)) }
$comparison = [StringComparison]::OrdinalIgnoreCase
if (-not $stageRoot.StartsWith($workspacePrefix, $comparison)) { throw 'Destination must be a new directory inside this workspace.' }
if ($stageRoot.Equals($projectRoot, $comparison) -or
    ($stageRoot.StartsWith($projectPrefix, $comparison) -and -not $stageRoot.StartsWith($localPrefix, $comparison))) {
    throw 'Destinations inside the project must be below local/ to protect source and build files.'
}
$relativeDestination = $stageRoot.Substring($workspacePrefix.Length)
if (($relativeDestination -split '[\\/]') -contains '.git') { throw 'Destination must not be inside Git metadata.' }
if (Test-Path -LiteralPath $stageRoot) { throw 'Destination already exists. Choose a new directory; staging never deletes or merges prior output.' }
# Reject junction/symlink ancestors so lexical containment cannot escape the workspace.
$ancestor = Split-Path -Parent $stageRoot
while ($ancestor -and $ancestor.StartsWith($workspaceRoot, $comparison)) {
    if (Test-Path -LiteralPath $ancestor) {
        $item = Get-Item -LiteralPath $ancestor -Force
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Destination ancestors must not be reparse points.' }
    }
    if ($ancestor.Equals($workspaceRoot, $comparison)) { break }
    $ancestor = Split-Path -Parent $ancestor
}
$sourceEntries = @('Cargo.toml', 'Cargo.lock', 'src', 'tests', 'scripts', 'docs', 'licenses', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'README.md', 'AGENTS.md', '.gitignore', '.gitattributes')
$binaries = @('mxc-helper.exe', 'mxc-capabilities.exe')
$artifactRoot = Join-Path $projectRoot "target/$Profile"
foreach ($entry in $sourceEntries) {
    if (-not (Test-Path -LiteralPath (Join-Path $projectRoot $entry))) { throw "Required source entry missing: $entry" }
}
foreach ($binary in $binaries) {
    if (-not (Test-Path -LiteralPath (Join-Path $artifactRoot $binary) -PathType Leaf)) { throw "Build artifact missing: $binary ($Profile). Build explicitly before staging." }
}
if ($ValidateOnly) {
    Write-Output "Staging inputs valid: $stageRoot . No files copied; binaries not executed."
    return
}
$sourceRoot = Join-Path $stageRoot 'source'
$binaryRoot = Join-Path $stageRoot 'bin'
New-Item -ItemType Directory -Path $sourceRoot -Force | Out-Null
New-Item -ItemType Directory -Path $binaryRoot -Force | Out-Null
foreach ($entry in $sourceEntries) { Copy-Item -LiteralPath (Join-Path $projectRoot $entry) -Destination $sourceRoot -Recurse }
foreach ($binary in $binaries) { Copy-Item -LiteralPath (Join-Path $artifactRoot $binary) -Destination $binaryRoot }
foreach ($entry in @('LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'licenses')) {
    Copy-Item -LiteralPath (Join-Path $projectRoot $entry) -Destination $stageRoot -Recurse
}
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $inventory = Get-ChildItem -LiteralPath $stageRoot -File -Recurse | Sort-Object FullName | ForEach-Object {
        $hash = [BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes($_.FullName))).Replace('-', '').ToLowerInvariant()
        $relative = $_.FullName.Substring($stageRoot.Length + 1).Replace('\', '/')
        "$hash  $relative"
    }
    [IO.File]::WriteAllLines((Join-Path $stageRoot 'SHA256SUMS.txt'), [string[]]$inventory, [Text.UTF8Encoding]::new($false))
}
finally { $sha.Dispose() }
Write-Output "Staged existing $Profile artifacts and Cargo source at $stageRoot"
Write-Output 'No compilation, installation, PATH change, capability probe, or workload execution was performed.'
