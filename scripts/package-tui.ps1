<#
.SYNOPSIS
Build and package a standalone Clew TUI archive (.zip + .sha256) for Windows x64.
.DESCRIPTION
Reuses scripts/dev-install.ps1 to stage clew.exe, mxc/0.1.0/mxc-helper.exe, and licenses/,
then packages them into dist/clew-<version>-windows-x64.zip (plus a stable alias if requested).
#>
[CmdletBinding()]
param(
    [string]$Version,
    [string]$OutputDir,
    [switch]$SkipBuild,
    [switch]$AlsoLatestAlias
)

$ErrorActionPreference = 'Stop'
$sourceRoot = Split-Path -Parent $PSScriptRoot

if (-not $Version) {
    $cargoToml = Get-Content -Raw (Join-Path $sourceRoot 'Cargo.toml')
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw 'Could not determine version from Cargo.toml.'
    }
}
$Version = $Version.TrimStart('v')

if (-not $OutputDir) {
    $OutputDir = Join-Path $sourceRoot 'dist'
}
$OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
[IO.Directory]::CreateDirectory($OutputDir) | Out-Null

$stageRoot = Join-Path ([IO.Path]::GetTempPath()) ('clew-tui-package-' + [guid]::NewGuid().ToString('N'))
try {
    $devInstall = Join-Path $PSScriptRoot 'dev-install.ps1'
    $installArgs = @(
        '-NoProfile',
        '-ExecutionPolicy', 'Bypass',
        '-File', $devInstall,
        '-Release',
        '-InstallRoot', $stageRoot,
        '-NoPathUpdate'
    )
    if ($SkipBuild) { $installArgs += '-SkipBuild' }

    & powershell.exe @installArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Staging Clew TUI failed with exit code $LASTEXITCODE."
    }

    $binDir = Join-Path $stageRoot 'bin'
    if (-not (Test-Path -LiteralPath (Join-Path $binDir 'clew.exe') -PathType Leaf)) {
        throw 'Staged clew.exe not found.'
    }
    if (-not (Test-Path -LiteralPath (Join-Path $binDir 'mxc/0.1.0/mxc-helper.exe') -PathType Leaf)) {
        throw 'Staged mxc-helper.exe not found.'
    }

    $archiveName = "clew-$Version-windows-x64.zip"
    $archivePath = Join-Path $OutputDir $archiveName
    if (Test-Path -LiteralPath $archivePath) { Remove-Item -LiteralPath $archivePath -Force }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($binDir, $archivePath, [IO.Compression.CompressionLevel]::Optimal, $false)

    $sha256 = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($archivePath)
        try {
            $hash = ([BitConverter]::ToString($sha256.ComputeHash($stream)) -replace '-', '').ToLowerInvariant()
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha256.Dispose()
    }
    $shaPath = "$archivePath.sha256"
    [IO.File]::WriteAllText($shaPath, "$hash  $archiveName`n", [Text.UTF8Encoding]::new($false))

    Write-Host "Packaged TUI archive: $archivePath"
    Write-Host "SHA256: $hash"

    if ($AlsoLatestAlias) {
        $aliasName = 'clew-windows-x64.zip'
        $aliasPath = Join-Path $OutputDir $aliasName
        Copy-Item -LiteralPath $archivePath -Destination $aliasPath -Force
        [IO.File]::WriteAllText("$aliasPath.sha256", "$hash  $aliasName`n", [Text.UTF8Encoding]::new($false))
        Write-Host "Updated latest alias: $aliasPath"
    }
} finally {
    if (Test-Path -LiteralPath $stageRoot) {
        Remove-Item -LiteralPath $stageRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
