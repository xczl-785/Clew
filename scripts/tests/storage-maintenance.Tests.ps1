# Windows PowerShell 5.1+; all mutations are restricted to this suite's workspace fixture.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0
$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$fixtureParent = Join-Path $projectRoot 'target/storage-maintenance-tests'
$fixtureRoot = Join-Path $fixtureParent ([guid]::NewGuid().ToString('N'))
$resetScript = Join-Path $PSScriptRoot '../reset-model-access.ps1'
$moveScript = Join-Path $PSScriptRoot '../move-data-root.ps1'
$global:cbaStorageFixtureRunning = $false
# Test the process refusal without depending on the user's running application.
function Get-Process {
    param($Name, $ErrorAction)
    if ($global:cbaStorageFixtureRunning) { [pscustomobject]@{ ProcessName = 'codebase-agent' } }
}
function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw "Assertion failed: $Message" }
}
function Assert-Rejected([scriptblock]$Action, [string]$Message) {
    $rejected = $false
    try { & $Action | Out-Null } catch { $rejected = $true }
    Assert-True $rejected $Message
}
function Write-Fixture([string]$Path, [string]$Value = 'fixture') {
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path)) | Out-Null
    [IO.File]::WriteAllText($Path, $Value)
}
# PowerShell 5.1 New-Item requires elevation even when Windows Developer Mode
# allows unprivileged links; use that Windows flag for this isolated fixture.
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class CbaStorageFixtureLink {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.U1)]
    public static extern bool CreateSymbolicLink(string link, string target, int flags);
}
'@
function New-FixtureDirectoryLink([string]$Path, [string]$Target) {
    if (-not [CbaStorageFixtureLink]::CreateSymbolicLink($Path, $Target, 3)) {
        throw ('Cannot create fixture directory symbolic link; Windows error ' + [Runtime.InteropServices.Marshal]::GetLastWin32Error())
    }
}
try {
    [IO.Directory]::CreateDirectory($fixtureRoot) | Out-Null
    $resetRoot = Join-Path $fixtureRoot 'reset [literal]'
    $config = Join-Path $resetRoot 'config.json'
    foreach ($suffix in @('', '.bak', '.bak.tmp', '.rejected', '.rejected.tmp', '.lock', '.tmp',
        '.model-memory.json', '.model-memory.tmp', '.model-state.json', '.model-state.tmp',
        '.model-cache.json', '.model-cache.tmp', '.permission-acceptance-test.backup')) {
        Write-Fixture ($config + $suffix) 'fake-secret-not-for-output'
    }
    Write-Fixture (Join-Path ($config + '.siwc') 'account.siwc') 'fake-token-not-for-output'
    Write-Fixture $config '{"models":{"secret":"fake-secret-not-for-output"},"permissions":{"mode":"ask"},"project_instructions":"keep me"}'
    foreach ($relative in @('settings.json', 'settings.json.lock', 'threads/one.jsonl', 'logs/one.log', 'skills/one/SKILL.md', 'AGENTS.md', 'AGENTS.override.md', 'other.permission-acceptance-test.backup')) {
        Write-Fixture (Join-Path $resetRoot $relative) 'preserved'
    }
    $preview = @(& $resetScript -ConfigPath $config)
    Assert-True (Test-Path -LiteralPath $config) 'reset preview must not delete configuration'
    Assert-True (-not (($preview -join '') -match 'fake-secret|fake-token')) 'preview must not display contents'
    $global:cbaStorageFixtureRunning = $true
    Assert-Rejected { & $resetScript -ConfigPath $config -Apply } 'reset must refuse a running CBA'
    Assert-True (Test-Path -LiteralPath $config) 'running refusal must not delete anything'
    $global:cbaStorageFixtureRunning = $false
    & $resetScript -ConfigPath $config -Apply | Out-Null
    $resetValue = [IO.File]::ReadAllText($config) | ConvertFrom-Json
    Assert-True (-not $resetValue.PSObject.Properties['models']) 'reset must remove models'
    Assert-True ($resetValue.permissions.mode -eq 'ask' -and $resetValue.project_instructions -eq 'keep me') 'reset must preserve non-model configuration'
    Assert-True (-not (Test-Path -LiteralPath ($config + '.siwc'))) 'reset must delete selected account directory'
    Assert-True (-not (Test-Path -LiteralPath ($config + '.permission-acceptance-test.backup'))) 'reset must remove only the selected config test backups'
    foreach ($relative in @('settings.json', 'settings.json.lock', 'threads/one.jsonl', 'logs/one.log', 'skills/one/SKILL.md', 'AGENTS.md', 'AGENTS.override.md', 'other.permission-acceptance-test.backup')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $resetRoot $relative)) "reset must preserve $relative"
    }
    & $resetScript -ConfigPath $config -Apply | Out-Null
    Assert-Rejected { & $resetScript -ConfigPath (Join-Path $resetRoot 'settings.json') -Apply } 'reset must reject application settings'

    $badRoot = Join-Path $fixtureRoot 'bad-type'
    Write-Fixture (Join-Path $badRoot 'config.json')
    [IO.Directory]::CreateDirectory((Join-Path $badRoot 'config.json.bak')) | Out-Null
    Assert-Rejected { & $resetScript -ConfigPath (Join-Path $badRoot 'config.json') -Apply } 'reset preflight must reject an unexpected directory'
    Assert-True (Test-Path -LiteralPath (Join-Path $badRoot 'config.json')) 'preflight refusal must preserve earlier targets'

    $source = Join-Path $fixtureRoot 'old root'
    $destination = Join-Path $fixtureRoot 'new [root]'
    foreach ($relative in @('settings.json', 'settings.json.bak', 'settings.json.rejected', 'threads/one.jsonl', 'logs/one.log', 'skills/one/SKILL.md', 'AGENTS.md', 'AGENTS.override.md', 'config.json', 'config.json.siwc/account.siwc', 'settings.json.lock', 'unknown.txt')) {
        Write-Fixture (Join-Path $source $relative) "retained-$relative"
    }
    $sourceValue = [pscustomobject]@{
        models = @{ secret = 'fake-secret-not-for-output' }
        permissions = @{ mode = 'ask' }
        skills = @{ extra_roots = @((Join-Path $source 'skills/one'), 'relative/skill', (Join-Path $fixtureRoot 'external')); disabled = @((Join-Path $source 'skills/one')) }
    }
    Write-Fixture (Join-Path $source 'config.json') ($sourceValue | ConvertTo-Json -Depth 10)
    & $moveScript -SourceRoot $source -DestinationRoot $destination | Out-Null
    Assert-True (-not (Test-Path -LiteralPath $destination)) 'move preview must not create a destination'
    $global:cbaStorageFixtureRunning = $true
    Assert-Rejected { & $moveScript -SourceRoot $source -DestinationRoot $destination -Apply } 'move must refuse a running CBA'
    $global:cbaStorageFixtureRunning = $false
    & $moveScript -SourceRoot $source -DestinationRoot $destination -Apply | Out-Null
    $movedValue = [IO.File]::ReadAllText((Join-Path $destination 'config.json')) | ConvertFrom-Json
    Assert-True (-not $movedValue.PSObject.Properties['models']) 'move must exclude model configuration'
    Assert-True ($movedValue.permissions.mode -eq 'ask') 'move must preserve non-model settings'
    Assert-True ($movedValue.skills.extra_roots[0] -eq (Join-Path $destination 'skills/one')) 'move must relocate owned skill paths'
    Assert-True ($movedValue.skills.extra_roots[1] -eq 'relative/skill' -and $movedValue.skills.extra_roots[2] -eq (Join-Path $fixtureRoot 'external')) 'move must leave other skill paths unchanged'
    Assert-True ($movedValue.skills.disabled[0] -eq (Join-Path $destination 'skills/one')) 'move must relocate disabled owned skills'
    foreach ($relative in @('settings.json', 'settings.json.bak', 'settings.json.rejected', 'threads/one.jsonl', 'logs/one.log', 'skills/one/SKILL.md', 'AGENTS.md', 'AGENTS.override.md')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $destination $relative)) "move must preserve $relative"
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $source $relative))) "source must release $relative"
        Assert-True ([IO.File]::ReadAllText((Join-Path $destination $relative)) -eq "retained-$relative") "move must preserve $relative bytes"
    }
    foreach ($relative in @('config.json', 'config.json.siwc/account.siwc', 'settings.json.lock', 'unknown.txt')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $source $relative)) "excluded $relative stays at source"
    }
    Assert-Rejected { & $moveScript -SourceRoot $source -DestinationRoot $destination -Apply } 'repeat move must reject existing config without overwriting'
    Assert-Rejected { & $moveScript -SourceRoot $source -DestinationRoot $source -Apply } 'same roots must be rejected'
    Assert-Rejected { & $moveScript -SourceRoot $source -DestinationRoot (Join-Path $source 'nested') -Apply } 'nested destination must be rejected'
    Assert-Rejected { & $moveScript -SourceRoot (Join-Path $source 'nested') -DestinationRoot $source -Apply } 'nested source must be rejected'

    $collisionSource = Join-Path $fixtureRoot 'collision-source'
    $collisionTarget = Join-Path $fixtureRoot 'collision-target'
    Write-Fixture (Join-Path $collisionSource 'settings.json') 'source-settings'
    Write-Fixture (Join-Path $collisionSource 'threads/source.jsonl')
    Write-Fixture (Join-Path $collisionTarget 'threads/existing.jsonl') 'existing-target'
    Assert-Rejected { & $moveScript -SourceRoot $collisionSource -DestinationRoot $collisionTarget -Apply } 'existing destination must be rejected before any moves'
    Assert-True (Test-Path -LiteralPath (Join-Path $collisionSource 'settings.json')) 'collision must preserve source settings'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $collisionTarget 'settings.json'))) 'collision must not move earlier entries'

    $invalidSource = Join-Path $fixtureRoot 'invalid-json'
    Write-Fixture (Join-Path $invalidSource 'config.json') '{invalid'
    Write-Fixture (Join-Path $invalidSource 'settings.json') 'keep'
    Write-Fixture (Join-Path $invalidSource 'config.json.bak') 'keep'
    Assert-Rejected { & $resetScript -ConfigPath (Join-Path $invalidSource 'config.json') -Apply } 'reset must reject damaged config'
    Assert-True (Test-Path -LiteralPath (Join-Path $invalidSource 'config.json.bak')) 'damaged config must prevent cleanup'
    Assert-Rejected { & $moveScript -SourceRoot $invalidSource -DestinationRoot (Join-Path $fixtureRoot 'invalid-target') -Apply } 'move must reject damaged config before moving settings'
    Assert-True (Test-Path -LiteralPath (Join-Path $invalidSource 'settings.json')) 'damaged config must preserve settings source'

    $linkedRoot = Join-Path $fixtureRoot 'linked-source'
    $linkTarget = Join-Path $fixtureRoot 'link-target'
    Write-Fixture (Join-Path $linkedRoot 'threads/original.jsonl')
    Write-Fixture (Join-Path $linkTarget 'untouched.txt')
    New-Item -ItemType Junction -Path (Join-Path $linkedRoot 'threads/link') -Target $linkTarget | Out-Null
    Assert-Rejected { & $moveScript -SourceRoot $linkedRoot -DestinationRoot (Join-Path $fixtureRoot 'linked-destination') -Apply } 'move must reject a nested junction'
    [IO.Directory]::CreateDirectory((Join-Path $linkedRoot 'config.json.siwc')) | Out-Null
    New-Item -ItemType Junction -Path (Join-Path $linkedRoot 'config.json.siwc/link') -Target $linkTarget | Out-Null
    Assert-Rejected { & $resetScript -ConfigPath (Join-Path $linkedRoot 'config.json') -Apply } 'reset must reject a nested junction'
    Assert-True (Test-Path -LiteralPath (Join-Path $linkTarget 'untouched.txt')) 'junction target must remain untouched'

    $skillSource = Join-Path $fixtureRoot 'skill-links-source'
    $skillDestination = Join-Path $fixtureRoot 'skill-links-destination'
    Write-Fixture (Join-Path $skillSource 'skills/local/SKILL.md') 'local-skill'
    $absoluteLink = Join-Path $skillSource 'skills/shared'
    New-FixtureDirectoryLink $absoluteLink $linkTarget
    # A junction below the target proves inspection never traverses the target.
    New-Item -ItemType Junction -Path (Join-Path $linkTarget 'target-junction') -Target (Join-Path $skillSource 'skills/local') | Out-Null
    $originalTarget = (Get-Item -LiteralPath $absoluteLink -Force).Target[0]
    & $moveScript -SourceRoot $skillSource -DestinationRoot $skillDestination | Out-Null
    Assert-True (Test-Path -LiteralPath $absoluteLink) 'skills preview must retain links'
    & $moveScript -SourceRoot $skillSource -DestinationRoot $skillDestination -Apply | Out-Null
    $movedLink = Get-Item -LiteralPath (Join-Path $skillDestination 'skills/shared') -Force
    Assert-True ($movedLink.LinkType -eq 'SymbolicLink' -and $movedLink.Target[0] -ceq $originalTarget) 'skill link target text must survive the directory rename'
    Assert-True ([IO.File]::ReadAllText((Join-Path $linkTarget 'untouched.txt')) -eq 'fixture') 'external skill target content must be untouched'
    Assert-True ((Get-Item -LiteralPath (Join-Path $linkTarget 'target-junction') -Force).LinkType -eq 'Junction') 'external target tree must be untouched'
    # Remove test links themselves before fixture cleanup, without following targets.
    [IO.Directory]::Delete((Join-Path $linkTarget 'target-junction'))
    [IO.Directory]::Delete($movedLink.FullName)

    $rejectedSkills = Join-Path $fixtureRoot 'rejected-skills'
    Write-Fixture (Join-Path $rejectedSkills 'skills/local/SKILL.md')
    $rejectedLink = Join-Path $rejectedSkills 'skills/shared'
    New-Item -ItemType Junction -Path $rejectedLink -Target $linkTarget | Out-Null
    Assert-Rejected { & $moveScript -SourceRoot $rejectedSkills -DestinationRoot (Join-Path $fixtureRoot 'junction-skill-destination') -Apply } 'skills junction must be rejected'
    [IO.Directory]::Delete($rejectedLink)
    New-FixtureDirectoryLink $rejectedLink 'local'
    Assert-Rejected { & $moveScript -SourceRoot $rejectedSkills -DestinationRoot (Join-Path $fixtureRoot 'relative-skill-destination') -Apply } 'relative skill link must be rejected'
    [IO.Directory]::Delete($rejectedLink)
    Write-Output 'Storage maintenance fixture tests passed.'
} finally {
    $global:cbaStorageFixtureRunning = $false
    $resolvedFixture = [IO.Path]::GetFullPath($fixtureRoot)
    $allowedPrefix = [IO.Path]::GetFullPath($fixtureParent).TrimEnd('\') + '\'
    if (-not $resolvedFixture.StartsWith($allowedPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'Invalid fixture cleanup path.' }
    if (Test-Path -LiteralPath $resolvedFixture) { Remove-Item -LiteralPath $resolvedFixture -Recurse -Force }
}
