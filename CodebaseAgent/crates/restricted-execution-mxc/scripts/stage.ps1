[CmdletBinding()]
param(
    [string]$Destination = 'local/mxc-stage',
    [ValidateSet('debug', 'release')][string]$Profile = 'debug',
    [switch]$ValidateOnly
)

$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$workspaceRoot = [IO.Path]::GetFullPath((Join-Path $projectRoot '../..'))
$separator = [IO.Path]::DirectorySeparatorChar
$workspacePrefix = $workspaceRoot.TrimEnd('\', '/') + $separator
$localPrefix = (Join-Path $workspaceRoot 'local').TrimEnd('\', '/') + $separator
$stageRoot = if ([IO.Path]::IsPathRooted($Destination)) {
    [IO.Path]::GetFullPath($Destination)
} else { [IO.Path]::GetFullPath((Join-Path $workspaceRoot $Destination)) }
$comparison = [StringComparison]::OrdinalIgnoreCase
if (-not $stageRoot.StartsWith($workspacePrefix, $comparison)) { throw 'Destination must be a new directory inside this workspace.' }
if (-not $stageRoot.StartsWith($localPrefix, $comparison)) {
    throw 'Destination must be below workspace local/ to protect source and build files.'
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
$sourceEntries = @('Cargo.toml', 'src', 'tests', 'scripts', 'docs', 'licenses', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'README.md', 'AGENTS.md', '.gitignore', '.gitattributes')
$binaries = @('mxc-helper.exe', 'mxc-capabilities.exe')
$artifactRoot = Join-Path $workspaceRoot "target/$Profile"
$workspaceLock = Join-Path $workspaceRoot 'Cargo.lock'
if (-not (Test-Path -LiteralPath $workspaceLock -PathType Leaf)) { throw 'Workspace Cargo.lock is missing.' }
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
$moduleSourceRoot = Join-Path $sourceRoot 'crates/restricted-execution-mxc'
$binaryRoot = Join-Path $stageRoot 'bin'
New-Item -ItemType Directory -Path $moduleSourceRoot -Force | Out-Null
New-Item -ItemType Directory -Path $binaryRoot -Force | Out-Null
foreach ($entry in $sourceEntries) { Copy-Item -LiteralPath (Join-Path $projectRoot $entry) -Destination $moduleSourceRoot -Recurse }
Copy-Item -LiteralPath $workspaceLock -Destination (Join-Path $sourceRoot 'Cargo.lock')
Copy-Item -LiteralPath $workspaceLock -Destination (Join-Path $stageRoot 'workspace.Cargo.lock')
$bundleManifest = @'
[workspace]
members = ["crates/restricted-execution-mxc"]
default-members = ["crates/restricted-execution-mxc"]
resolver = "3"
'@
[IO.File]::WriteAllText((Join-Path $sourceRoot 'Cargo.toml'), $bundleManifest, [Text.UTF8Encoding]::new($false))
# A shared lock includes unrelated workspace members; prune only the generated
# copy offline. Refuse any dependency identity/checksum not in the source lock.
function Get-LockIdentities([string]$LockPath) {
    $identities = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($block in ([IO.File]::ReadAllText($LockPath) -split '(?m)^\[\[package\]\]\s*$' | Select-Object -Skip 1)) {
        $identity = @([regex]::Matches($block, '(?m)^(name|version|source|checksum) = "[^"\r\n]*"\r?$') | ForEach-Object { $_.Value.TrimEnd("`r") }) -join "`n"
        if (-not $identity) { throw 'Cannot read Cargo.lock package identity.' }
        [void]$identities.Add($identity)
    }
    return ,$identities
}
$originalIdentities = Get-LockIdentities $workspaceLock
& cargo update --offline --workspace --quiet --manifest-path (Join-Path $sourceRoot 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { throw 'Cannot prepare the bundle lock offline. Populate the workspace Cargo cache and stage to a new directory.' }
foreach ($identity in (Get-LockIdentities (Join-Path $sourceRoot 'Cargo.lock'))) {
    if (-not $originalIdentities.Contains($identity)) { throw 'Bundle dependency differs from the workspace lock; export refused.' }
}
& cargo metadata --offline --locked --no-deps --format-version 1 --manifest-path (Join-Path $sourceRoot 'Cargo.toml') | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Generated bundle is not a valid locked workspace.' }
$bundleReadme = @'
# MXC module delivery bundle

The maintained module is part of the CodebaseAgent workspace. This source/
directory is a generated minimal workspace for rebuilding the module alone;
it does not contain the CodebaseAgent application. workspace.Cargo.lock retains
the application lock for provenance. source/Cargo.lock is its offline-resolved
module subset; every package version/source/checksum is checked against the
application lock. Staging needs Cargo and its populated dependency index/cache.
Run from source/:

    cargo build --locked -p restricted-execution-mxc --features helper-backend --bins

The bin/ files are existing build artifacts, not rebuilt by staging. Source
references to the application documents describe the original repository and
are not standalone documentation links in this generated bundle.
'@
[IO.File]::WriteAllText((Join-Path $stageRoot 'BUNDLE.md'), $bundleReadme, [Text.UTF8Encoding]::new($false))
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
Write-Output "Staged existing $Profile artifacts and a minimal Cargo workspace at $stageRoot"
Write-Output 'Offline Cargo lock resolution only; no compilation, installation, PATH change, capability probe, or workload execution was performed.'
