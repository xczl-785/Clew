<#
.SYNOPSIS
Build and install the local development executable (Windows PowerShell 5.1+).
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
    if (-not $SkipBuild) {
        $cargoArgs = @('build', '--locked', '--bin', 'codebase-agent', '--target', $nativeTarget, '--target-dir', $targetDir)
        if ($Release) { $cargoArgs += '--release' }
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw (Text 'build') }
    }
    if (-not (Test-Path -LiteralPath $artifact -PathType Leaf)) {
        throw (Text 'artifact' @{ profile = $profile; path = $artifact; skip = '-SkipBuild' })
    }
    [IO.Directory]::CreateDirectory($binDir) | Out-Null
    $staged = Join-Path $binDir ('.codebase-agent-' + [guid]::NewGuid().ToString('N') + '.exe')
    try {
        [IO.File]::Copy($artifact, $staged, $false)
        if ([IO.File]::Exists($destination)) {
            [IO.File]::Replace($staged, $destination, [NullString]::Value)
        } else {
            [IO.File]::Move($staged, $destination)
        }
    } catch {
        $retry = if ($Release) { '-SkipBuild -Release' } else { '-SkipBuild' }
        throw ((Text 'replace-windows' @{ retry = $retry }) + ' ' + $_.Exception.Message)
    } finally {
        if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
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
