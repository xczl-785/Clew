# MCP schema replay

`github-tools.json` contains 23 read-only tool definitions from the MIT-licensed
[GitHub MCP Server](https://github.com/github/github-mcp-server/tree/f93e28a5369e3519df8a5edbad0cb7e1df10a76b)
at revision `f93e28a5369e3519df8a5edbad0cb7e1df10a76b`.
Source: `pkg/github/__toolsnaps__/*.snap`. The tool name selects its named snapshot.
Input schemas, descriptions and annotations are unchanged; icons and output schemas
are not part of this input-schema regression. See `github-tools-LICENSE`.

The first 12 entries are Clew's default selected GitHub tools. The remaining 11
cover adjacent read-only schemas. This is public-source evidence, **not** a capture
of LC's authenticated hosted-service response. At baseline 309b2da9 the test
rejected 19/22 definitions (all first 11); LC reported 22/22 for the hosted catalog.
Do not conflate these two catalog versions. `github-schema-baseline.json` lists
the old unsupported-keyword paths, most notably standard numeric bounds and
`x-mcp-header` annotations.

The Rust test replays the unchanged catalog through the real MCP HTTP discovery
transport, checks probe and runtime selection, validates good/bad arguments, and
performs **local fixture** calls to `get_me` and `list_branches`. Neither that nor schema compilation
proves authenticated GitHub connectivity or a real provider/model turn.
