# Standalone Windows checks; no Pester, network, real Cargo build or PATH writes.
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'These checks require Windows.' }
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ('cba-install-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $testRoot 'source with spaces'
$scriptDir = Join-Path $source 'scripts'
$installRoot = Join-Path $testRoot 'installation with spaces'
$destination = Join-Path $installRoot 'bin/codebase-agent.exe'
$moduleRoot = Join-Path $source 'crates/restricted-execution-mxc'
$patchRoot = Join-Path $source 'crates/coding-patch'
$patchNotices = Join-Path $installRoot 'bin/licenses/coding-patch'
$helperDestination = Join-Path $installRoot 'bin/mxc/0.1.0/mxc-helper.exe'
$originalPath = $env:Path
$persistentPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$originalTarget = $env:CARGO_BUILD_TARGET
$originalLanguage = $env:CODEBASE_AGENT_LANG
$env:CODEBASE_AGENT_LANG = 'en'
$testState = @{ Calls = 0; FailBuild = $false; FailHelperBuild = $false; Payload = 'first version' }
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
    $binary = $args[[array]::IndexOf($args, '--bin') + 1]
    Assert-True ($binary -in @('codebase-agent', 'mxc-helper')) 'Unexpected build binary.'
    Assert-True ($args -contains '--package') 'Build must select one workspace package.'
    $package = $args[[array]::IndexOf($args, '--package') + 1]
    if ($binary -eq 'mxc-helper') {
        Assert-True ($args -contains '--features') 'Helper must explicitly enable its backend.'
        Assert-True ($args[[array]::IndexOf($args, '--features') + 1] -eq 'helper-backend') 'Unexpected helper backend feature.'
        Assert-True ($package -eq 'restricted-execution-mxc') 'Helper must select the workspace module.'
        Assert-True ($args -notcontains '--manifest-path') 'Helper must use the application workspace root and shared lock.'
        Assert-True ($args -contains '--no-default-features') 'Helper feature set must be explicit.'
        Assert-True ($targetDir -eq (Join-Path $source 'target/dev-install/mxc')) 'Helper target directory must be isolated.'
    } else {
        Assert-True ($package -eq 'codebase-agent') 'Application must select its own package.'
        Assert-True ($args -notcontains '--features') 'Application must not enable helper backend features.'
    }
    Assert-True ((Get-Location).Path -eq $source) 'Both builds must run at the workspace root.'
    if ($testState.FailBuild -or ($binary -eq 'mxc-helper' -and $testState.FailHelperBuild)) { $global:LASTEXITCODE = 1; return }
    $profile = if ($args -contains '--release') { 'release' } else { 'debug' }
    $artifactDir = Join-Path $targetDir "$nativeTarget/$profile"
    [IO.Directory]::CreateDirectory($artifactDir) | Out-Null
    [IO.File]::WriteAllText((Join-Path $artifactDir "$binary.exe"), $testState.Payload)
    $global:LASTEXITCODE = 0
}
try {
    [IO.Directory]::CreateDirectory($scriptDir) | Out-Null
    foreach ($dependency in @('rmcp', 'sse-stream', 'notify', 'png', 'user-images')) {
        $licenseDir = Join-Path $source ('licenses/' + $dependency)
        [IO.Directory]::CreateDirectory($licenseDir) | Out-Null
        [IO.File]::WriteAllText((Join-Path $licenseDir 'LICENSE'), "$dependency license")
    }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../../licenses/google-cloud-auth') -Destination (Join-Path $source 'licenses') -Recurse
    [IO.Directory]::CreateDirectory((Join-Path $source 'third_party')) | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../../third_party/models-dev') -Destination (Join-Path $source 'third_party') -Recurse
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../dev-install.ps1') -Destination $scriptDir
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../installer-language.ps1') -Destination $scriptDir
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../generated') -Destination $scriptDir -Recurse
    [IO.Directory]::CreateDirectory((Join-Path $moduleRoot 'licenses/dependencies')) | Out-Null
    [IO.Directory]::CreateDirectory((Join-Path $moduleRoot 'docs')) | Out-Null
    foreach ($notice in @('Cargo.toml', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.md', 'licenses/dependencies/test-license.txt', 'docs/SOURCES.md')) {
        [IO.File]::WriteAllText((Join-Path $moduleRoot $notice), "fixture $notice")
    }
    [IO.Directory]::CreateDirectory($patchRoot) | Out-Null
    foreach ($notice in @('LICENSE', 'NOTICE', 'UPSTREAM.md')) {
        [IO.File]::WriteAllText((Join-Path $patchRoot $notice), "coding-patch $notice")
    }
    $installer = Join-Path $scriptDir 'dev-install.ps1'
    $env:CARGO_BUILD_TARGET = 'wasm32-unknown-unknown'
    Push-Location $testRoot
    try {
        & $installer -InstallRoot $installRoot -NoPathUpdate
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'first version') 'First installation failed.'
        Assert-True ([IO.File]::ReadAllText($helperDestination) -eq 'first version') 'Helper installation failed.'
        Assert-True ([IO.File]::ReadAllText((Join-Path $installRoot 'bin/licenses/user-images/LICENSE')) -eq 'user-images license') 'Image codec license was not installed.'
        foreach ($notice in @('LICENSES.txt', 'SOURCES.json')) {
            Assert-True ([IO.File]::ReadAllText((Join-Path $installRoot ('bin/licenses/google-cloud-auth/' + $notice))) -eq [IO.File]::ReadAllText((Join-Path $source ('licenses/google-cloud-auth/' + $notice)))) "Google Cloud auth $notice differs."
        }
        foreach ($notice in @('LICENSE', 'provenance.json')) {
            Assert-True ([IO.File]::ReadAllText((Join-Path $installRoot ('bin/licenses/models-dev/' + $notice))) -eq [IO.File]::ReadAllText((Join-Path $source ('third_party/models-dev/' + $notice)))) "Model facts $notice differs."
        }
        Assert-True ([IO.File]::ReadAllText((Join-Path (Split-Path $helperDestination) 'licenses/dependencies/test-license.txt')) -eq 'fixture licenses/dependencies/test-license.txt') 'Nested license tree was not installed.'
        Assert-True (Test-Path -LiteralPath (Join-Path (Split-Path $helperDestination) 'docs/SOURCES.md')) 'Source inventory was not installed.'
        foreach ($notice in @('LICENSE', 'NOTICE', 'UPSTREAM.md')) {
            Assert-True ([IO.File]::Exists((Join-Path $patchNotices $notice))) "Missing installed coding-patch $notice."
            Assert-True ([IO.File]::ReadAllText((Join-Path $patchNotices $notice)) -eq "coding-patch $notice") "Incorrect installed coding-patch $notice."
        }
        Assert-True ((Get-Location).Path -eq $testRoot) 'Installer changed caller working directory.'
        $testState.Payload = 'second version'
        & $installer -InstallRoot $installRoot -NoPathUpdate
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Replacement failed.'
        Assert-True ([IO.File]::ReadAllText($helperDestination) -eq 'second version') 'Helper replacement failed.'
        $callsBefore = $testState.Calls
        & $installer -SkipBuild -InstallRoot $installRoot -NoPathUpdate
        Assert-True ($testState.Calls -eq $callsBefore) '-SkipBuild compiled unexpectedly.'
        $helperArtifact = Join-Path $source 'target/dev-install/mxc/x86_64-pc-windows-msvc/debug/mxc-helper.exe'
        [IO.File]::Move($helperArtifact, "$helperArtifact.saved")
        try { Expect-Failure { & $installer -SkipBuild -InstallRoot $installRoot -NoPathUpdate } 'mxc-helper.exe' } finally { [IO.File]::Move("$helperArtifact.saved", $helperArtifact) }
        Assert-True ([IO.File]::ReadAllText($helperDestination) -eq 'second version') 'Missing helper artifact changed installed helper.'
        $sourceNotice = Join-Path $moduleRoot 'NOTICE'
        [IO.File]::Move($sourceNotice, "$sourceNotice.saved")
        $callsBefore = $testState.Calls
        try { Expect-Failure { & $installer -InstallRoot $installRoot -NoPathUpdate } 'NOTICE' } finally { [IO.File]::Move("$sourceNotice.saved", $sourceNotice) }
        Assert-True ($testState.Calls -eq $callsBefore) 'Missing notices should fail before builds.'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Missing notices changed installed application.'
        $patchSourceNotice = Join-Path $patchRoot 'UPSTREAM.md'
        [IO.File]::Move($patchSourceNotice, "$patchSourceNotice.saved")
        $callsBefore = $testState.Calls
        try { Expect-Failure { & $installer -InstallRoot $installRoot -NoPathUpdate } 'UPSTREAM.md' } finally { [IO.File]::Move("$patchSourceNotice.saved", $patchSourceNotice) }
        Assert-True ($testState.Calls -eq $callsBefore) 'Missing coding-patch notices should fail before builds.'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Missing coding-patch notice changed installed application.'
        Expect-Failure { & $installer -Release -SkipBuild -InstallRoot $installRoot -NoPathUpdate } 'No release artifact'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Missing artifact changed installed file.'
        $testState.FailBuild = $true
        Expect-Failure { & $installer -InstallRoot $installRoot -NoPathUpdate } 'Build failed'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Failed build installed a stale artifact.'
        $testState.FailBuild = $false
        $testState.Payload = 'not installed'
        $testState.FailHelperBuild = $true
        Expect-Failure { & $installer -InstallRoot $installRoot -NoPathUpdate } 'Build failed'
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Helper build failure replaced the application.'
        Assert-True ([IO.File]::ReadAllText($helperDestination) -eq 'second version') 'Helper build failure replaced the helper.'
        $testState.FailHelperBuild = $false
        # A distinct candidate proves rollback, rather than reinstallation of identical bytes.
        [IO.File]::WriteAllText($helperArtifact, 'rollback candidate')
        $lock = [IO.File]::Open($destination, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
        try { Expect-Failure { & $installer -SkipBuild -InstallRoot $installRoot -NoPathUpdate } 'Install failed' } finally { $lock.Dispose() }
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'second version') 'Locked target lost old file.'
        Assert-True ([IO.File]::ReadAllText($helperDestination) -eq 'second version') 'Locked application did not restore the previous helper.'
        Assert-True (@(Get-ChildItem -LiteralPath (Split-Path $destination) -Filter '.codebase-agent-*' -Force).Count -eq 0) 'Failed replacement left staging files.'
        Assert-True (@(Get-ChildItem -LiteralPath (Split-Path (Split-Path $helperDestination)) -Filter '.mxc-*' -Force).Count -eq 0) 'Failed replacement left helper staging or backup files.'
        $testState.Payload = 'release version'
        & $installer -Release -InstallRoot $installRoot -NoPathUpdate
        Assert-True ([IO.File]::ReadAllText($destination) -eq 'release version') 'Release installation failed.'
        Assert-True ([IO.File]::ReadAllText($helperDestination) -eq 'release version') 'Release helper installation failed.'
        Assert-True ($env:Path -eq $originalPath) '-NoPathUpdate changed process PATH.'
        Assert-True ([Environment]::GetEnvironmentVariable('Path', 'User') -eq $persistentPath) '-NoPathUpdate changed persistent PATH.'
    } finally { Pop-Location }
    Write-Host 'PASS: application/helper first/repeat/skip/release, build failures, missing helper, license tree, rollback, staging cleanup, native target, cwd and PATH isolation.'
} finally {
    $env:CARGO_BUILD_TARGET = $originalTarget
    $env:CODEBASE_AGENT_LANG = $originalLanguage
    # Delete only this test's freshly created, verified temporary directory.
    $resolvedRoot = [IO.Path]::GetFullPath($testRoot)
    $tempPrefix = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    if (-not $resolvedRoot.StartsWith($tempPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe temporary cleanup path.' }
    if (Test-Path -LiteralPath $resolvedRoot) { Remove-Item -LiteralPath $resolvedRoot -Recurse -Force }
}

# License/provenance installation is included in the same isolated source fixture.
