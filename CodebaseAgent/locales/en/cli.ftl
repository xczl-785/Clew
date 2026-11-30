# Command-line messages; placeholders are raw diagnostic details.
cli-data-unavailable = Local data directory unavailable
cli-config-required = Local data directory unavailable; specify --config
cli-logging-unavailable = Diagnostic logging unavailable: { $reason }
cli-logging-timeout = Diagnostic logging shutdown timed out; final records and health summary may be unavailable
cli-logging-health = Diagnostic logging: dropped={ $dropped }, write failures={ $writes }, maintenance failures={ $maintenance }, oversized={ $oversized }, contention drops={ $contention }
cli-config-invalid = Invalid application configuration { $path }: { $error }
cli-thread-recovery = Thread recovery failed: { $error }
cli-subagent-managed = Subagent records are managed by the parent conversation and cannot be opened as user conversations
cli-repository-binding = Repository binding failed: { $error }
cli-catalog-failed = Conversation catalog unavailable: { $error }
cli-no-model = No model selected
cli-thread-usage = Usage: codebase-agent thread <create|show|compact> --state <thread.jsonl> [--repo <repository-root> | --summary-file <summary.md>]
    codebase-agent thread list --repo <repository-root> [--archived]
    codebase-agent thread <archive|restore> --id <conversation-id>
cli-thread-archived = This conversation is archived. Restore it with codebase-agent thread restore --id <conversation-id> before resuming.
cli-thread-managed-id = --id requires a complete managed conversation ID; file paths are not supported
cli-archive-active = This conversation is open in another process. Close that session before archiving or restoring it.
cli-thread-option = Unknown thread option: { $option }
cli-summary-compact-only = --summary-file is only valid with thread compact
cli-thread-create = Thread creation failed: { $error }
cli-thread-show-options = --repo and --summary-file are not valid with thread show
cli-thread-inspect = Thread inspection failed: { $error }
cli-repo-create-only = --repo is only valid with thread create
cli-summary-read = Could not read compaction summary: { $error }
cli-thread-compact = Thread compaction failed: { $error }
cli-thread-action = Thread command must be create, show, compact, list, archive, or restore
cli-command-retired = { $command } command retired; use codebase-agent for interactive sessions
cli-command-unknown = Unknown command; use codebase-agent [tui], thread, config, or logs
cli-config-value = --config requires a file path
cli-profile-value = --profile requires a value
cli-repo-value = --repo requires a repository root
cli-resume-value = --resume requires a conversation ID
cli-resume-invalid = --resume requires a complete conversation ID; file paths are not supported
cli-resume-not-found = Conversation ID not found: { $id }
cli-resume-ambiguous = Conversation ID is ambiguous: { $id }
cli-option-unknown = Unknown option: { $option }
cli-target-repeated = Startup target option may only be specified once: { $option }
cli-binding-exclusive = --repo and --resume are mutually exclusive
cli-interactive-question = TUI accepts questions interactively; remove the trailing question
cli-config-usage = Usage: codebase-agent config <path|restore> [--config <file>] [--repo <read-only-root>]
cli-config-restored = Application configuration restored: { $path }
cli-logging-inside-workspace = Diagnostic logs are inside the selected workspace; logging is disabled.
cli-workspace-contains-data = The selected workspace contains CodebaseAgent's data directory. Change to a project folder before running codebase-agent, or use codebase-agent --repo "<project-directory>".
