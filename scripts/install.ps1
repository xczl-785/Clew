<#
.SYNOPSIS
Install or update Clew TUI on Windows x64 without requiring Rust or source code.
.DESCRIPTION
Downloads the standalone Clew TUI archive from GitHub Releases (or installs from a local -Archive zip),
verifies SHA256 when available, atomically installs clew.exe + mxc-helper + licenses into
%LOCALAPPDATA%\Clew\bin, and adds it to the user PATH. Re-running updates an existing installation.
#>
[CmdletBinding()]
param(
    [string]$Version = 'latest',
    [string]$Repo = 'xczl-785/Clew',
    [string]$InstallDir,
    [string]$Archive,
    [switch]$NoPathUpdate
)

$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'This installer is for Windows only.'
}
if (-not [Environment]::Is64BitOperatingSystem) {
    throw 'Clew TUI on Windows requires x64.'
}

if (-not $InstallDir) {
    $localAppData = if ($env:LOCALAPPDATA) { $env:LOCALAPPDATA } else { Join-Path $env:USERPROFILE 'AppData\Local' }
    $InstallDir = Join-Path $localAppData 'Clew\bin'
}
$InstallDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InstallDir)

$workDir = Join-Path ([IO.Path]::GetTempPath()) ('clew-install-' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($workDir) | Out-Null

function Get-ExpectedSha256([string]$ShaText) {
    if ($ShaText -match '([0-9a-fA-F]{64})') {
        return $Matches[1].ToLowerInvariant()
    }
    return $null
}

try {
    $zipPath = $null
    $expectedHash = $null

    if ($Archive) {
        $zipPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Archive)
        if (-not (Test-Path -LiteralPath $zipPath -PathType Leaf)) {
            throw "Local archive not found: $zipPath"
        }
        $localSha = "$zipPath.sha256"
        if (Test-Path -LiteralPath $localSha -PathType Leaf) {
            $expectedHash = Get-ExpectedSha256 (Get-Content -Raw -LiteralPath $localSha)
        }
        Write-Host "Installing Clew TUI from local archive: $zipPath"
    } else {
        if ($Version -eq 'latest') {
            $assetName = 'clew-windows-x64.zip'
            $baseUrl = "https://github.com/$Repo/releases/latest/download"
        } else {
            $cleanVer = $Version.TrimStart('v')
            $tag = "v$cleanVer"
            $assetName = "clew-$cleanVer-windows-x64.zip"
            $baseUrl = "https://github.com/$Repo/releases/download/$tag"
        }
        $archiveUrl = "$baseUrl/$assetName"
        $shaUrl = "$archiveUrl.sha256"
        $zipPath = Join-Path $workDir $assetName

        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Write-Host "Downloading $archiveUrl ..."
        Invoke-WebRequest -Uri $archiveUrl -OutFile $zipPath -UseBasicParsing

        try {
            $shaResp = Invoke-WebRequest -Uri $shaUrl -UseBasicParsing
            $expectedHash = Get-ExpectedSha256 $shaResp.Content
        } catch {
            Write-Warning "Could not download checksum ($shaUrl); skipping SHA256 verification."
        }
    }

    if ($expectedHash) {
        $sha256 = [Security.Cryptography.SHA256]::Create()
        try {
            $stream = [IO.File]::OpenRead($zipPath)
            try {
                $actualHash = ([BitConverter]::ToString($sha256.ComputeHash($stream)) -replace '-', '').ToLowerInvariant()
            } finally {
                $stream.Dispose()
            }
        } finally {
            $sha256.Dispose()
        }
        if ($actualHash -ne $expectedHash) {
            throw "SHA256 mismatch! Expected $expectedHash, got $actualHash."
        }
        Write-Host "Verified SHA256: $actualHash"
    }

    $extractDir = Join-Path $workDir 'extract'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $extractDir)

    $stagedExeSrc = Join-Path $extractDir 'clew.exe'
    $stagedMxcSrc = Join-Path $extractDir 'mxc\0.1.0\mxc-helper.exe'
    if (-not (Test-Path -LiteralPath $stagedExeSrc -PathType Leaf)) {
        throw 'Archive is missing clew.exe.'
    }
    if (-not (Test-Path -LiteralPath $stagedMxcSrc -PathType Leaf)) {
        throw 'Archive is missing mxc\0.1.0\mxc-helper.exe.'
    }

    [IO.Directory]::CreateDirectory($InstallDir) | Out-Null

    $mxcParent = Join-Path $InstallDir 'mxc'
    $mxcDest = Join-Path $mxcParent '0.1.0'
    $licensesDest = Join-Path $InstallDir 'licenses'
    $exeDest = Join-Path $InstallDir 'clew.exe'

    $stagedExe = Join-Path $InstallDir ('.clew-' + [guid]::NewGuid().ToString('N') + '.exe')
    $stagedMxc = Join-Path $mxcParent ('.mxc-stage-' + [guid]::NewGuid().ToString('N'))
    $backupMxc = Join-Path $mxcParent ('.mxc-backup-' + [guid]::NewGuid().ToString('N'))
    $mxcReplaced = $false
    $mxcBackedUp = $false
    $installed = $false

    [IO.Directory]::CreateDirectory($mxcParent) | Out-Null
    try {
        # Sync licenses directory if present
        $extractLicenses = Join-Path $extractDir 'licenses'
        if (Test-Path -LiteralPath $extractLicenses -PathType Container) {
            if (Test-Path -LiteralPath $licensesDest) {
                Remove-Item -LiteralPath $licensesDest -Recurse -Force
            }
            Copy-Item -LiteralPath $extractLicenses -Destination $licensesDest -Recurse -Force
        }

        Copy-Item -LiteralPath $stagedExeSrc -Destination $stagedExe -Force
        Copy-Item -LiteralPath (Join-Path $extractDir 'mxc\0.1.0') -Destination $stagedMxc -Recurse -Force

        if ([IO.Directory]::Exists($mxcDest)) {
            [IO.Directory]::Move($mxcDest, $backupMxc)
            $mxcBackedUp = $true
        }
        [IO.Directory]::Move($stagedMxc, $mxcDest)
        $mxcReplaced = $true

        if ([IO.File]::Exists($exeDest)) {
            [IO.File]::Replace($stagedExe, $exeDest, [NullString]::Value)
        } else {
            [IO.File]::Move($stagedExe, $exeDest)
        }
        $installed = $true
    } catch {
        $err = $_.Exception.Message
        if ($mxcReplaced -and [IO.Directory]::Exists($mxcDest)) {
            [IO.Directory]::Move($mxcDest, $stagedMxc)
        }
        if ($mxcBackedUp -and [IO.Directory]::Exists($backupMxc)) {
            [IO.Directory]::Move($backupMxc, $mxcDest)
        }
        throw "Failed to replace clew.exe (close any running Clew TUI sessions and retry). Details: $err"
    } finally {
        if ([IO.File]::Exists($stagedExe)) { [IO.File]::Delete($stagedExe) }
        if ([IO.Directory]::Exists($stagedMxc)) { Remove-Item -LiteralPath $stagedMxc -Recurse -Force -ErrorAction SilentlyContinue }
        if ($installed -and [IO.Directory]::Exists($backupMxc)) { Remove-Item -LiteralPath $backupMxc -Recurse -Force -ErrorAction SilentlyContinue }
    }

    Write-Host "Installed Clew TUI to: $exeDest"

    if (-not $NoPathUpdate) {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $entries = @($userPath -split ';' | Where-Object { $_ })
        if ($entries -notcontains $InstallDir) {
            [Environment]::SetEnvironmentVariable('Path', (($entries + $InstallDir) -join ';'), 'User')
            Write-Host "Added '$InstallDir' to your User PATH (reopen terminal windows to pick it up)."
        }
        if (@($env:Path -split ';') -notcontains $InstallDir) {
            $env:Path = "$InstallDir;$env:Path"
        }
    }

    $resolved = Get-Command clew -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $resolved) {
        Write-Warning "clew is not on PATH yet. Add '$InstallDir' to PATH or open a new terminal."
    } elseif ($resolved.Source -ne $exeDest) {
        Write-Warning "Another 'clew' at '$($resolved.Source)' shadows '$exeDest' on PATH. Remove the older binary or adjust PATH order."
    }
} finally {
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
