#!/usr/bin/env bash
set -euo pipefail
source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)/installer-language.sh"
assert_equal() { [[ $1 == "$2" ]] || { printf 'Expected [%s], got [%s]\n' "$2" "$1" >&2; exit 1; }; }
for pair in zh-CN=zh-Hans zh-SG=zh-Hans zh-HK=zh-Hant zh_TW.UTF-8=zh-Hant zh-Hans-HK=zh-Hans zh-Hant-CN=zh-Hant zh=zh-Hans en-GB=en zh-Latn= fr-FR= C.UTF-8=en; do
    assert_equal "$(installer_match_locale "${pair%%=*}")" "${pair#*=}"
done
# Inject system candidates instead of depending on the test host.
installer_system_languages() { printf '%s\n' fr zh-HK; }
export CODEBASE_AGENT_LANG=zh-Hans
installer_initialize_language en true; assert_equal "$installer_locale" en
installer_initialize_language auto true; assert_equal "$installer_locale" zh-Hant
installer_initialize_language '' false; assert_equal "$installer_locale" zh-Hans
CODEBASE_AGENT_LANG=invalid installer_initialize_language '' false 2>/dev/null; assert_equal "$installer_locale" zh-Hant
if installer_initialize_language invalid true 2>/dev/null; then exit 1; fi
unset CODEBASE_AGENT_LANG
installer_initialize_language '' false; assert_equal "$installer_locale" zh-Hant
payload='{profile} $(touch /tmp/cba-should-not-run) ` " '\'' ; & <script>'
for language in en zh-Hans zh-Hant; do
    installer_initialize_language "$language" true
    result=$(installer_text installed profile=debug "path=$payload")
    [[ $result == *"$payload" ]]
done
# Restore real detector in a subshell and test Unix message locale precedence.
(
    source "$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)/installer-language.sh"
    OSTYPE=linux-gnu
    assert_equal "$(LC_ALL=C LANGUAGE=zh-Hant installer_system_languages)" en
    assert_equal "$(LC_ALL= LC_MESSAGES=zh_CN.UTF-8 LANG=en_US.UTF-8 LANGUAGE=fr:zh-Hant installer_system_languages)" $'fr\nzh-Hant\nzh_CN.UTF-8'
)
printf '%s\n' 'PASS: bootstrap languages, precedence, aliases/scripts, invalid preferences, Unix locale policy and inert interpolation.'
