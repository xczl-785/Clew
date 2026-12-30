# Protocol and behavior references

## Filesystem observation

Skills monitoring uses `notify` 8.2.1 through Cargo, licensed under CC0-1.0.
The original [license](licenses/notify/LICENSE-CC0) and
[source record](licenses/notify/SOURCE.json) are retained and installed with the application.
The application owns discovery invalidation and state acceptance; no Codex,
OpenCode or DeepSeek Harness source or runtime is incorporated for monitoring.

## Public web retrieval

The optional application web tools use the official `rmcp` 3.8.0 client and
`sse-stream` 0.2.6 through Cargo. No Codex/OpenCode/DeepSeek Harness runtime or
source dependency is introduced. The SDK remains responsible for MCP protocol
handling; CBA owns permission checks, bounded HTTP response admission and its
Session-only document cache.

The original [rmcp license](licenses/rmcp/LICENSE) records the MIT to Apache-2.0
transition, including retained MIT contributions. The original sse-stream
[MIT](licenses/sse-stream/LICENSE-MIT) and
[Apache-2.0](licenses/sse-stream/LICENSE-APACHE) licenses are retained.
The Parallel hosted service is an external service, not bundled software; its
terms and availability are separate from these library licenses.

## Google Cloud Application Default Credentials

Vertex AI authentication uses the official Apache-2.0 `google-cloud-auth`
1.19.0, vendored from the exact published package with a local HTTP transport
injection patch and 1.20.0 redirect/metadata backports. See
[upstream provenance and modified files](third_party/google-cloud-auth/UPSTREAM.md).
The dependency closure's original license texts and
attribution are in [LICENSES](licenses/google-cloud-auth/LICENSES.txt);
the pinned package checksums and license sources are in
[SOURCES](licenses/google-cloud-auth/SOURCES.json). Clew owns its Gemini
request, replay and credential lifetime; it does not embed the Google Cloud
CLI or the Vertex AI client library.

## User image attachment preparation

The Rust sidecar uses `image` 0.25.10 with only its JPEG codec enabled,
and the existing `png` crate for PNG. Attribution for newly resolved
codec dependencies is in [LICENSES](licenses/user-images/LICENSES.txt)
and [SOURCES](licenses/user-images/SOURCES.json); [PNG licenses](licenses/png)
are unchanged. The decoder and CBA attachment policy are not copied
from the Codex or OpenCode applications.

## OpenAI Codex paste-burst detection

`src/tui/paste_burst.rs` is adapted from OpenAI Codex,
`codex-rs/tui/src/bottom_pane/paste_burst.rs` at commit
`59cd242d5ea7464c8450b9f50a802ffdba0a7407`.
Copyright 2025 OpenAI. Licensed under Apache-2.0.
The original [license](licenses/codex/LICENSE) and [notice](licenses/codex/NOTICE)
are retained. Local changes and integration ownership are described in the source
header and the paste-burst delivery record. This reuse does not add a Codex
workspace or runtime dependency.

## Crossterm Windows paste transport

The Cargo dependency patch for `crossterm` uses the MIT-licensed upstream Windows
VT input work in [PR #1030](https://github.com/crossterm-rs/crossterm/pull/1030),
pinned to `eitsupi/crossterm` commit `94ed7154e35d24a2f643c61760e1eb05b8ca9e63`.
The dependency retains its own LICENSE. No parser implementation is copied into
CBA. Replace the patch with an upstream release after equivalent Windows paste,
keyboard, mouse, and console-mode restoration checks pass.

## Protocol references

The SIWC investigation and independent equivalence experiment reference
`badlogic/pi-mono` at commit `7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6`,
especially `packages/ai/src/api/openai-responses.ts` and
`packages/ai/src/api/openai-responses-shared.ts`.

Production `src/model/siwc.rs` and `src/model/responses.rs` use the Rust library
in `crates/responses-protocol`. Its Session retains raw provider facts in one
stream state under explicit Native/ResponsesOff profiles and does not execute
Pi's convenience projection. The original Pi-compatible Rust port is retained
only in the independent `.scratch/siwc-port-lab` experiment, with no production
source or build dependency. Historical source hashes and production adaptations
are recorded in the library's SOURCE.json and README. The Pi MIT notice remains
in its LICENSES directory. CodebaseAgent retains its own authentication,
transport, tool execution and history policy. It does not run Pi's application
or embed OpenAI DevKit. The production crate contains no partial-JSON parser;
the experiment retains its own source and license records.

Upstream license notice:

MIT License

Copyright (c) 2025 Mario Zechner

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Offline model capability facts

The bundled multi-provider model reference uses MIT-licensed
[models.dev data](third_party/models-dev/README.md). The snapshot checksum and
pinned image-input source are recorded in the packaged provenance. The original
[LICENSE](third_party/models-dev/LICENSE) and provenance are installed with
the CLI/desktop sidecar; the desktop notices also include the MIT text.
No runtime catalog service or OpenCode implementation is bundled.
