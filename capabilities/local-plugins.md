# Local extensions and plugins

Desktop → Settings → Extensions & Plugins contains Plugins, Skills and MCP
services. Plugin details open in the same full-page settings view. Desktop owns
installation and configuration. Desktop and TUI share the same local runtime
for enabled Skills, approved MCP tools and root-session maintenance.

The All view keeps the four built-ins in their catalog positions in a borderless
2×2 grid. Install/uninstall changes only the trailing add/menu action; installed
external packages appear in a separate two-column section below. The Installed
filter combines both sources. Enabled/healthy rows show no extra status badge;
setup, authorization, disabled and error states retain a short hint. Search and
the Manage menu stay available in either filter.

The list and details distinguish package repair, service name conflicts,
unavailable local credentials, sign-in, changed launch commands and partial
tool availability. A failed network check remains retryable. A broken Skill
alone does not block a healthy remote service. After removal, a pending
cleanup row offers cleanup again instead of enable or uninstall.
Desktop MCP settings and TUI `/mcp` use the session's reported diagnostics
for recovery hints. Partial results identify affected services. A session-wide
failure only has a code, so neither client guesses the service.

| Built-in package | Service | Default access |
| --- | --- | --- |
| Context7 | Optional API Key; anonymous access when no key is saved | The two named documentation tools only |
| GitHub | GitHub App device login | Read-only; repositories, issues and pull requests toolsets |
| Notion | Browser OAuth with PKCE; no manually entered key | Read-only Notion tools |
| Google Workspace | Personal OAuth with a Google Cloud Web or Desktop client | Search/read Drive files and Gmail threads; optional writes are off by default and controlled per service |

## GitHub device login

On Windows, macOS and Linux, builds configured with a GitHub App offer device login
for the built-in plugin. Desktop first shows that it is requesting a code, then
asks you to confirm in the native dialog. Note the short code and enter it only
at [GitHub device verification](https://github.com/login/device). Desktop shows
that it is waiting for browser authorization only after the OS accepts the
request to open the page. This does not confirm that the page loaded.
Only the attempt ID and phase reach the workbench. Cancelled or superseded
attempts cannot advance the display. Connection failures, timeouts, browser
launch failures and expired codes have separate messages.
A completed login replaces the previous credential only if the target plugin state and its owned MCP configuration
still match; unrelated settings changes do not cancel login. Cancelling before authorization leaves the old credential intact.
Clew keeps the token pair in protected storage and refreshes it on demand.
Clew keeps the login across temporary failures and lost refresh responses.
After an uncertain rotation it stops the current request. The next active
request can try refreshing again. If GitHub rejects that token, sign in again.
Disconnect clears the local
credential. Manage remote access in GitHub's application settings.

Local and release builds use [Clew by xczl-785](https://github.com/apps/clew-by-xczl-785/installations/new)
by default. Install it on your account and select the repositories you want to use.

Distributors using their own identity can [register a GitHub App](https://github.com/settings/apps/new)
with Device Flow enabled, expiring user tokens and no webhook. For existing tool
groups, start with Contents read and Issues and Pull requests read/write.
Install the app on the selected repositories. Use only the public Client ID,
never an app secret or private key. Override the [Cargo default](../.cargo/config.toml)
with `CLEW_GITHUB_APP_CLIENT_ID` in the build environment.
Without a valid ID the login control stays hidden.

Clew requests GitHub’s `context` toolset with every category selection and
admits only its read-only `get_me` tool. You can check the signed-in account
even with just Issues or Pull requests enabled. For “my repositories”, enable
Repositories, get the login with `get_me` and use `user:<login>` in
`search_repositories`. This search covers
repositories owned by the account and visible to the connection. It does not
enumerate the app installation or include every organization repository.

### GitHub permissions and local CLI

Sign in again if you previously used a personal access token. Clew ignores
the old credential and removes its local reference after successful login.
Read-only is on by default. Turning it off allows supported Issue and PR edits
for selected tool groups when both the app and account have write access.
The tool groups and read-only switch scope the explicit
local tool list and the [GitHub request headers](https://github.com/github/github-mcp-server/blob/main/docs/remote-server.md#optional-headers).

Prefer plugin tools for repository, issue and PR work, local git for branch,
commit and push operations, and gh for current-branch PR discovery or Actions
logs. Verify the acting account and target when switching channels for writes.
A denial does not authorize another channel.

The **local gh command line** can be used without the plugin’s token when you
already signed in to gh. A status check uses the installed CLI for GitHub.com,
requires no registered project, and does not import that login into the plugin.
Use gh directly in your terminal, or ask Clew to run a command. In default
Ask/Auto, a command that needs GitHub access requires the existing per-command
network approval. The login check itself does not grant that approval.
The status check excludes project and Clew data directories as executable
sources; it does not expose the account token.

The
[Notion writing toggle limits access to specific documented editing tools](https://developers.notion.com/guides/mcp/tools-faqs), not all server tools or
silent approval. Use Notion's own connection settings to revoke access remotely;
Clew's disconnect ends the saved local authorization. Notion OAuth uses the
platforms supported in [MCP-006](mcp-client.md#mcp-006-http-oauth-显式授权).

- Install enables the packaged Skill independently of setup, authorization expiry,
  and remote connectivity. An installed plugin that still needs a credential
  clearly says so. An unreadable GitHub or Google credential store shows local
  authorization as unavailable. Disconnecting Google keeps its client settings.
  Disconnecting Notion keeps the plugin installed.
  HTTP 401 rejects the specific access token sent. A usable refresh token
  remains available for the next request. Connection failures, missing scopes
  and 403 do not indicate an expired key.
- Check Connection negotiates with the currently saved service and reads its
  available tool schemas; it does not execute any tool. The result is temporary,
  separate from intent and credential state. HTTP connection checks and explicit
  OAuth authorization are user-level actions, independent of project registration.
  GitHub requires a saved credential before a connection check. The Shell sandbox's `permissions.network` remains deny by default;
  installing, checking, or using a plugin does not change that command policy.
- Disable unmounts the Skill and the service at their existing safe refresh
  boundaries; retained options and credentials are available when re-enabled.
  Removing write options denies stale tools from earlier runtime catalogs.
- Built-in repair restores the bundled package as a unit. Installation on an
  already installed plugin and re-enabling it repair missing or damaged files
  without resetting options or accounts. LF and CRLF are equivalent for bundled
  text files. A conflicting unmanaged directory is not replaced.
- Uninstall removes the plugin's managed row, package and protected credentials.
  Retry cleanup only processes that plugin's retired resources, even if a new
  credential or version is already active. Uninstall remains a separate action. A manual
  server with the same ID is not overwritten or removed.

## Google Workspace guided setup

Install and enable Google Workspace under Extensions & Plugins. Select Gmail, Drive or both. Both write switches default to off.

1. Choose **Create personal client**. Register the exact Web redirect URI `http://127.0.0.1:42863/api/handoff/google/callback` and enable the selected APIs. You can also use an external application.
2. Choose or drop a downloaded Web or Desktop client JSON. Clew checks the redirect locally, then opens browser authorization. Web clients use the registered fixed callback above; a Desktop client may fall back to an available loopback port when that port is occupied. You can enter the client ID and secret manually for the Web flow. No CLI login or recheck is needed.
3. Verify the account and each service’s actual access. If an API is disabled, use the project link to enable it and retry. Choose **Update access** to grant additional services or writes.

| Service | Read tools | Opt-in write tools |
| --- | --- | --- |
| Drive | `search_files`, `read_file_content` | `create_file`, `upload_file` |
| Gmail | `search_threads`, `get_thread`, `extract_attachment` | `create_draft`, `send_message`, `reply` |

An existing CLI installation and its tokens are left untouched. Users upgrading from the CLI need a one-time browser authorization. Credentials use Windows protected storage, macOS Keychain or Linux Secret Service with a permission-restricted local fallback. If Linux cannot launch the browser, the terminal prints a login URL. The ten-minute replacement flow keeps the existing connection until the same account, selected services, requested permissions and new refresh token are verified. Disconnect before switching accounts. Disconnecting removes local access only. Clearing the client also removes its stored secret.

Desktop and TUI use the same runtime and Ask / Auto / Full Access approvals. Sending and replying are irreversible. Drafts are never sent automatically. The connector cannot change sharing permissions or delete files. Only a verified, project-readable, repository-relative regular file can be uploaded (up to 100 MiB, in 4 MiB chunks). Drive text reads are limited to 10 MiB. Google Sheets CSV export covers the first sheet. The JSON argument limit is 8 MiB for `create_file`, `create_draft`, `send_message` and `reply`.

Gmail attachments are read on demand using the exact message and attachment IDs from `get_thread`, including inline MIME file parts. The 25 MiB limit applies per attachment. PDF, DOCX, XLSX, CSV and UTF-8 text support outlines and section windows (12,000 UTF-16 units by default, 50,000 maximum). There is no OCR. The normal MCP output and paging budgets still apply.

## Proxies and connection diagnostics

Plugin HTTP connections, OAuth, catalog and GitHub package downloads use the
same host routing policy as models; see [Host network contract](../docs/contracts/HOST_NETWORK_CONTRACT.md).
Normal HTTPS DNS and TLS follow the user's network, including private HTTPS and
TUN/VPN synthetic addresses; Clew no longer classifies addresses or maintains
per-host Fake-IP exceptions. Authorization, approved source checks and the
project's network permission remain distinct from host route selection.

Only catalog/package GETs follow up to five validated HTTPS redirects, with
cross-origin credentials removed. MCP, token exchange, and write requests
retain their own non-redirecting/non-replaying contract. Connection feedback
is credential-free; selected proxy failure never triggers a direct retry.

## External packages

Choose **Install external plugin** in the Plugins section. Open a local package
directory (including a directory copied from another machine), enter a GitHub
repository URL optionally pinned to a ref or full commit, or pick an entry from
a static GitHub registry. The registry is a small JSON file with
`{"version":1,"plugins":[{"id":"example","repository":"https://github.com/acme/example","reference":"v1"}]}`.
GitHub package requests do not require a registered project, git, or SSH. A direct
GitHub install uses the repository root; a `/tree/…` URL names a ref, not a
monorepo subdirectory. A marketplace entry may instead name a relative
package subdirectory, which is preserved with the reviewed GitHub origin and
in desired-state export. A bare URL follows the default branch; a branch or
tag stays attached to that ref. A full 40-character SHA stays pinned. Older
installs with no recorded ref retain their previous default-branch behavior.
The preview identifies the tracked ref, resolved commit/content digest,
service declarations, and Skills. Confirmation reads and rechecks the exact
reviewed commit, even if the tracked ref moves during review.

Public reads start anonymously. If GitHub responds with 404 or 401, Clew can
retry with the current protected built-in GitHub device login, provided the
GitHub App is installed on the target private repository and can read
Contents. This grant is used only at the fixed GitHub REST authority; private
snapshots use the verified tree and raw blob API rather than following
redirects. A missing or expired grant prompts sign-in on manual operation.
No token goes to the renderer, configuration, export, or diagnostics.

Opening the Desktop Plugins section can check the tracked refs of installed
GitHub packages, at most once per source and locked commit within 12 hours of
the running app. It only compares commit identities; it neither downloads
package content nor changes saved settings. It never starts with application
launch, configuration reads, or history browsing. Offline, rate-limited, or
private checks without a ready grant are silent; the passive check does not
rotate OAuth credentials. An **Update available** badge opens the manual
review. **Check for updates** resolves the tracked ref and compares digest;
a new commit alone does not prove different package content. Packages sharing
a repository and tracked ref share one head lookup per batch. A manual review
that finds identical content dismisses the current update badge.

An approved replacement is staged and read back before switching the saved
revision and its service definitions together. Failed staging or a conflicting
configuration write leaves the old revision active. After the switch Clew
retires the previous credentials, trial records and revision-specific npm/uv caches.
Cleanup failure does not roll back the new version. Matching disabled Skills
stay disabled. Tool choices are retained as intent and require a fresh grant.
Changing a local runner also requires a fresh launch review and tool grant.
Toggling the plugin or changing another service cannot approve the new runner.

### Recovering an external package

The first replacement keeps one intact local copy of the previous package.
Later replacements move that fallback forward only after a successful tool
call on every service of the active revision. Discovery alone, a failed call
or a late result from another revision cannot qualify it. With a Skill-only
package the existing fallback stays in place. A retained revision is inactive
and stays out of portable exports.

Open the installed external plugin's details in Desktop and confirm the
retained revision, or request a restore in the root session. Clew uses the
retained package without re-downloading it and checks
the saved configuration revision, publisher, plugin ID, package digest and
service ownership before switching. A damaged fallback or conflicting
service leaves the current revision active. Restore keeps the enabled state
and disabled Skills, consumes the fallback and requires fresh service grants.
It never restores a credential or replays a call. Uninstall retires both
revisions. Failed removal stays in the same plugin's cleanup queue.

There is no automatic package replacement, clone hook,
dependency installation command, or registry-driven trust.

### Plugin maintenance in a root session

Desktop and TUI root sessions with a host settings store expose
`manage_plugins`. Managed child sessions have no maintenance tool.
`list` and `inspect` read local status without a network check or a new
approval. Other actions go through the session approval policy.
The model receives service IDs, status codes and setup guidance without
local paths, endpoints, command lines, account names or credentials.
`check` reports usable and unavailable selected tools with diagnostic codes.
It only probes already enabled services with current launch
approval. A successful check does not prove a business operation succeeded.
An explicit `check_update` compares the tracked GitHub commit without changing
the installation. An unavailable lookup does not imply the package is current.

Maintenance targets the revision from the latest list or inspection.
The session can request `retry_cleanup` for one plugin, `repair` for
installed bytes or `restore` for the retained package. A repair uses the bundled plugin or the
original external source and exact installed digest. GitHub repairs keep
the locked commit and tracked ref. A changed source requires review in
Plugins settings. A disabled plugin stays disabled. New installs, sign-in,
new launches and tool grants remain owner decisions.

Regression coverage in `src/plugin_management/m4_tests.rs` includes
`recovery_` and `agent_maintenance_` fixtures.

### Catalog marketplace

In Plugins → Manage → Plugin marketplace, add a GitHub repository, a public
HTTPS index ending in `.json`, or choose a local directory. GitHub and local
catalogs look for `.claude-plugin/marketplace.json`, `marketplace.json`, then
`registry.json`. The supported [Claude marketplace index format](https://code.claude.com/docs/en/plugins/create-marketplace)
subset points to a plugin directory relative to the catalog repository or
folder, or to a GitHub repository with an optional ref or full commit. The
existing Clew static registry entries are also supported. An HTTPS-only index
can point to GitHub sources; it has no local/repository root for relative
entries. Unsupported package-source types do not grant executable capability.
A listing is not support for additional Claude plugin components or hooks.

GitHub catalog reads use the same public-first protected device login and
fixed host as package reads. Opening the catalog shows the locally saved
snapshot. Hosted HTTPS indexes accept ordinary query selectors such as
`?raw=1` and read-only presigned links. The configured URL and HTTP request
retain the full query; logs and failures do not expose it. URL userinfo is
not supported; the existing source authorization and HTTPS/TLS checks still apply.
Add and Refresh are explicit reads; an unavailable origin leaves
the previous snapshot intact. Search and Remove are local; removing a
marketplace does not uninstall its plugins. Selecting an entry opens the
normal package review and native confirmation and does not establish tool
or launch approval. Application startup, config reads and history remain
offline.

The marketplace starts with a preview. The preview uses the actual package ID
and digest to distinguish a first install, same-content repair and replacement,
including replacements from a local directory. The completion message requires
the returned installed package to be ready with the reviewed digest. A tracked
update is visible in both the list and details until its contents are checked.

Clew accepts the supported subset of the
[Agent Plugins 1.0.0 format](https://github.com/agentplugins/agent-plugins-spec/blob/main/spec/1.0.0.md):
a manifest, optional `mcp.json`, and optional Skill directories. Claude's
`.claude-plugin/plugin.json` and `.mcp.json` metadata locations are accepted.
Unknown manifest/server fields and explicit null optional metadata are ignored;
schema URLs are advisory, never fetched. HTTP accepts `type: "http"`; a declared
command implies STDIO when type is omitted; a URL without a command implies Streamable HTTP. A malformed service is shown as
blocked while the other services remain reviewable. Malformed saved plugin rows
are quarantined with diagnostics and preserved for repair, not allowed to hide
healthy plugins or their Skills. Invalid catalog entries are skipped with a
count in the marketplace; strict duplicate JSON keys still fail parsing. External
Skills are chosen explicitly by the user (such as with `$`), and do not gain
implicit activation or tool approval from package metadata. A validated script
entry or bundled working directory selects its bounded source directory and
adjacent modules, with applicable parent manifests (for example `package.json`
or `pyproject.toml`). Script resources are limited to 16 MiB per file;
snapshots are limited to 64 MiB and 1,000 files. A limit violation reports the
triggering measurement and limit instead of dropping files. Hidden, dependency and cache trees (such as
`.git` and `node_modules`) are not mounted; links, junctions and path escapes
are rejected in the accepted snapshot. Scripts remain inert until an approved
STDIO launch. A Skill does not require its connector to be configured.

STDIO accepts an absolute installed program or a supported runner (`npx`,
`uvx`, `uv tool run`, `uv run`, `node`, `python` or `python3`). The
host passes runner arguments directly as argv and does not maintain an
allowlist of upstream flags. It rejects shell wrappers, inline code,
arguments that explicitly disable transport verification, and empty or
NUL-bearing arguments. Arguments and working
directories can reference the snapshot via `${CLEW_PLUGIN_ROOT}` or
`${CLAUDE_PLUGIN_ROOT}`. Relative project directories stay within the
registered project. An approved `uv run` in a writable registered project
can use its own environment and lockfile; installed plugin snapshots remain
read-only. On Windows Clew first tries Node with npm's JavaScript CLI,
including layouts near PATH shims, then a native `npx.exe`; batch shims are
looked up but not executed. Unix executable npx version-manager shims (including
Nix, Volta, asdf and mise layouts) do not have to resolve to `npx-cli.js`.
Host ancestor aliases/junctions are accepted; package-owned links and path
escapes still cannot enter the snapshot.

Preview and launch confirmation show declared constant environment values
(such as `LOG_LEVEL`); references such as `"KEY":"${KEY}"` show only the
name, not the host value. Protected launch controls or invalid declarations
are shown as blocked. Approved processes receive the user's absolute PATH
entries, proxy settings and relevant personal configuration/certificate
locations; Clew's protected credentials and unrelated host environment are
not inherited. Windows registry proxies are exposed to children when their
bypass setting can be expressed safely as proxy environment variables.

Installation, preview and catalog refresh never run a program, install
dependencies, or execute hooks. Only after the existing registered-project
STDIO launch confirmation may npm or uv read the user's own configuration,
resolve packages, build, manage Python or execute their normal lifecycle
steps. This is performed by the user's runner, not a dependency installer
owned by Clew. Each installed plugin revision reuses its owned cache under
`runner-cache/`; a warm cache does not guarantee offline operation. Startup
discovery gives approved npm/uv runners up to 75 seconds to bootstrap;
ordinary service discovery and tool-call limits are unchanged. Tool
call approvals remain separate. Reinstall older snapshots when declaration
or resource data was previously omitted.

Remote services require HTTPS Streamable HTTP. Legacy SSE remains blocked.
Ordinary constant request headers (including idempotency keys and page tokens)
are retained. Credential and connection-control headers are blocked per service;
authorization continues through the protected credential input, not package
metadata. JSON diagnostics report the document and line/column; HTTP failures
report the status without source queries or credential values. Authentication requirements
for a supported endpoint are determined during connection. Test Connection only
negotiates and lists tools. On a fresh, explicitly confirmed install, supported HTTP
services admit usable tools from their verified live catalog by default, with
individual opt-outs. Previously saved named selections keep their exact scope.
A package replacement, credential change or portable restore does not grant
tools automatically. Recheck the connection and save a policy to resume access.
The application keeps credentials in the protected local path; for endpoints
that require it, choose the existing OAuth browser flow or provide a token in
the protected credential input. Neither discovery nor tool selection bypasses
per-call approval.
HTTP runtime connections do not change the Shell sandbox network policy. Disable or uninstall applies to the
plugin's own services and Skill mounts, not to matching manual entries.

## Move desired state between devices

**Export desired state** writes a versioned JSON file with installed plugin
identities, enabled settings, closed non-sensitive options and tool browse
policies. GitHub packages preserve their repository, locked commit, digest,
and optional tracked ref. Older exports without the ref can still be imported. Local packages preserve only their content digest, not the source
path. API keys, PATs, OAuth tokens, credential references, file paths and CLI
check receipts do not travel with it.

**Import desired state** uses the same merge plan for preview and confirmation.
The preview lists additions, updates, unchanged entries and conflicts, with
before/after values for service selection, read/write controls, toolsets and
tool policies. It distinguishes requested settings from missing local packages,
credentials, scope evidence and tool approval. Confirm against the same
configuration revision. Import neither removes absent entries nor overwrites
a manual MCP service. An external plugin whose package is not on this device
shows a restore action rather than claiming that no MCP services or Skills
were declared. Imported external tool selections are intent only: a list of
exclusions does not grant discover-all on a receiving machine or widen an
existing local grant without discovery and confirmation. For a local package, select the copied directory with the matching
digest. GitHub recovery uses the saved repository, commit and subdirectory,
and keeps the tracked ref. A damaged managed snapshot can be repaired using
the same verified bytes without resetting existing grants. Importing another digest or commit from the same publisher over an installed
package marks it `needs_review_update`. The local version remains active.
**Check and confirm update** opens the normal pinned package review and native
installation confirmation; leaving it alone keeps the current version. Other
valid entries can be imported independently, while malformed or credential-bearing
entries are reported and skipped. Unknown future JSON fields are ignored and
never exported as new authority. A different publisher or manual MCP ownership
still reports a conflict. Import itself never contacts the network. No account, cloud synchronization or
background updates are required.

## Ownership and storage

The compiled [catalog](../src/plugins.rs) declares the package identities,
capabilities and closed option types. Agent Plugins 1.0.0 manifest, service definition and Skill bytes are packaged under the corresponding built-in
identity in the local application root's `plugins/` directory. External
snapshots use `plugins/external/<id>/<digest>/`. The shared configuration compare-and-swap
commits desired state and managed MCP projection. Long network/login work checks
the target plugin's state and merges into the latest configuration, so unrelated
model/UI settings do not cancel it; target changes still conflict. Read-only
maintenance list/inspect does not require writable settings. Windows transient
file-lock failures retry with bounded backoff; failed rollback retains its
`.repair-*` original. Only per-plugin cleanup can
retire that plugin's package or credential. Manual MCP/Skill writes keep their
existing path; earlier ownerless MCP records read as manual. Plugin and MCP server counts have no fixed quota.
Package size, import byte and tool limits still apply.

Secrets never enter plugin files, options, config, renderer snapshots, or
non-sensitive header options. The native vault owns credential material and
binds it to the exact service/endpoint. The trusted renderer bridge opens the
protected credential input or the existing OAuth handoff, which keeps
authorization URLs/callbacks and tokens out of normal renderer access.
Availability changes don't grant approval, bypass the underlying policy, or
automatically retry a tool.

See the [MCP contract](mcp-client.md#行为规则), the
[Skills contract](skills-local-packages.md#行为规则), and
[future plugin work](../docs/DEFERRED.md#插件体系后续阶段).


### GitHub 工具 Schema 与检查诊断

GitHub 远程 MCP 沿用通用离线 Schema 编译器，不为 GitHub 特判放行，也不要求安装 Node/Go。工具白名单和 readonly/toolsets 请求头不变。连接检查的认证拒绝、网络/代理失败、工具名未匹配、全部 Schema 不兼容分别显示原因；部分已选工具不兼容时保留其他工具并列出排除名称及原因/路径。检查本身只初始化和列目录，不发业务调用。运行期持有相同编译规则，在审批前和发送前校验参数；Skill 和本机 gh 不是远程 MCP 成功的替代证明。Schema 边界与实证范围见 [MCP-002](mcp-client.md#mcp-002-探测目录与调用归同一会话)。
