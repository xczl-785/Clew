# Local extensions and plugins

Desktop → Settings → Extensions & Plugins contains Plugins, Skills and MCP
services. Plugin details open in the same full-page settings view. Desktop owns
installation and configuration; enabled plugin Skills and approved MCP tools
are exposed to Desktop and TUI through the same local runtime.

The All view keeps the four built-ins in their catalog positions in a borderless
2×2 grid. Install/uninstall changes only the trailing add/menu action; installed
external packages appear in a separate two-column section below. The Installed
filter combines both sources. Enabled/healthy rows show no extra status badge;
setup, authorization, disabled and error states retain a short hint. Search and
the Manage menu stay available in either filter.

| Built-in package | Service | Default access |
| --- | --- | --- |
| Context7 | Optional API Key; anonymous access when no key is saved | The two named documentation tools only |
| GitHub | GitHub App device login | Read-only; repositories, issues and pull requests toolsets |
| Notion | Browser OAuth with PKCE; no manually entered key | Read-only Notion tools |
| Google Workspace | Explicit setup for your locally installed official `gwscli` | Search/read Drive files and Gmail threads; optional writes are off by default and controlled per service |

## GitHub device login

On Windows and macOS, builds configured with a GitHub App offer device login
for the built-in plugin. Note the short code in the native dialog and enter it
only at [GitHub device verification](https://github.com/login/device).
A completed login replaces the previous credential only if the settings revision
still matches. Cancelling before authorization leaves the old credential intact.
Clew keeps the token pair in protected storage and refreshes it on demand.
An interrupted rotation can require signing in again. Disconnect clears the local
credential. Manage remote access in GitHub's application settings.

Local and release builds use [Clew by xczl-785](https://github.com/apps/clew-by-xczl-785/installations/new)
by default. Install it on your account and select the repositories you want to use.

Distributors using their own identity can [register a GitHub App](https://github.com/settings/apps/new)
with Device Flow enabled, expiring user tokens and no webhook. For existing tool
groups, start with Contents read and Issues and Pull requests read/write.
Install the app on the selected repositories. Use only the public Client ID,
never an app secret or private key. Override the [Cargo default](../../.cargo/config.toml)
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
  clearly says so. Confirmed HTTP 401 rejects the exact previously sent credential;
  connection failures, missing scopes, and 403 are not represented as expired keys.
- Check Connection negotiates with the currently saved service and reads its
  available tool schemas; it does not execute any tool. The result is temporary,
  separate from intent and credential state. HTTP connection checks and explicit
  OAuth authorization are user-level actions, independent of project registration.
  GitHub requires a saved credential before a connection check. The Shell sandbox's `permissions.network` remains deny by default;
  installing, checking, or using a plugin does not change that command policy.
- Disable unmounts the Skill and the service at their existing safe refresh
  boundaries; retained options and credentials are available when re-enabled.
  Removing write options denies stale tools from earlier runtime catalogs.
- Uninstall removes the plugin's managed row, package and protected credentials.
  A failed cleanup is shown against only that plugin and can be retried. A manual
  server with the same ID is not overwritten or removed.

## Google Workspace guided setup

1. Install the official native [Google Workspace CLI](https://developers.google.com/workspace/guides/workspace-cli#manual-install)
   yourself. Clew checks PATH and the documented local install locations. It does
   not launch generic scripts or npm download shims; the community `gws` program
   is a different product.
2. Follow Google's [credential setup](https://developers.google.com/workspace/guides/workspace-cli#personal-mode)
   in your own project. Run the displayed command for just the selected services:
   `gwscli auth login drive`, `gwscli auth login gmail`, or
   `gwscli auth login drive gmail`. This authorizes the selected services at the
   CLI level; it does not turn on writing in Clew. Use a current
   [Google CLI release](https://developers.google.com/workspace/cli/release-notes).
3. Choose **Recheck**. The local check reads the CLI's readiness and declared
   scopes in an isolated, network-denied sandbox without a registered project,
   without logging in or reading Google
   documents or messages. **Ready** means a local check passed, not that your
   Google account or APIs have been tested. Changing the selected services or
   replacing the CLI binary or authorization files requires a fresh check.
   The Skill can give setup guidance without access to the connector.

Drive and Gmail initially expose only their read tools. Each service has its
own write switch. An existing read-only CLI login continues to work for reads.
If a current check already proved usable write scopes, enabling a service's
write switch makes those tools available without rerunning terminal login.
An older check may need **Recheck** to establish scope evidence. If the
selected service lacks write scopes, the app shows that reads are ready and
which write access is still awaiting authorization. The service control offers
the exact login command, then a local recheck. The companion Skill remains
read-focused; access to write tools comes from the relevant toggle, scopes and
session policy, not from invoking the Skill. Claimed authorization
is still subject to Google and organization policy.

| Service | Read tools | Opt-in write tools |
| --- | --- | --- |
| Drive | `search_files`, `read_file_content` | `create_file`, `upload_file` |
| Gmail | `search_threads`, `get_thread` | `create_draft`, `send_message`, `reply` |

Writes use Clew's existing **Ask / Auto / Full Access** rules, not a separate
Google approval mechanism. Sending and replying are marked as external,
irreversible actions; the other writes are not represented as read-only.
Turning the service's write switch off withdraws those tools from the live
allowlist. This connector does not offer forwarding, destructive Drive
operations or changing sharing permissions. Upload accepts one verified
project-readable file (up to 4 MiB) and passes only that approved file to the
fixed CLI command. The ready connector can reach Google independently of the
Shell sandbox's network setting. Its typed commands remain in the host
filesystem sandbox; the separate version/auth status check stays offline.

The official CLI has no published local MCP server mode. The bridge uses
bounded, typed commands rather than arbitrary flags or a fallback to an
unrestricted shell. Clew neither reads nor copies the Google token or changes
local OAuth setup; if the CLI needs a terminal refresh that the restricted tool
cannot perform, complete it directly and choose **Recheck**. Clew approval
does not replace any safeguards of the Google service. If Google asks a
separate interactive verification for a sensitive action, Clew reports that
requirement and does not consent or retry on the user's behalf.

The portable package includes the Skill; the application-specific guided
component is not advertised as an independent standard STDIO server.

## Proxies and connection diagnostics

Remote HTTP plugin checks and GitHub package downloads use the same proxy
selection as model requests: process `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`
with `NO_PROXY`, or the supported OS proxy settings (including Windows manual
proxy and its bypass list). Windows bare `host:port` values use `http://`;
`socks=` supplies a SOCKS5 remote-DNS fallback when no HTTP/HTTPS route is
set. Explicit process variables take precedence. A process has to inherit environment settings;
starting Desktop independently of a terminal does not inherit that terminal's
variables. This is separate from the current project's network permission.

Manual HTTP/Bearer MCP now uses this shared selection too. Loopback hosts
(`localhost`, 127/8 and `::1`) always remain direct, even with an all-proxy
route; the numeric OAuth callback also stays local. Proxy authentication stays
in memory and a failed proxy does not silently retry direct.
Package and catalog origin requests remain HTTPS-only, do not follow redirects
and do not retry automatically. For built-in and external HTTP MCP and the OAuth
endpoints (including the browser authorization URL), Clew validates HTTPS URLs
and rejects local and reserved targets in the URL itself. If a user-configured HTTP, HTTPS, SOCKS5 or SOCKS5H route
matches, it forwards the original host over that route without a local DNS
lookup. **The selected proxy owns public hostname resolution and egress
routing.** Choose a proxy whose DNS and routing policy you trust; Clew still
validates the origin's TLS identity. Plugin packages and provider metadata
cannot supply proxy settings.

If no route matches (including `NO_PROXY`), Clew checks all direct DNS
answers and still rejects private, link-local and Fake-IP answers. A failed
proxy does not fall back to direct. Authorization-page admission uses the same
route policy, without an origin allowlist. The OS browser then opens that URL
using its own network settings: Clew does not configure those settings or
promise that the browser shares its proxy. Manual HTTP/Bearer MCP also forwards
SOCKS5 hostnames to the proxy while preserving its existing local HTTP support.

Connection feedback distinguishes DNS, direct public-address validation, proxy
failure, timeout and credential failure where known. It never displays proxy
credentials or raw network errors.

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
a new commit alone does not prove different package content. The existing
manual replacement confirmation, service re-review, and next-session effect
remain unchanged. There is no automatic package replacement, clone hook,
dependency installation command, or registry-driven trust.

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
not supported; existing public HTTPS/SSRF checks still apply.
Add and Refresh are explicit reads; an unavailable origin leaves
the previous snapshot intact. Search and Remove are local; removing a
marketplace does not uninstall its plugins. Selecting an entry opens the
normal package review and native confirmation and does not establish tool
or launch approval. Application startup, config reads and history remain
offline.

Clew accepts the supported subset of the
[Agent Plugins 1.0.0 format](https://github.com/agentplugins/agent-plugins-spec/blob/main/spec/1.0.0.md):
a manifest, optional `mcp.json`, and optional Skill directories. External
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
looked up but not executed.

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

Remote services require public HTTPS Streamable HTTP. Legacy SSE and
unsupported custom headers remain blocked. Authentication requirements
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
digest; for a GitHub package, restore the locked commit explicitly. Import
itself never contacts the network. No account, cloud synchronization or
background updates are required.

## Ownership and storage

The compiled [catalog](../../src/plugins.rs) declares the package identities,
capabilities and closed option types. Agent Plugins 1.0.0 manifest, service definition and Skill bytes are packaged under the corresponding built-in
identity in the local application root's `plugins/` directory. External
snapshots use `plugins/external/<id>/<digest>/`. The shared configuration compare-and-swap
commits desired state and managed MCP projection; only per-plugin cleanup can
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

See the [MCP contract](../contracts/MCP_CONTRACT.md), the
[Skills contract](../contracts/SKILLS_CONTRACT.md), and
[future plugin work](../DEFERRED.md#插件体系后续阶段).


### GitHub 工具 Schema 与检查诊断

GitHub 远程 MCP 沿用通用离线 Schema 编译器，不为 GitHub 特判放行，也不要求安装 Node/Go。工具白名单和 readonly/toolsets 请求头不变。连接检查的认证拒绝、网络/代理失败、工具名未匹配、全部 Schema 不兼容分别显示原因；部分已选工具不兼容时保留其他工具并列出排除名称及原因/路径。检查本身只初始化和列目录，不发业务调用。运行期持有相同编译规则，在审批前和发送前校验参数；Skill 和本机 gh 不是远程 MCP 成功的替代证明。Schema 边界与实证范围见 [MCP-002](mcp-client.md#mcp-002-探测目录与调用归同一接入)。
