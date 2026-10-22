# Deterministic bootstrap language checks; does not modify process preferences.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../installer-language.ps1')
function Assert-Equal($Actual, $Expected) { if ($Actual -cne $Expected) { throw "Expected [$Expected], got [$Actual]" } }
$catalog = (New-InstallerLanguage 'en' $true '' @()).Catalog
foreach ($entry in @(
    @('zh-CN', 'zh-Hans'), @('zh-SG', 'zh-Hans'), @('zh-HK', 'zh-Hant'),
    @('zh_TW.UTF-8', 'zh-Hant'), @('zh-Hans-HK', 'zh-Hans'),
    @('zh-Hant-CN', 'zh-Hant'), @('zh', 'zh-Hans'), @('en-GB', 'en'),
    @('zh-Latn', ''), @('fr-FR', ''), @('C.UTF-8', 'en')
)) { Assert-Equal ([string](Find-InstallerLocale $catalog $entry[0])) $entry[1] }
Assert-Equal (New-InstallerLanguage 'en' $true 'zh-Hant' @('zh-CN')).Locale 'en'
Assert-Equal (New-InstallerLanguage 'auto' $true 'en' @('fr', 'zh-HK')).Locale 'zh-Hant'
Assert-Equal (New-InstallerLanguage '' $false 'zh-Hant' @('zh-CN')).Locale 'zh-Hant'
Assert-Equal (New-InstallerLanguage '' $false '' @('fr', 'zh-CN')).Locale 'zh-Hans'
Assert-Equal (New-InstallerLanguage '' $false '' @('fr')).Locale 'en'
Assert-Equal (New-InstallerLanguage '' $false 'invalid' @('zh-HK') -WarningAction SilentlyContinue).Locale 'zh-Hant'
$failed = $false
try { New-InstallerLanguage 'invalid' $true 'en' @() } catch { $failed = $_.Exception.Message.Contains('Unsupported language: invalid') }
Assert-Equal $failed $true
$payload = '{profile} $(Write-Error executed) ` " '' ; & <script>'
foreach ($language in $catalog.locales.id) {
    $context = New-InstallerLanguage $language $true '' @()
    $text = Get-InstallerText $context 'installer-installed' @{ profile = 'debug'; path = $payload }
    Assert-Equal ($text.EndsWith($payload)) $true
    foreach ($property in $catalog.messages.$language.PSObject.Properties) {
        $values = @{}
        foreach ($match in [regex]::Matches($property.Value, '\{([a-z_]+)\}')) { $values[$match.Groups[1].Value] = 'example' }
        $rendered = Get-InstallerText $context $property.Name $values
        Assert-Equal ([regex]::IsMatch($rendered, '\{[a-z_]+\}')) $false
    }
}
Write-Host 'PASS: three languages, precedence, auto, aliases/scripts, invalid preferences, catalog completeness and inert single-pass interpolation.'
