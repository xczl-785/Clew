<#
.SYNOPSIS
Build and install the local development executable and MXC helper (Windows PowerShell 5.1+).
.DESCRIPTION
Use -SkipBuild to install the last artifact without compiling; -Release selects
the release profile. -InstallRoot defaults to CARGO_HOME or ~/.cargo.
-NoPathUpdate leaves both persistent and process PATH untouched.
#>
[CmdletBinding()]
param(
    [switch]$Release,
    [switch]$SkipBuild,
    [string]$InstallRoot,
    [switch]$NoPathUpdate,
    [string]$Language,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'installer-language.ps1')
$languageContext = New-InstallerLanguage $Language $PSBoundParameters.ContainsKey('Language') $env:CODEBASE_AGENT_LANG @(Get-InstallerSystemLanguages)
function Text([string]$Key, [hashtable]$Values = @{}) { Get-InstallerText $languageContext ('installer-' + $Key) $Values }
if ($Help) {
    Write-Host (Text 'help-windows')
    Write-Host 'scripts/dev-install.ps1 [-Release] [-SkipBuild] [-InstallRoot DIR] [-NoPathUpdate] [-Language LANG] [-Help]'
    return
}
if ($env:OS -ne 'Windows_NT') { throw (Text 'platform') }
$sourceRoot = Split-Path -Parent $PSScriptRoot
if (-not $InstallRoot) {
    $InstallRoot = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
}
$InstallRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InstallRoot)
$binDir = Join-Path $InstallRoot 'bin'
$destination = Join-Path $binDir 'codebase-agent.exe'
$profile = if ($Release) { 'release' } else { 'debug' }
$mxcRoot = Join-Path $sourceRoot 'crates/restricted-execution-mxc'
$mxcManifest = Join-Path $mxcRoot 'Cargo.toml'
# Must match the application's installed helper resolver and protocol generation.
$mxcVersion = '0.1.0'
$mxcParent = Join-Path $binDir 'mxc'
$mxcDestination = Join-Path $mxcParent $mxcVersion
$mxcNotices = @('LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'licenses', 'docs/SOURCES.md')
$patchRoot = Join-Path $sourceRoot 'crates/coding-patch'
$patchNotices = @('LICENSE', 'NOTICE', 'UPSTREAM.md')
$patchNoticeDestination = Join-Path $binDir 'licenses/coding-patch'
function Remove-InstallerDirectory([string]$Path) {
    # Only delete this installer's generated staging/backup directories.
    $resolved = [IO.Path]::GetFullPath($Path)
    $allowedParent = [IO.Path]::GetFullPath($mxcParent).TrimEnd('\') + '\'
    if (-not $resolved.StartsWith($allowedParent, [StringComparison]::OrdinalIgnoreCase) -or
        [IO.Path]::GetFileName($resolved) -notmatch '^\.mxc-(stage|backup)-[0-9a-f]{32}$') {
        throw 'Invalid installer temporary directory.'
    }
    if (Test-Path -LiteralPath $resolved) { Remove-Item -LiteralPath $resolved -Recurse -Force }
}

# Run inside the source tree so rustup and Cargo use its toolchain/config.
Push-Location $sourceRoot
try {
    $version = & rustc -vV
    if ($LASTEXITCODE -ne 0) { throw (Text 'rustc') }
    $hostLine = $version | Where-Object { $_ -match '^host: ' } | Select-Object -First 1
    if (-not $hostLine) { throw (Text 'target') }
    $nativeTarget = $hostLine.Substring(6).Trim()
    $targetDir = Join-Path $sourceRoot 'target/dev-install'
    $artifact = Join-Path $targetDir "$nativeTarget/$profile/codebase-agent.exe"
    $mxcTargetDir = Join-Path $targetDir 'mxc'
    $mxcArtifact = Join-Path $mxcTargetDir "$nativeTarget/$profile/mxc-helper.exe"
    foreach ($required in @($mxcManifest) + @($mxcNotices | ForEach-Object { Join-Path $mxcRoot $_ }) + @($patchNotices | ForEach-Object { Join-Path $patchRoot $_ })) {
        if (-not (Test-Path -LiteralPath $required)) {
            throw (Text 'artifact' @{ profile = $profile; path = $required; skip = '-SkipBuild' })
        }
    }
    if (-not $SkipBuild) {
        $cargoArgs = @('build', '--locked', '--package', 'codebase-agent', '--bin', 'codebase-agent', '--target', $nativeTarget, '--target-dir', $targetDir)
        if ($Release) { $cargoArgs += '--release' }
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw (Text 'build') }
        $mxcCargoArgs = @('build', '--locked', '--package', 'restricted-execution-mxc', '--no-default-features', '--features', 'helper-backend', '--bin', 'mxc-helper', '--target', $nativeTarget, '--target-dir', $mxcTargetDir)
        if ($Release) { $mxcCargoArgs += '--release' }
        & cargo @mxcCargoArgs
        if ($LASTEXITCODE -ne 0) { throw (Text 'build') }
    }
    foreach ($required in @($artifact, $mxcArtifact)) {
        if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
            throw (Text 'artifact' @{ profile = $profile; path = $required; skip = '-SkipBuild' })
        }
    }
    [IO.Directory]::CreateDirectory($binDir) | Out-Null
    [IO.Directory]::CreateDirectory($mxcParent) | Out-Null
    $staged = Join-Path $binDir ('.codebase-agent-' + [guid]::NewGuid().ToString('N') + '.exe')
    $mxcStaged = Join-Path $mxcParent ('.mxc-stage-' + [guid]::NewGuid().ToString('N'))
    $mxcBackup = Join-Path $mxcParent ('.mxc-backup-' + [guid]::NewGuid().ToString('N'))
    $mxcReplaced = $false
    $mxcBackedUp = $false
    $installed = $false
    try {
        # Install the application's bundled patch attribution before replacing its binary.
        [IO.Directory]::CreateDirectory($patchNoticeDestination) | Out-Null
        foreach ($notice in $patchNotices) {
            [IO.File]::Copy((Join-Path $patchRoot $notice), (Join-Path $patchNoticeDestination $notice), $true)
        }
        foreach ($webDependency in @('rmcp', 'sse-stream', 'notify', 'png', 'user-images', 'google-cloud-auth')) {
            $webNoticeDestination = Join-Path $binDir ('licenses/' + $webDependency)
            [IO.Directory]::CreateDirectory($webNoticeDestination) | Out-Null
            Get-ChildItem -LiteralPath (Join-Path $sourceRoot ('licenses/' + $webDependency)) -File | ForEach-Object {
                [IO.File]::Copy($_.FullName, (Join-Path $webNoticeDestination $_.Name), $true)
            }
        }
        $modelFactsNoticeDestination = Join-Path $binDir 'licenses/models-dev'
        [IO.Directory]::CreateDirectory($modelFactsNoticeDestination) | Out-Null
        foreach ($name in @('LICENSE', 'provenance.json')) {
            [IO.File]::Copy((Join-Path $sourceRoot ('third_party/models-dev/' + $name)), (Join-Path $modelFactsNoticeDestination $name), $true)
        }
        [IO.File]::Copy($artifact, $staged, $false)
        [IO.Directory]::CreateDirectory($mxcStaged) | Out-Null
        [IO.File]::Copy($mxcArtifact, (Join-Path $mxcStaged 'mxc-helper.exe'), $false)
        foreach ($notice in $mxcNotices) {
            $noticeDestination = Join-Path $mxcStaged $notice
            [IO.Directory]::CreateDirectory((Split-Path -Parent $noticeDestination)) | Out-Null
            Copy-Item -LiteralPath (Join-Path $mxcRoot $notice) -Destination $noticeDestination -Recurse
        }
        if ([IO.Directory]::Exists($mxcDestination)) {
            [IO.Directory]::Move($mxcDestination, $mxcBackup)
            $mxcBackedUp = $true
        }
        [IO.Directory]::Move($mxcStaged, $mxcDestination)
        $mxcReplaced = $true
        if ([IO.File]::Exists($destination)) {
            [IO.File]::Replace($staged, $destination, [NullString]::Value)
        } else {
            [IO.File]::Move($staged, $destination)
        }
        $installed = $true
    } catch {
        $installError = $_.Exception.Message
        # Keep the previous helper when application replacement fails.
        if ($mxcReplaced) {
            [IO.Directory]::Move($mxcDestination, $mxcStaged)
        }
        if ($mxcBackedUp) { [IO.Directory]::Move($mxcBackup, $mxcDestination) }
        $retry = if ($Release) { '-SkipBuild -Release' } else { '-SkipBuild' }
        throw ((Text 'replace-windows' @{ retry = $retry }) + ' ' + $installError)
    } finally {
        if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
        Remove-InstallerDirectory $mxcStaged
        # A failed rollback leaves its backup intact for recovery.
        if ($installed) { Remove-InstallerDirectory $mxcBackup }
    }
} finally {
    Pop-Location
}

Write-Host (Text 'installed' @{ profile = $profile; path = $destination })
if (-not $NoPathUpdate) {
    try {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $userEntries = @($userPath -split ';' | Where-Object { $_ })
        if ($userEntries -notcontains $binDir) {
            [Environment]::SetEnvironmentVariable('Path', (($userEntries + $binDir) -join ';'), 'User')
        }
        if (@($env:Path -split ';') -notcontains $binDir) { $env:Path = "$binDir;$env:Path" }
        Write-Host (Text 'path-updated')
    } catch {
        Write-Warning ((Text 'path-failed' @{ path = $binDir }) + ' ' + $_.Exception.Message)
    }
}
$resolved = Get-Command codebase-agent -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $resolved) {
    Write-Warning (Text 'path-missing' @{ path = $binDir })
} elseif ($resolved.Source -ne $destination) {
    Write-Warning (Text 'path-conflict' @{ command = $resolved.Source; path = $destination })
}
