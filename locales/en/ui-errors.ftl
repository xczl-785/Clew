ui-cancelled = Turn cancelled
ui-history-error = Internal history consistency failure
ui-compact-error = Automatic context compaction failed
ui-compact-ineffective = Automatic compaction did not reduce the request
ui-compact-limit = Context still exceeds the limit after automatic compaction
ui-compact-token-limit = Token limit still exceeded after automatic compaction
ui-persistence = Conversation persistence failed
ui-persistence-session = Session unavailable after a persistence failure; reopen or start a new one
ui-selection-history-invalid = Cannot safely build this request from the current history. Check history integrity or start a new conversation; original records are unchanged.
ui-selection-history-replay = History failed replay validation for this connection; choose a compatible model or start a new conversation
ui-sessions-unmanaged = Conversation list requires managed TUI; Esc to return
ui-untitled = Untitled conversation
ui-unrecoverable = Unrecoverable conversation
ui-models-unmanaged = Model selection requires managed TUI; start with --profile to choose a model
ui-byte-error = Context limit exceeded: { $actual } bytes exceeds { $limit }
ui-token-error = Context limit exceeded: { $actual } tokens exceeds { $limit }
ui-selection-rejected = Model not switched: { $error }
ui-selection-restored = Model not switched: { $error }. The original model was restored with its previous settings; conversation records are retained.
ui-selection-restore-failed = Model not switched: { $candidate }. Restoring the previous model also failed: { $fallback }. Questions are blocked; records remain at { $path }. Select a model to retry, or start a new conversation.
ui-session-not-ready = Session not ready: { $error }; reopen with /sessions or start with /new
ui-rename-failed = Title save failed: { $error }; Enter to retry, Esc to cancel
ui-sessions-failed = Could not read conversations: { $error }; Ctrl+L to retry, Esc to return
ui-model-unavailable = Model unavailable: { $reason }

ui-command-running = Finish or cancel the current task before using { $command }; your draft is preserved.

ui-repeated-tool-calls = Repeated identical tool calls continued after a warning. This turn is paused; confirm whether to continue or provide a new direction.
