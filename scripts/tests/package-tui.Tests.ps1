# Isolated packaging checks: fake compilers/installer, no real build or user installation.
$ErrorActionPreference = 'Stop'
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ('clew-package-test-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $testRoot 'source with spaces'
$scripts = Join-Path $source 'scripts'
$stage = Join-Path $testRoot 'stage with spaces'
$output = Join-Path $testRoot 'archives with spaces'
$originalPath = $env:Path
$persistentPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$originalTarget = $env:CARGO_BUILD_TARGET
$state = @{ Calls = 0; FailHelper = $false; Payload = 'first'; Installs = 0; InstallExit = 0 }
function Assert-True($condition, $message) { if (-not $condition) { throw $message } }
function Expect-Failure([scriptblock]$action, [string]$pattern) {
    $failure = $null
    try { & $action } catch { $failure = $_ }
    Assert-True ($null -ne $failure -and $failure.Exception.Message -match $pattern) "Expected failure matching $pattern; got $failure"
}
function rustc { $global:LASTEXITCODE = 0; 'host: x86_64-pc-windows-msvc' }
function cargo {
    $state.Calls++
    Assert-True ((Get-Location).Path -eq $source) 'Build cwd must be the workspace root.'
    Assert-True ($args -contains '--locked') 'Missing --locked.'
    Assert-True ($args[[array]::IndexOf($args, '--target') + 1] -eq 'x86_64-pc-windows-msvc') 'Inherited cross target was not overridden.'
    $binary = $args[[array]::IndexOf($args, '--bin') + 1]
    $package = $args[[array]::IndexOf($args, '--package') + 1]
    $target = $args[[array]::IndexOf($args, '--target-dir') + 1]
    if ($binary -eq 'mxc-helper') {
        Assert-True ($package -eq 'restricted-execution-mxc') 'Wrong helper package.'
        Assert-True ($args -contains '--no-default-features') 'Helper features must be explicit.'
        Assert-True ($args[[array]::IndexOf($args, '--features') + 1] -eq 'helper-backend') 'Wrong helper features.'
        Assert-True ($target -eq (Join-Path $source 'target/dev-install/mxc')) 'Helper cache must remain isolated.'
        if ($state.FailHelper) { $global:LASTEXITCODE = 1; return }
    } else {
        Assert-True ($binary -eq 'clew' -and $package -eq 'clew') 'Wrong application package.'
        Assert-True ($args -notcontains '--features') 'Application must not enable helper features.'
        Assert-True ($target -eq (Join-Path $source 'target/dev-install')) 'Application cache changed.'
    }
    $profile = if ($args -contains '--release') { 'release' } else { 'debug' }
    $dir = Join-Path $target "x86_64-pc-windows-msvc/$profile"
    [IO.Directory]::CreateDirectory($dir) | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir "$binary.exe"), "$($state.Payload)-$profile")
    $global:LASTEXITCODE = 0
}
function powershell.exe {
    $state.Installs++
    $archive = $args[[array]::IndexOf($args, '-Archive') + 1]
    Assert-True ($args -contains (Join-Path $scripts 'install.ps1')) 'Wrong installer.'
    Assert-True (Test-Path -LiteralPath "$archive.sha256") 'Installer ran before checksum creation.'
    Assert-True (Test-Path -LiteralPath (Join-Path $output 'clew-windows-x64.zip.sha256')) 'Installer ran before alias creation.'
    $global:LASTEXITCODE = $state.InstallExit
}
try {
    [IO.Directory]::CreateDirectory($scripts) | Out-Null
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../package-tui.ps1') -Destination $scripts
    [IO.File]::WriteAllText((Join-Path $source 'Cargo.toml'), "[package]`nversion = `"1.2.3`"`n")
    $files = @('crates/restricted-execution-mxc/Cargo.toml', 'crates/restricted-execution-mxc/LICENSE',
        'crates/restricted-execution-mxc/NOTICE', 'crates/restricted-execution-mxc/THIRD_PARTY_NOTICES.md',
        'crates/restricted-execution-mxc/licenses/dependencies/example/LICENSE', 'crates/restricted-execution-mxc/docs/SOURCES.md',
        'crates/coding-patch/LICENSE', 'crates/coding-patch/NOTICE', 'crates/coding-patch/UPSTREAM.md',
        'third_party/models-dev/LICENSE', 'third_party/models-dev/provenance.json')
    foreach ($dependency in @('rmcp', 'sse-stream', 'notify', 'png', 'user-images', 'google-cloud-auth')) {
        $files += "licenses/$dependency/LICENSE"
    }
    foreach ($file in $files) {
        $path = Join-Path $source $file
        [IO.Directory]::CreateDirectory((Split-Path -Parent $path)) | Out-Null
        [IO.File]::WriteAllText($path, "fixture $file")
    }
    $packageScript = Join-Path $scripts 'package-tui.ps1'
    $env:CARGO_BUILD_TARGET = 'wasm32-unknown-unknown'
    Push-Location $testRoot
    try {
        & $packageScript -StageDir $stage
        Assert-True ($state.Calls -eq 2) 'Expected two separate builds.'
        Assert-True ([IO.File]::ReadAllText((Join-Path $stage 'clew.exe')) -eq 'first-release') 'Default must be release.'
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $source 'dist'))) 'Stage-only created dist.'
        foreach ($file in @('licenses/coding-patch/UPSTREAM.md', 'licenses/models-dev/provenance.json',
            'licenses/google-cloud-auth/LICENSE', 'mxc/0.1.0/docs/SOURCES.md', 'mxc/0.1.0/licenses/dependencies/example/LICENSE')) {
            Assert-True (Test-Path -LiteralPath (Join-Path $stage $file)) "Missing notice $file"
        }
        $before = $state.Calls
        & $packageScript -StageDir $stage -SkipBuild
        Assert-True ($state.Calls -eq $before) 'SkipBuild invoked Cargo.'
        & $packageScript -StageDir $stage -Debug
        Assert-True ([IO.File]::ReadAllText((Join-Path $stage 'clew.exe')) -eq 'first-debug') 'Debug staging failed.'
        $helper = Join-Path $source 'target/dev-install/mxc/x86_64-pc-windows-msvc/release/mxc-helper.exe'
        Remove-Item -LiteralPath $helper
        Expect-Failure { & $packageScript -StageDir $stage -SkipBuild } 'mxc-helper.exe'
        $state.FailHelper = $true
        Expect-Failure { & $packageScript -StageDir $stage } 'build failed'
        Assert-True ([IO.File]::ReadAllText((Join-Path $stage 'clew.exe')) -eq 'first-debug') 'Failed helper build changed staging.'
        $state.FailHelper = $false
        $notice = Join-Path $source 'crates/coding-patch/UPSTREAM.md'
        Remove-Item -LiteralPath $notice
        $before = $state.Calls
        Expect-Failure { & $packageScript -StageDir $stage } 'UPSTREAM.md'
        Assert-True ($state.Calls -eq $before) 'Missing notices must fail before build.'
        [IO.File]::WriteAllText($notice, 'restored notice')
        $dependency = Join-Path $source 'licenses/google-cloud-auth'
        Move-Item -LiteralPath $dependency -Destination "$dependency.saved"
        $before = $state.Calls
        try { Expect-Failure { & $packageScript -StageDir $stage } 'google-cloud-auth' } finally { Move-Item -LiteralPath "$dependency.saved" -Destination $dependency }
        Assert-True ($state.Calls -eq $before) 'Missing dependency notices must fail before build.'
        & $packageScript -OutputDir 'archives with spaces' -AlsoLatestAlias
        Assert-True ($state.Installs -eq 0) 'Default packaging invoked installer.'
        $archive = Join-Path $output 'clew-1.2.3-windows-x64.zip'
        $checksum = (Get-Content -LiteralPath "$archive.sha256").Split(' ')[0]
        Assert-True ($checksum -eq (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()) 'Archive checksum differs.'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            $entries = @($zip.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
            Assert-True ($entries -contains 'clew.exe' -and $entries -contains 'mxc/0.1.0/mxc-helper.exe') 'Archive layout changed.'
            Assert-True ($entries -contains 'licenses/coding-patch/UPSTREAM.md') 'Archive missing licenses.'
        } finally { $zip.Dispose() }
        & $packageScript -OutputDir $output -SkipBuild -AlsoLatestAlias -Install
        Assert-True ($state.Installs -eq 1) 'Install switch did not invoke installer.'
        $state.InstallExit = 9
        Expect-Failure { & $packageScript -OutputDir $output -SkipBuild -AlsoLatestAlias -Install } 'exit code 9'
        & $packageScript -StageDir $stage -SkipBuild -Install -AlsoLatestAlias
        Assert-True ($state.Installs -eq 2) 'Stage-only invoked installer.'
        Assert-True ((Get-Location).Path -eq $testRoot) 'Caller cwd changed.'
        Assert-True ($env:Path -eq $originalPath) 'Process PATH changed.'
        Assert-True ([Environment]::GetEnvironmentVariable('Path', 'User') -eq $persistentPath) 'User PATH changed.'
    } finally { Pop-Location }
    Write-Host 'PASS: release/debug staging, isolated native builds, skip/failures/notices, archive/checksum/alias, optional installer/failure and PATH/cwd isolation.'
} finally {
    $env:CARGO_BUILD_TARGET = $originalTarget
    if (Test-Path -LiteralPath $testRoot) { Remove-Item -LiteralPath $testRoot -Recurse -Force }
}
