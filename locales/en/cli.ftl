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
cli-thread-usage = Usage: clew thread <create|show|compact> --state <thread.jsonl> [--repo <repository-root> | --summary-file <summary.md>]
    clew thread list --repo <repository-root> [--archived]
    clew thread <archive|restore> --id <conversation-id>
cli-thread-archived = This conversation is archived. Restore it with clew thread restore --id <conversation-id> before resuming.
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
cli-command-retired = { $command } command retired; use clew for interactive sessions
cli-command-unknown = Unknown command; use clew [tui], thread, config, mcp, or logs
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
cli-config-usage = Usage: clew config <path|restore> [--config <file>] [--repo <read-only-root>]
cli-config-restored = Application configuration restored: { $path }
cli-logging-inside-workspace = Diagnostic logs are inside the selected workspace; logging is disabled.
cli-workspace-contains-data = The selected workspace contains Clew's data directory. Change to a project folder before running clew, or use clew --repo "<project-directory>".

# MCP CLI; protocol IDs and machine-readable results are not translated.
cli-mcp-usage = Usage: clew mcp [--config PATH] [--repo DIR] <command>
    list [--json]
    add ID --url URL [--oauth [--issuer URL] [--client-id ID]]
    add ID [--cwd RELATIVE_DIR] [--env-var NAME]... -- ABSOLUTE_PROGRAM [ARG]...
    check ID [--json]
    login ID | logout ID
    set-tools ID TOOL... | set-tools ID --clear
    set-resources ID allow|deny
    enable ID | disable ID | remove ID
    Saving does not start a service. Check discovers tools without calling them.
cli-mcp-workspace-unavailable = Could not open the MCP workspace. Use --repo to choose a valid project folder.
cli-mcp-config-path-unavailable = Could not resolve the MCP configuration path.
cli-mcp-settings-error =
    { $code ->
        [mcp_tools_required] Select a tool with set-tools or allow resources with set-resources before enabling the server.
        [mcp_stop_before_revoking] Disable the server before removing its last configured grant.
        [version_conflict] Another client changed the configuration. Read it again and retry.
        [mcp_server_exists] A server with that ID is already configured.
        [mcp_server_not_found] No saved server has that ID.
        [invalid_mcp_edit] Check the server fields and allowed tool names.
        [invalid_configuration] The current configuration is invalid and was not changed.
        [busy] Another client is saving the configuration. Wait for it to finish and retry.
        [protected_path] Use a trusted configuration file outside the selected workspace.
        [mcp_policy_unavailable] Could not resolve a restricted workspace policy.
       *[other] Could not complete the MCP settings operation.
    } ({ $code })
cli-mcp-format-error = Could not format the MCP result as JSON.
cli-mcp-empty = No MCP servers are configured.
cli-mcp-local-program = Local program
cli-mcp-list-entry =
    { $id } ({ $transport }) · { $destination } · { $state ->
        [enabled] enabled
       *[disabled] disabled
    } · not checked · selected tools: { $count } · resource access: { $resources ->
        [allowed] allowed in configuration
       *[denied] denied in configuration
    }
cli-mcp-list-discovery =
    { $id } ({ $transport }) · { $destination } · { $state ->
        [enabled] enabled
       *[disabled] disabled
    } · not checked · eligible tools discovered automatically ({ $count } excluded) · resource access: { $resources ->
        [allowed] allowed in configuration
       *[denied] denied in configuration
    }
cli-mcp-cancel-handler-unavailable = Could not set up cancellation. The MCP check did not start.
cli-mcp-check-summary =
    Check: { $status ->
        [available] available
        [unsupported-platform] unsupported on this platform
        [policy-denied] blocked by permission policy
        [cancelled] cancelled
       *[unavailable] unavailable
    }; cleanup: { $cleanup ->
        [reclaimed] process group reclaimed
        [closed] transport closed
        [not-started] not started
       *[unconfirmed] not confirmed
    }.
cli-mcp-check-reason = Reason: { $code }
cli-mcp-check-tools = Discovered tools: { $count }. No tool was called and the configuration did not change.
cli-mcp-check-resources =
    Resource capability: { $declaration ->
        [advertised] advertised by the server
       *[not-advertised] not advertised by the server
    }. The check did not list or read resources.
cli-mcp-check-duplicate-name = { $name } (duplicate tool name)
cli-mcp-check-unsupported-schema = { $name } (unsupported schema)
cli-mcp-check-no-availability = The check did not confirm that the server is available.
cli-mcp-settings-saved =
    { $action ->
        [add] Configuration saved. The server is disabled and has not been checked.
        [set-tools] Tool selection saved. The server was not checked or started.
        [set-resources] Resource access preference saved. The server was not checked or started.
        [enable] Enabled in the configuration. The server was not checked or started.
        [disable] Disabled in the configuration; the definition and tool selection are retained.
       *[remove] Server definition removed from the configuration.
    }
