<#
.SYNOPSIS
Build and package a standalone Clew TUI archive (.zip + .sha256) for Windows x64.
.DESCRIPTION
Builds release by default; -Debug selects debug. -StageDir writes binaries and notices
directly to a private staging directory without packaging or installation.
-Install installs the completed archive using scripts/install.ps1.
#>
[CmdletBinding()]
param(
    [string]$Version,
    [string]$OutputDir,
    [switch]$SkipBuild,
    [switch]$AlsoLatestAlias,
    [string]$StageDir,
    [switch]$Install
)

$ErrorActionPreference = 'Stop'
# CmdletBinding supplies the -Debug switch; use it to select the build profile.
$debugBuild = $PSBoundParameters.ContainsKey('Debug') -and $PSBoundParameters['Debug']
$sourceRoot = Split-Path -Parent $PSScriptRoot
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { throw 'Use scripts/package-tui.sh on macOS/Linux.' }

if (-not $StageDir -and -not $Version) {
    $cargoToml = Get-Content -Raw (Join-Path $sourceRoot 'Cargo.toml')
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw 'Could not determine version from Cargo.toml.'
    }
}
if ($StageDir) {
    $binDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($StageDir)
    $stageRoot = $null
} else {
    $Version = $Version.TrimStart('v')
    if (-not $OutputDir) { $OutputDir = Join-Path $sourceRoot 'dist' }
    $OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
    [IO.Directory]::CreateDirectory($OutputDir) | Out-Null
    $stageRoot = Join-Path ([IO.Path]::GetTempPath()) ('clew-tui-package-' + [guid]::NewGuid().ToString('N'))
    $binDir = Join-Path $stageRoot 'bin'
}

# Copy directory contents to an explicit destination, including repeated Desktop staging.
function Copy-StagingItem([string]$Source, [string]$Destination) {
    if (Test-Path -LiteralPath $Source -PathType Container) {
        [IO.Directory]::CreateDirectory($Destination) | Out-Null
        foreach ($item in Get-ChildItem -LiteralPath $Source -Force) {
            Copy-StagingItem $item.FullName (Join-Path $Destination $item.Name)
        }
    } else {
        [IO.Directory]::CreateDirectory((Split-Path -Parent $Destination)) | Out-Null
        [IO.File]::Copy($Source, $Destination, $true)
    }
}

try {
    # Resolve outputs before changing cwd; build in the workspace's toolchain/config.
    Push-Location $sourceRoot
    try {
        $rustVersion = & rustc -vV
        if ($LASTEXITCODE -ne 0) { throw 'Could not run rustc -vV.' }
        $hostLine = $rustVersion | Where-Object { $_ -match '^host: ' } | Select-Object -First 1
        if (-not $hostLine) { throw 'Could not determine native Rust target.' }
        $nativeTarget = $hostLine.Substring(6).Trim()
        $profile = if ($debugBuild) { 'debug' } else { 'release' }
        $targetDir = Join-Path $sourceRoot 'target/dev-install'
        $mxcTargetDir = Join-Path $targetDir 'mxc'
        $artifact = Join-Path $targetDir "$nativeTarget/$profile/clew.exe"
        $mxcArtifact = Join-Path $mxcTargetDir "$nativeTarget/$profile/mxc-helper.exe"
        $mxcRoot = Join-Path $sourceRoot 'crates/restricted-execution-mxc'
        # Must match the application's installed helper resolver/protocol generation.
        $mxcDestination = Join-Path $binDir 'mxc/0.1.0'
        $mxcNotices = @('LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'licenses', 'docs/SOURCES.md')
        $patchRoot = Join-Path $sourceRoot 'crates/coding-patch'
        $patchNotices = @('LICENSE', 'NOTICE', 'UPSTREAM.md')
        $modelRoot = Join-Path $sourceRoot 'third_party/models-dev'
        $modelNotices = @('LICENSE', 'provenance.json')
        $requiredSources = @((Join-Path $mxcRoot 'Cargo.toml'), (Join-Path $sourceRoot 'licenses')) +
            @('rmcp', 'sse-stream', 'notify', 'png', 'user-images', 'google-cloud-auth' | ForEach-Object { Join-Path $sourceRoot "licenses/$_" }) +
            @($mxcNotices | ForEach-Object { Join-Path $mxcRoot $_ }) +
            @($patchNotices | ForEach-Object { Join-Path $patchRoot $_ }) +
            @($modelNotices | ForEach-Object { Join-Path $modelRoot $_ })
        foreach ($required in $requiredSources) {
            if (-not (Test-Path -LiteralPath $required)) { throw "Required staging source not found: $required" }
        }
        if (-not $SkipBuild) {
            $cargoArgs = @('build', '--locked', '--package', 'clew', '--bin', 'clew', '--target', $nativeTarget, '--target-dir', $targetDir)
            if (-not $debugBuild) { $cargoArgs += '--release' }
            & cargo @cargoArgs
            if ($LASTEXITCODE -ne 0) { throw 'Clew build failed.' }
            # Separate invocation/cache: never unify helper-backend into the host build.
            $mxcCargoArgs = @('build', '--locked', '--package', 'restricted-execution-mxc', '--no-default-features', '--features', 'helper-backend', '--bin', 'mxc-helper', '--target', $nativeTarget, '--target-dir', $mxcTargetDir)
            if (-not $debugBuild) { $mxcCargoArgs += '--release' }
            & cargo @mxcCargoArgs
            if ($LASTEXITCODE -ne 0) { throw 'MXC helper build failed.' }
        }
        foreach ($required in @($artifact, $mxcArtifact)) {
            if (-not (Test-Path -LiteralPath $required -PathType Leaf)) { throw "No $profile artifact found: $required" }
        }
        Copy-StagingItem (Join-Path $sourceRoot 'licenses') (Join-Path $binDir 'licenses')
        foreach ($notice in $patchNotices) {
            Copy-StagingItem (Join-Path $patchRoot $notice) (Join-Path $binDir "licenses/coding-patch/$notice")
        }
        foreach ($notice in $modelNotices) {
            Copy-StagingItem (Join-Path $modelRoot $notice) (Join-Path $binDir "licenses/models-dev/$notice")
        }
        foreach ($notice in $mxcNotices) {
            Copy-StagingItem (Join-Path $mxcRoot $notice) (Join-Path $mxcDestination $notice)
        }
        Copy-StagingItem $mxcArtifact (Join-Path $mxcDestination 'mxc-helper.exe')
        Copy-StagingItem $artifact (Join-Path $binDir 'clew.exe')
    } finally {
        Pop-Location
    }

    if ($StageDir) { Write-Host "Staged Clew TUI to: $binDir"; return }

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
    if ($Install) {
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'install.ps1') -Archive $archivePath
        if ($LASTEXITCODE -ne 0) { throw "Local installation failed with exit code $LASTEXITCODE. Archive retained at: $archivePath" }
    }
} finally {
    if ($stageRoot -and (Test-Path -LiteralPath $stageRoot)) {
        Remove-Item -LiteralPath $stageRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
