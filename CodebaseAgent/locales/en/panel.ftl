panel-confirm = Confirm operation
panel-files = Configuration file
panel-file-opened = File opened; save it, then press r to reload
panel-file-loaded = Configuration loaded; working model unchanged
panel-file-conflict = { $error }; press r to reload and review
panel-file-restore-confirm = Restore the last valid backup? Current file changes will be preserved as a backup or invalid file. The active model instance will stay unchanged.
panel-file-empty-confirm = Create an empty configuration? This clears services, models, defaults and tool settings. The original file is backed up; invalid files are kept separately.
panel-file-accepted = File structure accepted
panel-file-writable = Application data writable; repository writes prohibited
panel-file-body = { $status }

    Configuration file:
    { $path }

    { $details }
    { $permission }

    o: open editor (save, then r to reload)
    r: reload · b: restore backup
    n: create empty configuration · Esc: back
    ↑↓/PgUp/PgDn: scroll
panel-confirm-hint = Enter: confirm · Esc: cancel
panel-file-hint = o: open · r: reload · b: restore · n: new · Esc: back
panel-session-recovery = Conversation recovery failed: { $error }; reopen with /sessions or start with /new
panel-model-removed = Current model configuration removed; select or repair it with /models before sending
panel-config-rejected = Configuration rejected; previous settings kept: { $error }
panel-config-pending = Configuration update pending; this run keeps its snapshot. When idle, use /models and confirm the current model.
panel-tools-restart = Tool scheduling changed; restart to apply. The current execution scope stays unchanged.
panel-model-title = Choose model
panel-thinking-title = Thinking
panel-model-feedback = Model feedback
panel-model-no-match = No matching models
panel-capability-unknown = Capabilities unknown
panel-model-search = Model or service name…
panel-search-prefix = Search:
panel-protocol-unknown = Unknown protocol
panel-tag-chatgpt = [ChatGPT plan]
panel-tag-inapplicable = [Inapplicable]
panel-tag-credentials = [Missing credentials]
panel-tag-current = [Current]
panel-tag-unconfirmed = [Unconfirmed]
panel-model-hint-usage = ↑↓: select · Enter: next · F5: refresh · Ctrl+U: usage · Esc: back · F6: automatic budget
panel-model-hint-refresh = ↑↓: select · Enter: next · F5: refresh data · Esc: back · F6: automatic budget
panel-model-hint = ↑↓ select   Enter next   Esc back
panel-thinking-hint-long = ↑↓: select · Enter: use and return · Esc: models
panel-thinking-hint = ↑↓: select · Enter: use · Esc: back
panel-model-problem = { $error }

    Enter/Esc: back · n: use in a new conversation
panel-policy-off = Off
panel-policy-service = Service default (may be on)
panel-policy-default = On · model default level
panel-policy-level = On · { $effort }
panel-catalog-time-unknown = Catalog update time unknown
panel-catalog-clock = Catalog time incomparable (local clock changed)
panel-catalog-seconds = Updated { $count }s ago
panel-catalog-minutes = Updated { $count }m ago
panel-catalog-hours = Updated { $count }h ago
panel-catalog-days = Updated { $count }d ago
panel-catalog-official = { $time } · official site checked 2026-10-13
panel-field-issue = Data issue { $index }/{ $total }: { $issue } · PgUp/PgDn: browse
panel-catalog-refreshing = { $service }: refreshing model data…
panel-catalog-fetching = { $service }: fetching models…
panel-catalog-retry-error = { $service }: { $error }; F5: retry
panel-catalog-error = { $service }: { $error }
panel-catalog-small = { $count ->
    [one] { $service }: one model excluded due to insufficient context; F5: refresh
   *[other] { $service }: { $count } models excluded due to insufficient context; F5: refresh
    }
panel-catalog-empty = { $service }: no models available; F5: fetch
panel-catalog-unfetched = { $service }: models not fetched yet; F5: fetch
panel-capability-summary = { $source } · levels: { $levels } · default: { $default }{ $note }
panel-capability-unavailable = { $source } · capabilities unknown
panel-levels-unknown = None/unknown
panel-level-undeclared = Unspecified
panel-budget = Budget context/output { $context }/{ $output } · limits { $context_limit }/{ $output_limit }
panel-limit-unknown = Unconfirmed
panel-source-catalog = Catalog
panel-source-official = Official reference
provider-reloaded = Reloaded; edited fields kept. Review before saving.
provider-bound = Connection selected; use /models to select a model. The working model has not changed.
provider-shared-confirm = { $count ->
    [one] Not saved; this shared service change affects one model. Review and save again:
        { $models }
   *[other] Not saved; this shared service change affects { $count } models. Review and save again:
        { $models }
    }
provider-version-conflict = { $error }; Ctrl+R: reload, keep edits and review
provider-discard-exit = Press Ctrl+Q again to discard the draft and exit; any other key keeps editing
provider-discard-back = Press Esc again to discard the draft; any other key keeps editing
provider-title = Model setup
provider-profile-title = Choose model to edit
provider-siwc-title = ChatGPT account (SIWC)
provider-custom-title = Custom model service
provider-search = Service name…
provider-accounts = Account connections
provider-no-match = No matching services
provider-add-model = Add model
provider-hint = ↑↓: select · Enter: edit · F4: disconnect/delete · F8: hide/show · Ctrl+O: file · Esc: back
provider-siwc-hint = ↑↓: select · Enter: run · O: browser · U: usage · R: refresh · Esc: back/cancel
provider-custom-hint = Tab: field · Ctrl+S: save · Ctrl+K: clear key · Ctrl+R: reload · Esc: back
provider-submit-hint = Enter: submit · Esc: back
provider-edit-hint = Enter: edit · Esc: back
provider-scroll-feedback = PgUp/PgDn: scroll feedback · { $hints }
provider-probing = Testing connection…
provider-config-unread = Configuration not loaded; draft kept
provider-service-deleted = Service removed; draft kept. Add it again.
provider-type-changed = Service type changed; draft kept. Reopen this service.
provider-model-deleted = Model removed; draft kept. Add it again.
provider-digits-notice = Capacity accepts digits only (0–9)
provider-key-required = Enter an API key
provider-name-required = Enter a service name
provider-model-required = Enter a remote model ID
provider-digits-required = Capacity accepts digits only
provider-number-large = Capacity value is too large
provider-context-invalid = Context must exceed maximum output, and both must be greater than zero
provider-reserve-invalid = Context cannot keep the existing output reserve; Ctrl+O: adjust the configuration file
provider-name = Service name
provider-api-url = API base URL
provider-api-key = API key (blank keeps saved key; Ctrl+K clears)
provider-model-id = Remote model ID
provider-protocol = Protocol
provider-protocol-chat = OpenAI Chat Completions
provider-protocol-responses = OpenAI Responses
provider-context = Context length
provider-output = Maximum output length
provider-default-context = Default 256k
provider-default-output = Default 4k
provider-test = [ Test connection ]
provider-save = [ Save ]
account-cancel = Cancel waiting
account-browser = Reopen authorization browser
account-verified = Verified account (no email)
account-select = Select connection { $id } · { $email } · { $identity }/{ $plan }
account-add = Add another connection
account-reauth = Sign in again / authorize plan access
account-disconnect = Disconnect (keep configuration and history)
account-refresh = Refresh connection status
account-acknowledge = Got it: use your ChatGPT plan
account-separate = ChatGPT accounts and API key connections are stored separately
account-connection = Connection { $id } · { $email }
account-status = Identity: { $identity }    Plan access: { $plan }
account-incomplete = Connection not yet verified; continue signing in
account-choose = Select a saved connection, or add one with Continue with ChatGPT
account-loading = Reading connection status…
account-plan-notice = Uses your ChatGPT plan; manage access in ChatGPT settings
account-signed-in = Signed in
account-authorized = Authorized
account-not-authorized = Not authorized
account-signed-out = Signed out
account-unavailable = Unavailable
account-login-needed = Sign in again
account-refresh-uncertain = Refresh outcome unknown
account-reconnect = Reconnect required
account-manage-usage = Manage usage
panel-note-suffix = { " " }· { $note }
panel-detail-lines = { $first }
    { $rest }

panel-budget-modes = Context: { $context } · compaction: { $compaction } · saved context source: { $source }

panel-budget-auto = automatic

panel-budget-manual = manual / legacy

panel-source-fallback = client fallback

panel-budget-context = Context

panel-budget-output = Request output

panel-budget-compaction = Compact at

panel-budget-output-limit = Output limit

panel-budget-source = Window source

panel-budget-context-limit = Context limit

panel-model-manual = manual

panel-model-manage = F5 refresh data   F6 automatic budget

panel-model-manage-usage = F5 refresh   F6 automatic budget   Ctrl+U usage
provider-lifecycle-saved = Service settings saved; running tasks keep their configuration.
provider-delete-confirm = Disconnect this connection and remove its { $count } models? Conversation history is kept.
    { $affected }
provider-delete-changed = Configuration changed. Select the service again and review before deleting.
provider-delete-title = Disconnect service
provider-delete-hint = Enter: confirm disconnect · Esc: cancel
provider-key-cleared = The saved authentication binding will be cleared when you save. An empty key sends no authentication.
provider-hidden = Hidden

provider-vertex-required = Enter the resource project ID and location.
provider-vertex-project = Resource project ID
provider-vertex-location = Location (global by default)
provider-google-model = Model ID (optional; can be added after saving)
provider-google-local-save = Save is local only. Enter an official model ID to register it; no default is selected.
provider-google-reference = Official reference: { $model } · { $url } · not an access guarantee
provider-google-hint = Tab fields · Enter save locally · F5 explicitly read Developer models · Esc back
provider-vertex-hint = Tab fields · Enter save locally · Esc back
provider-vertex-local-save = Standard Google ADC; saving does not test access or modify credentials.
provider-vertex-disconnect = This does not remove local Google ADC.

provider-vertex-auth = Authentication (←/→ change; fixed after saving)
provider-vertex-auth-adc = Google ADC
provider-vertex-auth-key = API Key
provider-vertex-key-local-save = Service-account-bound Console Key. Save locally; /models selects a model.
