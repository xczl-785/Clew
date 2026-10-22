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
    [switch]$NoPathUpdate
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Use scripts/dev-install.sh on macOS/Linux.' }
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
    if ($LASTEXITCODE -ne 0) { throw 'rustc failed; install the Rust toolchain first.' }
    $hostLine = $version | Where-Object { $_ -match '^host: ' } | Select-Object -First 1
    if (-not $hostLine) { throw 'Cannot determine the native Rust target.' }
    $nativeTarget = $hostLine.Substring(6).Trim()
    $targetDir = Join-Path $sourceRoot 'target/dev-install'
    $artifact = Join-Path $targetDir "$nativeTarget/$profile/codebase-agent.exe"
    if (-not $SkipBuild) {
        $cargoArgs = @('build', '--locked', '--bin', 'codebase-agent', '--target', $nativeTarget, '--target-dir', $targetDir)
        if ($Release) { $cargoArgs += '--release' }
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw 'Build failed; the installed executable was not changed.' }
    }
    if (-not (Test-Path -LiteralPath $artifact -PathType Leaf)) {
        throw "No $profile artifact at $artifact. Run without -SkipBuild first."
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
        throw "Install failed; the previous executable was not removed. Close any running codebase-agent and retry with $retry (and the same -InstallRoot, if supplied). $($_.Exception.Message)"
    } finally {
        if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
    }
} finally {
    Pop-Location
}

Write-Host "Installed ($profile): $destination"
if (-not $NoPathUpdate) {
    try {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $userEntries = @($userPath -split ';' | Where-Object { $_ })
        if ($userEntries -notcontains $binDir) {
            [Environment]::SetEnvironmentVariable('Path', (($userEntries + $binDir) -join ';'), 'User')
        }
        if (@($env:Path -split ';') -notcontains $binDir) { $env:Path = "$binDir;$env:Path" }
        Write-Host 'PATH updated. If invoked in a child PowerShell, open a new terminal to use the new PATH.'
    } catch {
        Write-Warning "Installed successfully, but PATH update failed. Add '$binDir' to PATH. $($_.Exception.Message)"
    }
}
$resolved = Get-Command codebase-agent -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $resolved) {
    Write-Warning "codebase-agent is not on this process PATH. Add '$binDir' to PATH."
} elseif ($resolved.Source -ne $destination) {
    Write-Warning "Another command takes precedence: $($resolved.Source). Installed executable: $destination. Adjust PATH or remove the conflicting alias/function."
}
