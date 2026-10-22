# Standalone Windows checks; no Pester, network, real Cargo build or PATH writes.
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'These checks require Windows.' }
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ('cba-install-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $testRoot 'source with spaces'
$scriptDir = Join-Path $source 'scripts'
$installRoot = Join-Path $testRoot 'installation with spaces'
$destination = Join-Path $installRoot 'bin/codebase-agent.exe'
$originalPath = $env:Path
$persistentPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$originalTarget = $env:CARGO_BUILD_TARGET
$originalLanguage = $env:CODEBASE_AGENT_LANG
$env:CODEBASE_AGENT_LANG = 'en'
$testState = @{ Calls = 0; FailBuild = $false; Payload = 'first version' }
function Assert-True($condition, $message) { if (-not $condition) { throw $message } }
function Expect-Failure([scriptblock]$action, [string]$messagePattern) {
    $failure = $null
    try { & $action } catch { $failure = $_ }
    Assert-True ($null -ne $failure) 'Expected failure did not occur.'
    Assert-True ($failure.Exception.Message -match $messagePattern) "Unexpected failure: $failure"
}
function rustc {
    $global:LASTEXITCODE = 0
    'host: x86_64-pc-windows-msvc'
}
function cargo {
    $testState.Calls++
    Assert-True ($args[0] -eq 'build') 'Expected cargo build.'
    Assert-True ($args -contains '--locked') 'Missing --locked.'
    $nativeTarget = $args[[array]::IndexOf($args, '--target') + 1]
    Assert-True ($nativeTarget -eq 'x86_64-pc-windows-msvc') 'Must override inherited cross target.'
    $targetDir = $args[[array]::IndexOf($args, '--target-dir') + 1]
    if ($testState.FailBuild) { $global:LASTEXITCODE = 1; return }
    $profile = if ($args -contains '--release') { 'release' } else { 'debug' }
    $artifactDir = Join-Path $targetDir "$nativeTarget/$profile"
    [IO.Directory]::CreateDirectory($artifactDir) | Out-Null
    [IO.File]::WriteAllText((Join-Path $artifactDir 'codebase-agent.exe'), $testState.Payload)
    $global:LASTEXITCODE = 0
}
try {
    [IO.Directory]::CreateDirectory($scriptDir) | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../dev-install.ps1') -Destination $scriptDir
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../installer-language.ps1') -Destination $scriptDir
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../generated') -Destination $scriptDir -Recurse
    $installer = Join-Path $scriptDir 'dev-install.ps1'
    $env:CARGO_BUILD_TARGET = 'wasm32-unknown-unknown'
    Push-Location $testRoot
    try {
        & $installer -InstallRoot $installRoot -NoPathUpdate
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'first version') 'First installation failed.'
        Assert-True ((Get-Location).Path -eq $testRoot) 'Installer changed caller working directory.'
        $testState.Payload = 'second version'
        & $installer -InstallRoot $installRoot -NoPathUpdate
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Replacement failed.'
        $callsBefore = $testState.Calls
        & $installer -SkipBuild -InstallRoot $installRoot -NoPathUpdate
        Assert-True ($testState.Calls -eq $callsBefore) '-SkipBuild compiled unexpectedly.'
        Expect-Failure { & $installer -Release -SkipBuild -InstallRoot $installRoot -NoPathUpdate } 'No release artifact'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Missing artifact changed installed file.'
        $testState.FailBuild = $true
        Expect-Failure { & $installer -InstallRoot $installRoot -NoPathUpdate } 'Build failed'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Failed build installed a stale artifact.'
        $testState.FailBuild = $false
        $lock = [IO.File]::Open($destination, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
        try { Expect-Failure { & $installer -SkipBuild -InstallRoot $installRoot -NoPathUpdate } 'Install failed' } finally { $lock.Dispose() }
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Locked target lost old file.'
        Assert-True (@(Get-ChildItem -LiteralPath (Split-Path $destination) -Filter '.codebase-agent-*' -Force).Count -eq 0) 'Failed replacement left staging files.'
        $testState.Payload = 'release version'
        & $installer -Release -InstallRoot $installRoot -NoPathUpdate
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'release version') 'Release installation failed.'
        Assert-True ($env:Path -eq $originalPath) '-NoPathUpdate changed process PATH.'
        Assert-True ([Environment]::GetEnvironmentVariable('Path', 'User') -eq $persistentPath) '-NoPathUpdate changed persistent PATH.'
    } finally { Pop-Location }
    Write-Host 'PASS: first/repeat/skip/release, failed build, missing artifact, locked target, staging cleanup, native target, cwd and PATH isolation.'
} finally {
    $env:CARGO_BUILD_TARGET = $originalTarget
    $env:CODEBASE_AGENT_LANG = $originalLanguage
    # Delete only this test's freshly created, verified temporary directory.
    $resolvedRoot = [IO.Path]::GetFullPath($testRoot)
    $tempPrefix = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    if (-not $resolvedRoot.StartsWith($tempPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe temporary cleanup path.' }
    if (Test-Path -LiteralPath $resolvedRoot) { Remove-Item -LiteralPath $resolvedRoot -Recurse -Force }
}
