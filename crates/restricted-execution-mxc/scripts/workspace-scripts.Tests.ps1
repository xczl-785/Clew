# Mocked packaging/verification regression. No real Cargo build or helper execution.
$ErrorActionPreference = 'Stop'
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ('mxc-workspace-scripts-' + [guid]::NewGuid().ToString('N'))
$module = Join-Path $testRoot 'crates/restricted-execution-mxc'
$scripts = Join-Path $module 'scripts'
$savedCargoHome = $env:CARGO_HOME
$savedLocation = (Get-Location).Path
$state = @{ Calls = @(); FailUpdate = $false }
function Assert-True($condition, [string]$message) { if (-not $condition) { throw $message } }
function Expect-Failure([scriptblock]$action, [string]$pattern) {
    $failure = $null
    try { & $action } catch { $failure = $_ }
    Assert-True ($null -ne $failure) 'Expected failure.'
    Assert-True ($failure.Exception.Message -match $pattern) "Unexpected failure: $failure"
}
function cargo {
    $state.Calls += ,@($args)
    $global:LASTEXITCODE = 0
    if ($args[0] -eq 'update') {
        Assert-True ($args -contains '--offline') 'Bundle lock resolution must be offline.'
        Assert-True ($args -contains '--workspace') 'Only generated workspace lock may be resolved.'
        if ($state.FailUpdate) { $global:LASTEXITCODE = 1 }
        return
    }
    if ($args[0] -eq 'metadata') { return '{}' }
    Assert-True ((Get-Location).Path -eq $testRoot) 'Module verification must run from the workspace root.'
    Assert-True ($args -contains '--package') 'Module verification must name the package.'
    Assert-True ($args[[array]::IndexOf($args, '--package') + 1] -eq 'restricted-execution-mxc') 'Wrong workspace package.'
    if ($args[0] -ne 'fmt') {
        Assert-True ($args -contains '--locked') 'Verification must preserve the root lock.'
        Assert-True ($args -contains '--offline') 'Offline request was lost.'
    }
}
try {
    New-Item -ItemType Directory -Path $scripts -Force | Out-Null
    foreach ($name in @('stage.ps1', 'verify.ps1', 'verify-deployment.ps1')) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $scripts
    }
    foreach ($directory in @('src', 'tests', 'docs', 'licenses')) {
        New-Item -ItemType Directory -Path (Join-Path $module $directory) -Force | Out-Null
        [IO.File]::WriteAllText((Join-Path $module "$directory/fixture.txt"), 'fixture')
    }
    foreach ($name in @('Cargo.toml', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'README.md', 'AGENTS.md', '.gitignore', '.gitattributes')) {
        [IO.File]::WriteAllText((Join-Path $module $name), 'fixture')
    }
    [IO.File]::WriteAllText((Join-Path $testRoot 'Cargo.lock'), "version = 4`n`n[[package]]`nname = `"restricted-execution-mxc`"`nversion = `"0.1.0`"`n")
    New-Item -ItemType Directory -Path (Join-Path $testRoot 'target/debug') -Force | Out-Null
    foreach ($binary in @('mxc-helper.exe', 'mxc-capabilities.exe')) {
        [IO.File]::WriteAllText((Join-Path $testRoot "target/debug/$binary"), 'not an executable: packaging fixture')
    }
    $env:CARGO_HOME = Join-Path $testRoot 'caller-cache'
    & (Join-Path $scripts 'verify.ps1') -Offline -NativeFixtures
    Assert-True ($state.Calls.Count -eq 6) 'Verification command count changed.'
    Assert-True ($env:CARGO_HOME -eq (Join-Path $testRoot 'caller-cache')) 'Verification changed caller Cargo cache.'
    Assert-True ((Get-Location).Path -eq $savedLocation) 'Verification changed caller cwd.'
    $stage = Join-Path $testRoot 'local/export'
    & (Join-Path $scripts 'stage.ps1') -Destination $stage -ValidateOnly
    Assert-True (-not (Test-Path -LiteralPath $stage)) 'ValidateOnly created output.'
    & (Join-Path $scripts 'stage.ps1') -Destination $stage
    Assert-True (Test-Path -LiteralPath (Join-Path $stage 'source/Cargo.toml')) 'Minimal workspace manifest missing.'
    Assert-True (Test-Path -LiteralPath (Join-Path $stage 'source/Cargo.lock')) 'Module subset lock missing.'
    Assert-True (Test-Path -LiteralPath (Join-Path $stage 'workspace.Cargo.lock')) 'Source lock provenance missing.'
    Assert-True (Test-Path -LiteralPath (Join-Path $stage 'source/crates/restricted-execution-mxc/src/fixture.txt')) 'Source module layout missing.'
    Assert-True (Test-Path -LiteralPath (Join-Path $stage 'BUNDLE.md')) 'Export purpose missing.'
    & (Join-Path $scripts 'verify-deployment.ps1') -StageRoot $stage -ValidateOnly
    Expect-Failure { & (Join-Path $scripts 'stage.ps1') -Destination $stage } 'already exists'
    Expect-Failure { & (Join-Path $scripts 'stage.ps1') -Destination (Join-Path $testRoot 'src/export') } 'below workspace local'
    $state.FailUpdate = $true
    $failedStage = Join-Path $testRoot 'local/failed-export'
    Expect-Failure { & (Join-Path $scripts 'stage.ps1') -Destination $failedStage } 'prepare the bundle lock'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $failedStage 'SHA256SUMS.txt'))) 'Failed lock generation produced a completed inventory.'
    Write-Output 'PASS: workspace package selection, root lock/target, Cargo cache preservation, staged workspace layout, inventory, failure and destination boundaries.'
} finally {
    $env:CARGO_HOME = $savedCargoHome
    $resolved = [IO.Path]::GetFullPath($testRoot)
    $allowed = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    if (-not $resolved.StartsWith($allowed, [StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetFileName($resolved) -notmatch '^mxc-workspace-scripts-[0-9a-f]{32}$') { throw 'Unsafe fixture cleanup path.' }
    if (Test-Path -LiteralPath $resolved) { Remove-Item -LiteralPath $resolved -Recurse -Force }
}
