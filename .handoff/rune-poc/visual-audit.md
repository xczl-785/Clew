# Remaining parity audit

Same Mac, dark English UI, 1200 × 800 points / Retina 2×, real renderer windows.
Both use the exact Clew master sidecar and synthetic OpenAI-compatible fixture.
Compare the original PNGs in this directory; a resize or a pixel hash is not
used as a visual acceptance proxy. Distinct saved thread names/history are not
style differences.

## Within this spike’s implemented scope

| Area | Checked | Outstanding |
| --- | --- | --- |
| Three columns and transcript | Pane boundaries match at 208 and 840 logical points, counting the one-point separators. The same Markdown/Chinese text/code and an actual copy-language header render. | Compared after applying the reference’s title cap, bubble padding/radius, 22-point message line height, completion spacing, and fenced-copy glyph. Native font fallback/antialiasing is not certified pixel-identical; different generated session titles do not compare typographically. |
| Approval card | Real once/deny/abort go to the same approval authority; only once changed the isolated file. The card sits above the input, with the same target, host scope, details control and left-aligned button order. Allow once rect: Rune (258,641,94,32); Electron (258,641,93.969,32). | Interior visual details and other approval variants are not pixel-certified. |
| Search and edit | One-result dialog is (345,268,510,264) in both clients. Sent-message editing is inline: Rune textbox (382.64,90,406.36,54); Electron (382.641,90,406.359,54). A real edit replaces the old saved input after host commit. | Glyph/focus rendering and failure states are not pixel-certified. Unavailable legacy image attachments are not silently stripped. |
| Files / Changes | Disk, tree expansion, actual Git diff and scrollable unwrapped long lines. Real window replay verifies that opening Changes preserves New tab, and hiding/reopening the right rail preserves the selected diff. | Native test finds src/main.rs before opening src; matcher mirrors the reference’s path ranking and scan limits. Git heading, columns, row highlighting and narrow scope collapse were aligned to reference CSS. External editor launch is outside the spike. |
| Child records | Real child was persisted by the sidecar and read back from its catalog. | The native in-conversation card defaults collapsed and opens on demand, but child multi-record variants are not visually certified. |

These are ordinary implementation and verification items, not evidence that
Rune makes exact layout intrinsically impossible. No user tradeoff was made.
Unimplemented surfaces outside the agreed spike (extensions, browser,
terminal, general settings) are not used as evidence of layout regression.

Code fences follow the actual Electron renderer (desktop/src/renderer/rich.tsx): language and copy in a contrasted panel, without additional per-token syntax colors. The separate right-panel Unified Diff retains change colors, as in Electron.

New Rune-only folders without session history now survive restart in the separate Rune presentation store. Covered by the registry round-trip test; the real native picker/relaunch path was not replayed.
