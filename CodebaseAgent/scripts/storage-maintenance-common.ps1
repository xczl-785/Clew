# Shared path and process checks for the two explicit storage maintenance operations.
Set-StrictMode -Version 2.0

function Get-StorageAbsolutePath([string]$Path) {
    if ([string]::IsNullOrWhiteSpace($Path)) { throw 'A storage path is required.' }
    $absolute = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    return [IO.Path]::GetFullPath($absolute).TrimEnd([char[]]@('\', '/'))
}

function Assert-StorageDirectoryRoot([string]$Path) {
    $driveRoot = [IO.Path]::GetPathRoot($Path).TrimEnd([char[]]@('\', '/'))
    if ($Path -eq $driveRoot) { throw 'A filesystem root cannot be a storage maintenance root.' }
    Assert-StorageNoReparseAncestors $Path
    if ((Test-Path -LiteralPath $Path) -and -not (Get-Item -LiteralPath $Path -Force).PSIsContainer) {
        throw 'The storage root is not a directory.'
    }
}

function Assert-StorageChild([string]$Path, [string]$Root) {
    $absolute = Get-StorageAbsolutePath $Path
    $prefix = $Root + [IO.Path]::DirectorySeparatorChar
    if (-not $absolute.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'A maintenance target is outside the selected storage root.'
    }
    Assert-StorageNoReparseAncestors $absolute
}

function Assert-StorageNoReparseAncestors([string]$Path) {
    $current = $Path
    while ($current) {
        if (Test-Path -LiteralPath $current) {
            $item = Get-Item -LiteralPath $current -Force
            if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
                throw 'Storage maintenance does not follow symbolic links or junctions.'
            }
        }
        $parent = [IO.Path]::GetDirectoryName($current)
        if (-not $parent -or $parent -eq $current) { break }
        $current = $parent
    }
}

function Assert-StorageTree([string]$Path, [string]$Root) {
    Assert-StorageChild $Path $Root
    $pending = New-Object 'System.Collections.Generic.Stack[string]'
    $pending.Push($Path)
    while ($pending.Count -gt 0) {
        $item = Get-Item -LiteralPath $pending.Pop() -Force
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw 'Storage maintenance does not follow symbolic links or junctions.'
        }
        if ($item.PSIsContainer) {
            foreach ($child in Get-ChildItem -LiteralPath $item.FullName -Force) {
                $pending.Push($child.FullName)
            }
        }
    }
}

function Assert-CbaStopped {
    if (Get-Process -Name 'codebase-agent', 'mxc-helper' -ErrorAction SilentlyContinue) {
        throw 'Close CodebaseAgent and its command helpers before applying storage maintenance. No process was stopped.'
    }
}

# Skills installed by cc-switch can be absolute directory symbolic links. Inspect
# their metadata only; never recurse into their targets. The skills root itself
# and its ancestors still use the ordinary no-reparse boundary.
function Test-StorageSkillsMoveTree([string]$Path, [string]$Root) {
    Assert-StorageChild $Path $Root
    $hasLinks = $false
    $pending = New-Object 'System.Collections.Generic.Stack[string]'
    $pending.Push($Path)
    while ($pending.Count -gt 0) {
        $item = Get-Item -LiteralPath $pending.Pop() -Force
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            $targets = @($item.Target)
            if (-not $item.PSIsContainer -or $item.LinkType -ne 'SymbolicLink' -or
                $targets.Count -ne 1 -or $targets[0] -notmatch '^(?:[a-zA-Z]:[\\/]|\\\\[^\\]+\\[^\\]+(?:\\|$))') {
                throw 'Only absolute directory symbolic links inside the skills tree can be preserved.'
            }
            $hasLinks = $true
            continue
        }
        if ($item.PSIsContainer) {
            foreach ($child in Get-ChildItem -LiteralPath $item.FullName -Force) { $pending.Push($child.FullName) }
        }
    }
    return $hasLinks
}

function Read-StorageConfig([string]$Path) {
    try {
        $value = [IO.File]::ReadAllText($Path) | ConvertFrom-Json -ErrorAction Stop
    } catch { throw 'Configuration is not valid JSON; nothing was changed. Repair it before retrying.' }
    if ($null -eq $value -or $value -isnot [pscustomobject]) {
        throw 'Configuration must contain a JSON object; nothing was changed.'
    }
    return $value
}

function ConvertTo-StorageConfigJson($Value) {
    return ($Value | ConvertTo-Json -Depth 100 -ErrorAction Stop)
}
