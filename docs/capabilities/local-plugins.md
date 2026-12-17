# Local extensions and plugins

Desktop → Settings → Extensions & Plugins contains Plugins, Skills and MCP
services. Plugin details open in the same full-page settings view. Desktop owns
installation and configuration; enabled plugin Skills and approved MCP tools
are exposed to Desktop and TUI through the same local runtime.

| Built-in package | Service | Default access |
| --- | --- | --- |
| Context7 | Optional API Key; anonymous access when no key is saved | The two named documentation tools only |
| GitHub | Required PAT stored through the protected credential input | Read-only; repositories, issues and pull requests toolsets |
| Notion | Browser OAuth with PKCE; no manually entered key | Read-only Notion tools |
| Google Workspace | Explicit setup for your locally installed official `gwscli` | Search/read Drive files and Gmail threads; independent service switches |

The GitHub toolset picker and read-only switch update a named local tool allowlist
as well as [GitHub's documented optional request headers](https://github.com/github/github-mcp-server/blob/main/docs/remote-server.md#optional-headers). The GitHub CLI status
button explicitly runs the installed CLI's read-only auth check for GitHub.com;
it can contact GitHub under the project's existing network policy. It does not
show, export, or import a CLI token. A PAT's actual permissions still apply. The
[Notion writing toggle limits access to specific documented editing tools](https://developers.notion.com/guides/mcp/tools-faqs), not all server tools or
silent approval. Use Notion's own connection settings to revoke access remotely;
Clew's disconnect ends the saved local authorization. Notion OAuth uses the
platforms supported in [MCP-006](mcp-client.md#mcp-006-http-oauth-显式授权).

- Install enables the packaged Skill independently of setup, authorization expiry,
  and remote connectivity. An installed plugin that still needs a credential
  clearly says so. Confirmed HTTP 401 rejects the exact previously sent credential;
  denied network, missing scopes, and 403 are not represented as expired keys.
- Check Connection negotiates with the currently saved service and reads its
  available tool schemas; it does not execute any tool. The result is temporary,
  separate from intent and credential state. Installing cannot turn networking on.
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
   in your own project, then sign in yourself with the displayed scoped command,
   such as `gwscli auth login drive gmail --bundle=readonly`. Use a current
   [release](https://developers.google.com/workspace/cli/release-notes) that fixes
   Drive read-only commands; don't grant write access to compensate for an old
   CLI. Existing authorizations may be broader, but Clew only forwards the
   built-in read-only commands for the selected services.
3. Choose **Recheck**. This explicitly checks the native binary and cached scopes
   in a network-denied process. It doesn't register, log in, refresh, fetch a file
   or read a message. **Ready** means the local check passed, not that Google APIs
   or your account have been tested. Changing the services requires a fresh check.
   If the local CLI authorization changes outside Clew, the old enrollment stops working until the user explicitly rechecks. Only local file metadata is used to detect the change, not the token or client secret. The Skill can give setup guidance without access to the connector.

The official CLI does not publish a local MCP server mode. Clew's maintained
bridge exposes only Drive `search_files` / `read_file_content` and Gmail
`search_threads` / `get_thread` through the existing MCP approval path; the
catalog doesn't run the CLI, and an approved action runs the original pinned
executable once with a bounded, typed command. Changed executable bytes require
explicit rechecking. There are no local download actions, write/edit/send
actions, generic arguments, or fallback to unrestricted execution. If the
terminal CLI needs to renew a session that project policy prevents it from
updating, complete that step in your terminal and recheck. Clew never stores or
reads out the Google token and never alters the user's installed CLI or OAuth
setup. Windows and Mac use the same two-step safety boundary: explicit local
enrollment, then existing project network and tool permission checks.
The portable package includes the Skill; the application-specific guided
component is not advertised as an independent standard STDIO server.

## Ownership and storage

The compiled [catalog](../../src/plugins.rs) declares the package identities,
capabilities and closed option types. Agent Plugins 1.0.0 manifest, service definition and Skill bytes are packaged under the corresponding built-in
identity in the local application root's `plugins/` directory. The shared
config CAS commits desired state and managed MCP projection together. Manual
MCP/Skill writes keep their existing path; earlier ownerless MCP records read
as manual. The eight manual MCP slots are independent of the built-in catalog.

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
