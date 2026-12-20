# Rune view rewrite: native comparison candidate

**Not a 1:1 acceptance.** The normal launch path is unchanged: the Rune executable locates the installed Clew sidecar next to it, in PATH, or in the local install location. No app configuration changes were made. The Mac comparison uses an isolated profile and a synthetic local repository with the real Clew sidecar/protocol and a loopback model. It does not test private projects, a real provider, or new Windows runtime behavior.

Both clients use their real application windows with light appearance, 1200 × 800 logical viewport, 2× scale (2400 × 1600 PNG), English locale and shared fixture prompts/tool operations. The Electron reference is the shipped renderer CSS/DOM and matching Clew sidecar; it was not patched to make the images match. Native Rune inspection injected input at the application window (not the operating system IME). No mock HTML recreation or edited screenshots served as the comparison baseline.

| Scene | Electron | Rune | Check |
|---|---|---|---|
| Three panes, initial history, Files | [Electron](three-panes-electron.png) | [Rune](three-panes-rune.png) | 208 / 632 / 360 pane allocation including dividers; same repository and file entries. |
| Long reply and code | [Electron](long-electron.png) | [Rune](long-rune.png) | Same 24 headings plus bilingual content and Rust fence. Separate virtual-list regression covers a 525-row transcript. |
| Approval | [Electron](approval-electron.png) | [Rune](approval-rune.png) | Same real tool request and host scope; native once/deny/abort verified against fixture files. |
| Inline editing | [Electron](inline-edit-electron.png) | [Rune](inline-edit-rune.png) | Same user turn and edit state. Native edited prompt is actually resubmitted. |
| Cross-session search | [Electron](session-search-electron.png) | [Rune](session-search-rune.png) | Same query, one result. Modal padding, radius, scrim and search-field focus compared against CSS. |
| Find in active conversation | [Electron](thread-find-electron.png) | [Rune](thread-find-rune.png) | Same code query, one match, native inspector mark. Tests cover ordinary text, bold boundaries, CJK table text, hidden child data and a previously unmounted match. |
| Git Changes | [Electron](changes-electron.png) | [Rune](changes-rune.png) | Same unstaged src/main.rs and unified diff; workspace Files search verified separately. |

## Self-audit

- Presentation is split into theme/tokens, sidebar, conversation and Markdown, composer, approvals, dialogs/search and workspace Files/Changes. The data bridge is unchanged except Windows USERPROFILE discovery. The Electron renderer, TUI, root Cargo files and workspace crate were not changed.
- See [geometry.json](geometry.json) for captured DOM and Rune inspector boxes. The first pass exposed a 21px code block vertical offset and duplicated row spacing. After adjusting the native timeline against runtime CSS boxes, the remaining code box offset is under one logical pixel in the matched scenario. The composer box matches; on the same two-line prompt the user bubble has the same height and right edge but differs in text advance.
- Search, controls and code surfaces have been restyled, but platform rasterization, all hover/focus combinations, and dark-mode pixel parity have not been certified. Screenshots still show header, action and footer differences. The deliberately localized English code-copy label differs from the reference's Chinese text; the reference was not changed.
- Only Files and Changes are product panes. Child records open in a dialog. The branch action uses the same history response's fork cutoff at the message itself. The current bridge does not carry attachments, reasoning effort or Settings; no placeholders were added. Those visible gaps and the remaining presentation differences block a full 1:1 claim.
- Windows cargo check for x86_64-pc-windows-gnu is a cross-target check only. Windows IME, display scaling and physical input against this candidate remain unverified. The previous Windows pass was on an older build.

## Regression

- Rune workspace: 8 UI/bridge unit and headless tests plus 5 workspace integration tests passed; no failures.
- Four normally ignored protocol tests each passed with their own fresh fixture: bilingual history, edit/fork and review; approval once/deny/abort; park and reattach live stream, steer and interrupt; child catalog and history.
- Reproduction scripts: desktop-rune/scripts/electron-parity.mjs, desktop-rune/scripts/serve-loopback-fixture.mjs, desktop-rune/scripts/native-smoke.py. The shared prompts are in parity-fixture.mjs. The branch's older PNGs and timings at the parent path remain historical M1/M2 evidence, not measurements of this rewrite.
- Extra native evidence: [file search](files-search-rune.png), [child history](child-record-rune.png), and [headless tree summary](headless-tree-summary.json). The Electron approval snapshot includes its active-turn summary row and the Rune snapshot does not; the approval card itself and all three decisions were exercised. The center title can still differ when the stored history already flattened a bilingual prompt into a single title.
- The Files/Changes views retain validated file-tree and unified-diff rendering blocks; the new shell and tokens do not yet constitute a full replacement of those two renderers.
