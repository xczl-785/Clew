ui-command-sessions = Browse this repository’s conversations
ui-command-new = Start a new conversation; keep history
ui-command-models = Select a model ; keep this conversation
ui-command-configure = Configure access, discover and test models
ui-command-settings = Open settings
ui-command-language = Choose the interface language
ui-command-usage = Show cumulative token usage for this conversation
ui-usage-no-sample = No model requests yet
ui-usage-unreported = not reported
ui-usage-anomaly = invalid data
ui-usage-session = Conversation total (main thread) · { $requests } requests · input { $input } · cache hit { $ratio } (billed input){ $cache_write ->
    [none] { "" }
   *[other] { " · cache write " }{ $cache_write }
} · output { $output }
ui-usage-last = Last request (diagnostic) · { $model } · input { $input } · cache hit { $ratio } (billed input){ $cache_write ->
    [none] { "" }
   *[other] { " · cache write " }{ $cache_write }
} · output { $output }
ui-switch-running = Cannot switch models while running; press Esc to cancel first
ui-switch-running-short = Cannot switch while running
ui-configure-running = Cannot configure access while running; finish or cancel first
ui-configure-running-short = Cannot configure while running
ui-exit-running = Task running; Esc cancels, then exit. Ctrl+C exits immediately
ui-restored-unknown = Tool outcome unknown after interruption; the call was not retried automatically.
ui-restored-cancel = Turn cancelled; persisted facts above were retained.
ui-restored-interrupt = Session interrupted; persisted facts above were retained.
ui-command-alias = Alias { $alias } · { $description }
ui-submission = Question not sent: { $error }
ui-unknown-command = Unknown command: { $command }; type / to see commands
ui-restored-header = Recovered { $count } model-visible history entries into a new session. Historical tools and committed process replies appear in the work log; execution is not replayed.
ui-current-session = Current session: { $session }
ui-restored-failure = Turn failed: { $kind }.
ui-session-boundary = ── Session { $session } ──

ui-usage-history-incomplete = History usage is incomplete; totals cover recorded requests only

ui-usage-no-recorded-sample = No recorded model usage yet
ui-command-compact = Compact this conversation's context
ui-compact-completed = Context compacted.
ui-compact-empty = There is no conversation content to compact.
ui-compact-queue-paused = Queued requests are preserved. Automatic dispatch is paused; submit a new request to continue.
