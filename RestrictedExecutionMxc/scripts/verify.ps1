[CmdletBinding()]
param([switch]$NativeFixtures, [switch]$Offline, [switch]$ValidateOnly)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$previousCargoHome = $env:CARGO_HOME
if (-not (Test-Path -LiteralPath (Join-Path $projectRoot 'Cargo.toml') -PathType Leaf)) { throw 'Cargo.toml is missing.' }
if ($NativeFixtures -and [Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'Native fixtures require Windows.' }
if ($ValidateOnly) {
    Write-Output 'Verification inputs valid. No build, tests, or capability probe ran.'
    return
}
function Invoke-CargoChecked {
    param([string[]]$CargoArguments)
    & cargo @CargoArguments
    if ($LASTEXITCODE -ne 0) { throw "cargo failed (exit $LASTEXITCODE): $($CargoArguments -join ' ')" }
}
Push-Location $projectRoot
try {
    $env:CARGO_HOME = Join-Path $projectRoot 'local/cargo-home'
    $offlineArguments = @()
    if ($Offline) { $offlineArguments = @('--offline') }
    Invoke-CargoChecked -CargoArguments @('fmt', '--check')
    Invoke-CargoChecked -CargoArguments (@('check', '--locked', '--no-default-features', '--all-targets') + $offlineArguments)
    Invoke-CargoChecked -CargoArguments (@('test', '--locked', '--no-default-features', '--all-targets') + $offlineArguments)
    Invoke-CargoChecked -CargoArguments (@('check', '--locked', '--features', 'helper-backend', '--all-targets') + $offlineArguments)
    Invoke-CargoChecked -CargoArguments (@('test', '--locked', '--features', 'helper-backend', '--all-targets') + $offlineArguments)
    if ($NativeFixtures) {
        Write-Output 'Explicit native fixtures: capability denial is a failed gate, not a skip.'
        Invoke-CargoChecked -CargoArguments (@('test', '--locked', '--features', 'helper-backend', '--test', 'execution', '--test', 'parent_death') + $offlineArguments + @('--', '--ignored', '--test-threads=1'))
    }
}
finally {
    $env:CARGO_HOME = $previousCargoHome
    Pop-Location
}
