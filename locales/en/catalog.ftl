catalog-field-context = Context limit

catalog-field-output = Output limit

catalog-field-input-modalities = Input modalities

catalog-field-output-modalities = Output modalities

catalog-field-display-name = Display name

catalog-field-name = Name

catalog-field-effort-levels = Reasoning levels

catalog-field-effort-default = Default reasoning level

catalog-issue-invalid = Invalid format

catalog-issue-conflict = Conflicting field values

catalog-issue-insufficient = Insufficient capacity for a text agent

catalog-issue-reference = Differs from official reference; using catalog

catalog-issue-unverifiable = No valid levels; default level unconfirmed

catalog-missing-models = Catalog is missing the data/models array.
catalog-glm-reference-endpoint = GLM reference models are available only for the official endpoint. For an override URL, configure an explicit model profile.

catalog-too-many = Catalog exceeds 10,000 models.

catalog-invalid-id = Catalog model is missing a valid ID.

catalog-duplicate-id = Catalog contains duplicate model IDs.

catalog-siwc-missing-models = ChatGPT catalog is missing the models array.

catalog-siwc-too-many = ChatGPT catalog exceeds 10,000 models.

catalog-siwc-missing-slug = ChatGPT catalog is missing a slug.

catalog-invalid-url = Invalid catalog URL.

catalog-http-initialization = Could not initialize the catalog HTTP client.

catalog-join-url = Could not resolve the catalog URL.

catalog-missing-account = ChatGPT catalog requires a registered account.

catalog-missing-store = ChatGPT catalog is missing its account storage path.

catalog-account-required = Sign in to the ChatGPT account or enable shared usage; /configure manages accounts.

catalog-cancelled = Catalog fetch cancelled; existing data retained.

catalog-field-issue = { $field }: { $reason }

catalog-failure-retained = { $reason }; existing data retained.

catalog-parse-failed = Could not fetch model catalog: { $reason } Existing data retained.

catalog-account-unavailable = Could not access the ChatGPT account: { $reason }

catalog-source-catalog = Current endpoint catalog { $path }

catalog-source-catalog-invalid = Invalid current endpoint catalog field { $path }

catalog-source-official = Official documentation fallback (not live API; checked { $date }): { $url }

catalog-source-siwc-protocol = Official SIWC protocol: Responses and the functions namespace; account availability depends on the actual catalog and requests.

catalog-source-siwc-reasoning = Reasoning levels from the current ChatGPT account catalog

catalog-feature-text-input = text input

catalog-feature-text-output = text output

catalog-feature-tools = function tools

catalog-feature-responses = Responses protocol

catalog-feature-chat = Chat protocol

catalog-refusal = Model is unsuitable for this text agent: { $feature } is unsupported ({ $source }).

catalog-feature-gemini = Gemini GenerateContent

catalog-feature-anthropic = Anthropic Messages
