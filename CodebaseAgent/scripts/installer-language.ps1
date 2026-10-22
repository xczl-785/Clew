# Bootstrap localization uses inert generated JSON, never script evaluation.
function Find-InstallerLocale($Catalog, [string]$Tag) {
    $normalized = ($Tag -split '[.@]')[0].Replace('_', '-').ToLowerInvariant()
    if ($normalized -eq 'c' -or $normalized -eq 'posix') { return 'en' }
    $parts = $normalized -split '-'
    $scriptTag = @($parts | Select-Object -Skip 1 | Where-Object { $_ -match '^[a-z]{4}$' } | Select-Object -First 1)
    $region = @($parts | Select-Object -Skip 1 | Where-Object { $_ -match '^([a-z]{2}|[0-9]{3})$' } | Select-Object -First 1)
    $candidates = @($Catalog.locales | Where-Object { $_.language -eq $parts[0] })
    if ($scriptTag.Count) { return ($candidates | Where-Object { $_.script -eq $scriptTag[0] } | Select-Object -First 1).id }
    if ($region.Count) {
        $regional = $candidates | Where-Object { $_.regions -contains $region[0] } | Select-Object -First 1
        if ($regional) { return $regional.id }
    }
    return ($candidates | Where-Object { $_.default } | Select-Object -First 1).id
}

function Get-InstallerSystemLanguages {
    if (-not ('CodebaseAgent.BootstrapLanguages' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace CodebaseAgent {
    public static class BootstrapLanguages {
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        private static extern bool GetUserPreferredUILanguages(uint flags, out uint count, IntPtr buffer, ref uint size);
        public static string[] Read() {
            uint count, size = 0;
            GetUserPreferredUILanguages(8, out count, IntPtr.Zero, ref size);
            if (size == 0) return new string[0];
            IntPtr buffer = Marshal.AllocHGlobal(checked((int)size * 2));
            try {
                if (!GetUserPreferredUILanguages(8, out count, buffer, ref size)) return new string[0];
                return Marshal.PtrToStringUni(buffer, (int)size).Split(new char[] {'\0'}, StringSplitOptions.RemoveEmptyEntries);
            } finally { Marshal.FreeHGlobal(buffer); }
        }
    }
}
'@
    }
    try { [CodebaseAgent.BootstrapLanguages]::Read() } catch { @() }
}

function New-InstallerLanguage([string]$Explicit, [bool]$HasExplicit, [string]$EnvironmentLanguage, $SystemLanguages) {
    $catalog = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'generated/installer.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $locale = 'en'
    foreach ($candidate in $SystemLanguages) {
        $matched = Find-InstallerLocale $catalog $candidate
        if ($matched) { $locale = $matched; break }
    }
    $context = @{ Catalog = $catalog; Locale = $locale }
    $preference = if ($HasExplicit) { $Explicit } else { $EnvironmentLanguage }
    if ($preference -and $preference -ine 'auto') {
        $matched = Find-InstallerLocale $catalog $preference
        if ($matched) { $context.Locale = $matched } elseif ($HasExplicit) {
            throw (Get-InstallerText $context 'installer-invalid-language' @{ language = $preference; choices = ($catalog.locales.id -join ', ') })
        } else {
            Write-Warning (Get-InstallerText $context 'installer-invalid-environment' @{ language = $preference })
        }
    } elseif ($HasExplicit -and -not $preference) {
        throw (Get-InstallerText $context 'installer-missing-value' @{ option = '-Language' })
    }
    return $context
}

function Get-InstallerText($Context, [string]$Key, [hashtable]$Values = @{}) {
    $template = $Context.Catalog.messages.($Context.Locale).$Key
    if (-not $template) { $template = $Context.Catalog.messages.en.$Key }
    if (-not $template) { throw "Unknown bootstrap message: $Key" }
    # A single pass leaves placeholders, shell metacharacters and dollar signs
    # inside parameter values as literal data, without recursive expansion.
    return [regex]::Replace($template, '\{([a-z_]+)\}', [System.Text.RegularExpressions.MatchEvaluator]{
        param($match)
        $name = $match.Groups[1].Value
        if (-not $Values.ContainsKey($name)) { throw "Missing bootstrap argument: $name" }
        [string]$Values[$name]
    })
}
