diagnostics-operation-generation = Model request
diagnostics-service-error = The model service returned an unclassified error; check diagnostic logs for the error code
diagnostics-operation-probe = Connection test
diagnostics-operation-catalog = Model catalog request
diagnostics-failed = { $operation } failed: { $reason }
diagnostics-http = HTTP { $status }: { $reason }
diagnostics-authorization-http = ChatGPT authorization returned HTTP { $status }; check proxy and access restrictions, and sign in again in /configure if needed
diagnostics-usage-limit = ChatGPT shared usage limit reached; Manage usage: https://chatgpt.com/settings/usage
diagnostics-usage-unavailable = ChatGPT shared usage service is unavailable; retry later or open Manage usage: https://chatgpt.com/settings/usage
diagnostics-siwc-auth = ChatGPT authorization expired; sign in again in /configure
diagnostics-siwc-permission = ChatGPT account or shared usage permission is insufficient; manage the account and Manage usage in /configure
diagnostics-siwc-rate = ChatGPT request rate or shared usage is limited; Manage usage: https://chatgpt.com/settings/usage
diagnostics-balance = Insufficient balance; check your account balance with the service
diagnostics-mimo-auth = Authentication failed; check that the API / Token Plan key matches its endpoint in /configure
diagnostics-mimo-rate = Request limited by rate or plan allowance; check your plan status and request rate
diagnostics-moderation = Request did not pass content moderation; review the request content
diagnostics-authentication = Authentication failed; check the key and endpoint in /configure
diagnostics-forbidden = Access denied; check account permissions, access policy and endpoint. This does not establish that the key is invalid
diagnostics-catalog-missing = Catalog route not found; check the base URL and catalog API. This does not establish that generation is unavailable
diagnostics-resource-missing = Route or resource not found; check the base URL, API protocol and model ID in /configure. This does not establish that the model is missing
diagnostics-rate = Request limited; check request rate and service limits
diagnostics-rejected = Service rejected the request; check API protocol, model ID and request parameters
diagnostics-reasoning-effort = Model rejected the reasoning parameter; choose a supported effort or service default in /models
diagnostics-server = Service temporarily unavailable; retry later and check service status
diagnostics-status = Service returned a failure status; check connection settings and service status
diagnostics-timeout = Network request timed out; check connectivity and service response time
diagnostics-connection = Connection not established; check the network, proxy and endpoint
diagnostics-proxy-config = Invalid proxy configuration; check system or environment proxy settings
diagnostics-proxy-automatic = Automatic proxy configuration is not supported; use supported system, manual proxy or direct settings
diagnostics-proxy-failed = Proxy discovery or connection failed; check proxy availability and try again
diagnostics-transport-request = Request transmission failed; check endpoint and network settings
diagnostics-transport = Network transmission failed; check connectivity and service status
diagnostics-siwc-signin = ChatGPT sign-in or shared usage access is required; manage the account in /configure
diagnostics-request-rejected = Request rejected; check protocol, model ID and request parameters
diagnostics-unavailable = Service or network unavailable; check connectivity and service status
diagnostics-empty-response = The model returned neither text nor a tool call. Check that the service supports the selected protocol
diagnostics-missing-terminal-event = The response stream ended without a completion event. Check for a network or proxy interruption
diagnostics-incomplete-tool-identity = A model tool call had an incomplete ID or name. Check the model’s tool calling support
diagnostics-malformed-tool-arguments = The model returned malformed tool arguments. Check the model’s tool calling support
diagnostics-duplicate-tool-call-id = The model repeated a tool call ID in one batch. Check the service’s tool calling compatibility
diagnostics-provider-response-parse = Could not parse the model response using the selected protocol. Check the protocol and use clew logs to locate diagnostics
diagnostics-output-limit-reached = The model reached its output limit and the response was truncated. Continue with a new message or increase the model output limit
diagnostics-context-window-exceeded = The model reached its context window limit. Shorten the input, compact the conversation, or choose a model with a larger context window
diagnostics-model-refusal = The model explicitly refused this response. Adjust the request before continuing
diagnostics-provider-paused = The model service paused this response before completion. This response dispatched no tool calls; you can continue
diagnostics-malformed-function-call = The model service reported a malformed function call. This response dispatched no tool calls; you can retry the request
diagnostics-history-projection-invalid = Conversation history could not be converted to this model’s request format. Switch back to the previous model or start a new conversation
diagnostics-stream-rate-limited = The model service reported a rate limit during streaming. Try again later
diagnostics-quota-exhausted = The model service reported exhausted quota. Check your quota or billing
diagnostics-images-unsupported = The model does not support these images. Switch models or remove the images
diagnostics-invalid-response = The model response was invalid for an unknown reason. Use clew logs to locate the model_attempt_failure entry for this turn
diagnostics-deadline = Wait deadline reached; whether the server stopped is unconfirmed
diagnostics-config-invalid = Invalid configuration; check fields, model protocol and capacity. Draft retained
diagnostics-config-unreadable = Configuration cannot be read; reload successfully before saving or restoring
diagnostics-config-conflict = Configuration changed; draft retained. Reload and confirm your changes
diagnostics-config-busy = Another instance is saving configuration; wait and retry
diagnostics-config-protected = Configuration path is restricted or its write boundary cannot be verified; check paths and symbolic links, and use a configuration file outside the repository
diagnostics-config-credentials = Local credential write failed; check system credential storage. Configuration not saved; draft retained
diagnostics-config-write = Configuration write failed; check directory permissions and free space. Original configuration retained
diagnostics-config-backup = No valid backup to restore; check the configuration file or explicitly create a new one
diagnostics-config-cleanup = { $reason }; new credential cleanup failed. Unreferenced credentials may remain in local storage
diagnostics-probe-text = Text response
diagnostics-probe-tools = Tool roundtrip
diagnostics-probe-capacity-invalid = Invalid test capacity settings
diagnostics-probe-timeout = Test timed out; whether the server stopped is unconfirmed
diagnostics-probe-pass = { $kind } passed (this sample only)
diagnostics-probe-mismatch = { $kind } did not meet expectations; a text response does not establish tool compatibility
diagnostics-probe-cancelled = Test cancelled; whether the server stopped is unconfirmed
diagnostics-probe-capacity = Test request exceeds configured capacity; edit the actual window/output reserve
diagnostics-probe-failed = Test execution failed; check model settings
diagnostics-probe-no-result = Test returned no result
diagnostics-probe-discard-cancelled = Test cancelled; late result was not accepted
diagnostics-probe-stale = Configuration or credentials changed; test result is stale
diagnostics-config-structure = Invalid configuration structure at line { $line }, column { $column }
diagnostics-config-read = Cannot read configuration: { $path }

diagnostics-google-auth = Google rejected this credential; check the configured Gemini API Key or Google ADC

diagnostics-google-permission = Google denied access for this request; check access for this model and project

diagnostics-google-api-disabled = The Google API used by this connection is not enabled for the project

diagnostics-google-project = Google reported a project or billing configuration problem; check this connection’s project

diagnostics-google-model = Google could not use this model on the selected route; check the model ID and any resource location

diagnostics-google-request = Google rejected the request format or arguments

diagnostics-google-blocked = Google blocked this response; this turn did not complete

diagnostics-google-incomplete = Google did not return a complete response

diagnostics-vertex-adc-missing = No standard Google ADC source was found; set up Application Default Credentials for Vertex AI

diagnostics-vertex-adc-invalid = The standard Google credential source is invalid or unsupported; check your Application Default Credentials

diagnostics-vertex-adc-token = Google ADC did not supply an access token; check your Application Default Credentials

diagnostics-vertex-adc-retry = Google ADC could not refresh the token right now; retry when the authentication service is reachable

diagnostics-local-rejected = Local configuration, input or Hook rejected this operation; check the local notice and settings
