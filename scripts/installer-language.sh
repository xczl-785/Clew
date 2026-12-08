# Generated translations are inert records read as data, never sourced or eval'd.
installer_data="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)/generated/installer.tsv"
installer_locale=en

installer_match_locale() {
    local tag=${1%%[.@]*} language script_tag= region= part kind id lang script regions default
    tag=${tag//_/-}
    # POSIX tr is available on the supported bootstrap platforms (including Bash 3.2).
    tag=$(printf '%s' "$tag" | tr '[:upper:]' '[:lower:]')
    case "$tag" in c|posix) printf en; return ;; esac
    language=${tag%%-*}
    local remaining=${tag#"$language"}
    while [[ $remaining == -* ]]; do
        remaining=${remaining#-}; part=${remaining%%-*}; remaining=${remaining#"$part"}
        case ${#part} in 4) [[ -n $script_tag ]] || script_tag=$part ;; 2|3) [[ -n $region ]] || region=$part ;; esac
    done
    local fallback= regional=
    while IFS='|' read -r kind id lang script regions default; do
        [[ $kind == locale && $lang == "$language" ]] || continue
        script=$(printf '%s' "$script" | tr '[:upper:]' '[:lower:]')
        if [[ -n $script_tag ]]; then
            if [[ $script == "$script_tag" ]]; then printf '%s' "$id"; return; fi
        else
            [[ $default != true ]] || fallback=$id
            regions=$(printf '%s' "$regions" | tr '[:upper:]' '[:lower:]')
            case ",$regions," in *",$region,"*) regional=$id ;; esac
        fi
    done < "$installer_data"
    [[ -z $script_tag ]] || return 0
    printf '%s' "${regional:-$fallback}"
}

installer_system_languages() {
    local base=${LC_ALL:-${LC_MESSAGES:-${LANG:-C}}} candidate
    if [[ ${OSTYPE:-} == darwin* ]]; then
        # defaults prints a property-list array; accept language tags only.
        local preferred
        preferred=$(defaults read -g AppleLanguages 2>/dev/null | sed -n 's/^[[:space:]]*"\{0,1\}\([A-Za-z][A-Za-z0-9_-]*\)"\{0,1\},\{0,1\}[[:space:]]*$/\1/p') || true
        if [[ -n $preferred ]]; then printf '%s\n' "$preferred"; return; fi
    fi
    case "${base%%[.@]*}" in C|POSIX) printf 'en\n'; return ;; esac
    if [[ -n ${LANGUAGE:-} ]]; then
        local remaining=$LANGUAGE
        while [[ -n $remaining ]]; do
            candidate=${remaining%%:*}
            [[ -z $candidate ]] || printf '%s\n' "$candidate"
            if [[ $remaining == *:* ]]; then remaining=${remaining#*:}; else remaining=; fi
        done
    fi
    printf '%s\n' "$base"
}

installer_text() {
    local key=$1; shift
    local kind locale name value template= prefix parameter argument found
    while IFS='|' read -r kind locale name value; do
        if [[ $kind == message && $locale == "$installer_locale" && $name == "installer-$key" ]]; then template=$value; break; fi
    done < "$installer_data"
    [[ -n $template ]] || { printf 'Unknown bootstrap message: %s\n' "$key" >&2; return 1; }
    while [[ $template =~ \{([a-z_]+)\} ]]; do
        parameter=${BASH_REMATCH[1]}
        prefix=${template%%\{"$parameter"\}*}
        printf '%s' "$prefix"
        template=${template#*\{"$parameter"\}}
        found=false
        for argument in "$@"; do
            if [[ ${argument%%=*} == "$parameter" ]]; then printf '%s' "${argument#*=}"; found=true; break; fi
        done
        $found || { printf 'Missing bootstrap argument: %s\n' "$parameter" >&2; return 1; }
    done
    printf '%s' "$template"
}

installer_initialize_language() {
    local explicit=$1 has_explicit=$2 preference=${CODEBASE_AGENT_LANG:-} candidate matched choices=
    installer_locale=en
    while IFS= read -r candidate; do
        matched=$(installer_match_locale "$candidate")
        if [[ -n $matched ]]; then installer_locale=$matched; break; fi
    done < <(installer_system_languages)
    $has_explicit && preference=$explicit
    if [[ -n $preference && $(printf '%s' "$preference" | tr '[:upper:]' '[:lower:]') != auto ]]; then
        matched=$(installer_match_locale "$preference")
        if [[ -n $matched ]]; then installer_locale=$matched
        elif $has_explicit; then
            while IFS='|' read -r candidate matched _; do
                [[ $candidate != locale ]] || choices="${choices:+$choices, }$matched"
            done < "$installer_data"
            installer_text invalid-language "language=$preference" "choices=$choices" >&2; printf '\n' >&2; return 2
        else
            installer_text invalid-environment "language=$preference" >&2; printf '\n' >&2
        fi
    fi
}
