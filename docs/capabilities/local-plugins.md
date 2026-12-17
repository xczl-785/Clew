# Local extensions and plugins

Desktop → Settings → Extensions & Plugins owns built-in plugin configuration.
The setting has three sections: Plugins, Skills, and MCP services. Plugin
details open in the settings content, not a separate workspace or drawer.
M0+M1 supports only the bundled Context7 package and does not install arbitrary
repositories. No account or Clew-hosted service is required.

## Context7

- Install enables the package. The bundled documentation Skill is available
  independently of the remote MCP server.
- Context7 MCP uses the fixed `https://mcp.context7.com/mcp` endpoint with the
  explicit `resolve-library-id` and `query-docs` allowlist. Without a key it
  connects anonymously. Optionally add an API key through the protected input.
  The existing MCP network permission still applies; installation does not
  turn networking on or extend the permission of unrelated tools.
- Check Connection discovers the currently saved endpoint and its actual tool
  schemas; it does not execute a tool. A check result is temporary and is
  invalidated by a newer settings revision. Saved intent is not proof of
  connectivity.
- Disable unmounts the Skill and server at the existing safe refresh boundaries,
  but retains configuration and the credential. Re-enable restores both
  components where available.
- Uninstall removes the plugin package, its managed MCP row and its protected
  credential, without rewriting a manual server of the same ID. A failed native
  cleanup does not claim full uninstall; the details allow retrying the cleanup.

## Ownership and storage

The compiled catalog admits the packaged Agent Plugins 1.0.0 manifest,
Streamable HTTP definition, and one Skill. Local package contents are stored at
`~/.clew/plugins/context7/`. The existing config revision owns the desired
state and the MCP projection together; existing manual settings and Skills
writes retain their compare-and-swap behavior. Previous MCP rows without an
owner read as `manual`. Plugin rows cannot be edited by manual MCP controls.
Eight manual MCP slots remain; Context7 has its own single managed slot.

No secret appears in the plugin files, config, desktop snapshots, or managed
settings DTOs returned to the renderer. The config can contain an opaque
credential reference only. The system store keeps the native bearer record
bound to this application root and exact MCP destination. A stale or changed
destination cannot send it. Runtime errors and connection diagnostics are not
part of the desired state. The existing session policy, permission checks,
tool schema validation and tool approval paths remain in force.

See the [MCP contract](../contracts/MCP_CONTRACT.md) for protocol limits,
the [Skills contract](../contracts/SKILLS_CONTRACT.md) for refresh semantics,
and [Deferred](../DEFERRED.md#插件体系后续阶段) for M2–M4.
