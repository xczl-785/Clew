settings-title = Settings

settings-language-title = Language

settings-follow-system = System default

settings-current = Current: { $language }

settings-source = Source: { $source }

settings-help = ↑↓ Select · Enter Save · Esc Back · Ctrl+R Reload

settings-save-failed = Could not save: { $reason }

settings-conflict = Settings changed in another instance. Reload before saving; your choice is retained.

settings-invalid = Settings are unreadable or incompatible. The original file was kept; use --lang to choose a language for this run.

settings-write-protected = Settings cannot be written here. Check permissions and keep application data outside the read-only repository.

settings-write-failed = Settings could not be saved. The previous choice is unchanged.

language-invalid = Unsupported language: { $language }. Choose { $choices }.

language-invalid-env = CODEBASE_AGENT_LANG is invalid; using saved or system preferences.

language-source-command = Command line

language-source-environment = Environment

language-source-settings = Saved preference

language-source-system = System

language-source-selection = Your selection

language-command-help = Open application settings (F8)

language-direct-help = Choose the interface language

elapsed-under-second = Elapsed: <1 s

elapsed-seconds = Elapsed: { $seconds } s

elapsed-minutes = Elapsed: { $minutes } m { $seconds } s

generic-display-error = This message could not be displayed (L10N).

role-user = You

role-agent = Agent

role-system = System

role-error = Error

activity-tool-count =
    { $count ->
        [one] { $count } tool call
       *[other] { $count } tool calls
    }

language-prefix-value-required = { $flag } requires a value.

language-prefix-conflict = Conflicting values for { $flag }.
