render-role-submitting = { $role } (submitting)

render-role-submission-failed = { $role } (not delivered · Ctrl+U to recover when idle)

render-role-audit = { $role } (not delivered)

render-role-preview = { $role } (generating · not delivered)

render-terminal-small = Resize terminal (min 12 × 9)

render-models-title = Models · ↑↓ select Enter confirm Esc back

render-model-unavailable = { " " }· unavailable

render-model-current = Current model; confirm keeps this conversation

render-model-switch = Switch keeps history and draft

render-models-empty = No models configured

render-models-help = ↑↓ Select · Enter Confirm · Esc Back · PgUp/PgDn Details

render-commands-title = { " " }Commands{ " " }

render-observation-auto = Auto

render-observation-hidden = Hidden

render-observation-open = Open

render-observation-reset = [Auto]

render-feedback-none = None

render-configuration-valid = Current configuration is valid

render-context-approaching = Near limit

render-context-threshold = At limit

render-context-compacting = Compacting

render-context-failed = Compaction failed

render-context-unmeasured = Context: unmeasured

render-model-none = No model

render-reasoning-off = Reasoning off

render-reasoning-default = Reasoning default

render-reasoning-on = Reasoning on

render-welcome-title = Ask a question to explore this codebase.

render-welcome-help = Type below; /sessions opens past conversations.

render-conversation-latest-key = [Ctrl+End Latest]

render-latest = [Latest]

render-timeline-collapse = Timeline Enter · Collapse details

render-timeline-expand = Timeline Enter · Expand details

render-observation-title = { " " }Activity log{ " " }

render-timeline-empty = No execution events in this conversation.

render-record-unselected = No record selected.

render-record-no-body = This record has no tool content.

render-details-title = { " " }Details · Enter Back{ " " }

render-observation-panel = Observation

render-metadata-collapse = [-] Conversation & context  F3

render-metadata-expand = [+] Conversation & context  F3

render-timeline-latest-key = [End Latest]

render-feedback-more = … F3 for full message

render-input-running = Running · Esc Cancel

render-input-steer = Add to task · Enter Send · F7 Queue

render-input-empty = Ask a question, or type / for commands…

render-help-commands = Arrows Select · Enter Insert · Esc Close

render-help-input = Enter Send · Ctrl+J Newline · F6 Activity · PgUp/PgDn Read

render-help-timeline = Arrows Select · Enter Details · End Latest

render-help-detail = Arrows/PgUp/PgDn Read · Enter Back · End Latest

render-help-metadata = Arrows/PgUp/PgDn Read · F3 Collapse

render-help-activity = ↑↓ Select · ←→ Expand/Collapse · F6 Input

render-help-steer-full = Enter Add · F7 Queue · Ctrl+J Newline · Esc Cancel

render-help-steer-queue = Enter Add · F7 Queue · Esc Cancel

render-help-steer = Enter Add · Esc Cancel

render-help-cancel = Esc Cancel

render-help-running-full = Esc Cancel · F2 Observe · Ctrl+C Quit

render-help-running-short = Esc Cancel · Ctrl+C Quit

render-help-commands-short = ↑↓ Select · Enter Insert · Esc Close

render-help-insert = Enter Insert · Esc Close

render-help-input-short = Enter Send · Ctrl+J Newline · F2 Observe

render-help-timeline-short = ↑↓ Select · Enter Details · End Latest

render-help-detail-short = ↑↓ Read · Enter Back · End Latest

render-help-metadata-short = ↑↓ Read · F3 Collapse

render-help-send = Enter Send

render-help-details = Enter Details

render-help-back = Enter Back

render-help-collapse = F3 Collapse

render-help-input-minimal = F6 Input

render-help-input-models = Enter Send · F4 Models · F8 Settings · Ctrl+Q Quit

render-details-prompt = Select a tool event; Enter opens its details.

render-new-conversation = New conversation (not created yet)

render-observation-control = [Observe:{ $mode } F2]

render-reasoning-effort = Reasoning { $effort }

render-context-guidance = Auto-compacts at the limit; /new starts empty

render-conversation-unread = { $count ->
        [one] [1 new message · Ctrl+End Latest]
       *[other] [{ $count } new messages · Ctrl+End Latest]
    }

render-timeline-unread = { $count ->
        [one] [1 new record · End Latest]
       *[other] [{ $count } new records · End Latest]
    }

render-record-without-body = Record: { $label }
    
    This record has no tool content.

render-details-summary = { $details }
    
    Summary: { $summary }
    Full record: { $label }

render-summary-details = { $summary }
    Full record: { $label }
    
    { $details }

render-input-lines = Lines { $start }–{ $end } / { $count }

render-help-full = { $mode } · F2 Observe · F4 Models · F8 Settings · Ctrl+Q Quit

render-metadata = Run status: { $activity }
    Input feedback: { $feedback }
    Repository: { $repository }
    Model: { $model }
    Configuration: { $configuration }
    { $identity }
    { $context }
    { $guidance }
    Running: tool calls that started and have not ended.

render-identity = Thread: { $thread }
    Session: { $session }

render-context-values = Context { $tokens } / { $capacity } | { $percentage }%

render-context-percent = Context { $percentage }%

render-context-normal = Normal

render-context-estimated = Estimated

render-context-hybrid = Hybrid count

render-context-gauge = Context { $tokens } / { $capacity } input · { $percentage }% · compact at { $threshold } · { $source } · { $phase }

render-tool-details = Session: { $session }
    Call: { $call }
    Tool: { $tool }
    Arguments:
    { $arguments }
    
    Output{ $error }:
    { $output }

render-tool-pending = <pending>

render-tool-error = { " " }(error)
