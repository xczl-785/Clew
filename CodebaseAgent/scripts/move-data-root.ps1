<#
.SYNOPSIS
Preview or move retained application data from the old Windows root to ~/.cba.
.DESCRIPTION
Only the named settings, conversations, logs, skills and instructions are moved.
Non-model config fields are copied; model access stays at the old location for reset.
Existing destination entries and reparse points are rejected before any move,
except absolute directory symbolic links within skills. Skills are renamed on
the same volume without traversing those links.
#>
[CmdletBinding()]
param(
    [string]$SourceRoot,
    [string]$DestinationRoot,
    [switch]$Apply
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'storage-maintenance-common.ps1')
if (-not $SourceRoot) {
    if (-not $env:LOCALAPPDATA) { throw 'LOCALAPPDATA is unavailable; specify -SourceRoot.' }
    $SourceRoot = Join-Path $env:LOCALAPPDATA 'CodebaseAgent'
}
if (-not $DestinationRoot) {
    if (-not $env:USERPROFILE) { throw 'USERPROFILE is unavailable; specify -DestinationRoot.' }
    $DestinationRoot = Join-Path $env:USERPROFILE '.cba'
}
$source = Get-StorageAbsolutePath $SourceRoot
$destination = Get-StorageAbsolutePath $DestinationRoot
Assert-StorageDirectoryRoot $source
Assert-StorageDirectoryRoot $destination
if ($source -eq $destination -or
    $source.StartsWith($destination + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase) -or
    $destination.StartsWith($source + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Source and destination roots must be separate and must not contain one another.'
}

$sourceConfig = Join-Path $source 'config.json'
$targetConfig = Join-Path $destination 'config.json'
$configJson = $null
Assert-StorageChild $sourceConfig $source
Assert-StorageChild $targetConfig $destination
if (Test-Path -LiteralPath $sourceConfig) {
    Assert-StorageTree $sourceConfig $source
    if (Test-Path -LiteralPath $targetConfig) { throw 'Destination config.json already exists; nothing was moved.' }
    $value = Read-StorageConfig $sourceConfig
    $value.PSObject.Properties.Remove('models')
    if ($value.PSObject.Properties['skills']) {
        $oldSkills = Join-Path $source 'skills'
        $newSkills = Join-Path $destination 'skills'
        foreach ($field in @('extra_roots', 'disabled')) {
            if ($value.skills -and $value.skills.PSObject.Properties[$field]) {
                $value.skills.$field = @($value.skills.$field | ForEach-Object {
                    $entry = $_
                    if ($entry -is [string] -and [IO.Path]::IsPathRooted($entry)) {
                        $absolute = Get-StorageAbsolutePath $entry
                        if ($absolute -eq $oldSkills) { $entry = $newSkills }
                        elseif ($absolute.StartsWith($oldSkills + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
                            $entry = $newSkills + $absolute.Substring($oldSkills.Length)
                        }
                    }
                    $entry
                })
            }
        }
    }
    $configJson = ConvertTo-StorageConfigJson $value
}
$names = @('settings.json', 'settings.json.bak', 'settings.json.rejected', 'threads', 'logs', 'skills', 'AGENTS.md', 'AGENTS.override.md')
$moves = @()
foreach ($name in $names) {
    $from = Join-Path $source $name
    $to = Join-Path $destination $name
    Assert-StorageChild $from $source
    Assert-StorageChild $to $destination
    if (-not (Test-Path -LiteralPath $from)) { continue }
    if ($name -eq 'skills') {
        $hasLinks = Test-StorageSkillsMoveTree $from $source
        if ([IO.Path]::GetPathRoot($from) -ne [IO.Path]::GetPathRoot($to)) {
            throw 'The skills directory rename requires source and destination on the same volume.'
        }
    } else { Assert-StorageTree $from $source }
    if (Test-Path -LiteralPath $to) {
        throw "Destination entry already exists; nothing was moved: $to"
    }
    $item = Get-Item -LiteralPath $from -Force
    if ($item.PSIsContainer -ne ($name -in @('threads', 'logs', 'skills'))) {
        throw 'A retained application entry has an unexpected type; nothing was moved.'
    }
    $moves += [pscustomobject]@{ Source = $from; Destination = $to; IsSkills = ($name -eq 'skills') }
}
if ($Apply) { Assert-CbaStopped }
if ($Apply -and ($moves.Count -gt 0 -or $null -ne $configJson)) {
    [IO.Directory]::CreateDirectory($destination) | Out-Null
}
if ($null -ne $configJson) {
    if ($Apply) {
        $stage = Join-Path $destination ('config.json.' + [guid]::NewGuid().ToString('N') + '.tmp')
        Assert-StorageChild $stage $destination
        try {
            [IO.File]::WriteAllText($stage, $configJson, (New-Object Text.UTF8Encoding($false)))
            Assert-StorageChild $targetConfig $destination
            if (Test-Path -LiteralPath $targetConfig) { throw 'Destination config.json appeared; it was not overwritten.' }
            [IO.File]::Move($stage, $targetConfig)
        } finally {
            if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Force }
        }
        Write-Output "COPIED NON-MODEL SETTINGS $sourceConfig -> $targetConfig"
    } else { Write-Output "WOULD COPY NON-MODEL SETTINGS $sourceConfig -> $targetConfig" }
}
foreach ($move in $moves) {
    if ($Apply) {
        if ($move.IsSkills) {
            $hasLinks = Test-StorageSkillsMoveTree $move.Source $source
            if ([IO.Path]::GetPathRoot($move.Source) -ne [IO.Path]::GetPathRoot($move.Destination)) {
                throw 'The skills directory rename requires source and destination on the same volume.'
            }
        } else { Assert-StorageTree $move.Source $source }
        Assert-StorageChild $move.Destination $destination
        if (Test-Path -LiteralPath $move.Destination) { throw 'A destination entry appeared during the move; it was not overwritten.' }
        if ($move.IsSkills) {
            [IO.Directory]::Move($move.Source, $move.Destination)
        } else { Move-Item -LiteralPath $move.Source -Destination $move.Destination }
        Write-Output "MOVED $($move.Source) -> $($move.Destination)"
    } else {
        Write-Output "WOULD MOVE $($move.Source) -> $($move.Destination)"
    }
}
if ($moves.Count -eq 0) { Write-Output 'No retained application entries to move.' }
Write-Output 'Model access files and unlisted entries remain at the source root.'
if (Test-Path -LiteralPath $source) {
    Get-ChildItem -LiteralPath $source -Force | Where-Object { $_.Name -notin $names } | ForEach-Object {
        Write-Output "LEFT $($_.FullName)"
    }
}
