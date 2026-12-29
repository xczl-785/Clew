// Render the real trusted toolbar with synthetic host state. No native window.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";

const entry = `
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { BrowserControlBar } from "./src/renderer/BrowserPreview";
import "./src/renderer/styles/index.css";
function Test() {
  const [phase, setPhase] = useState("acting");
  const [placement, setPlacement] = useState("preview");
  const background = placement !== "preview";
  return <>
    <button onClick={() => setPlacement("thread")}>Hide native guest</button>
    <button onClick={() => setPlacement("nav")}>Show navigation</button>
    <button onClick={() => setPlacement("workspace")}>Show background in workspace</button>
    <div data-testid="carrier-parent" className={placement === "preview" ? "browser-preview" : placement === "thread" ? "thread-actions" : placement === "nav" ? "nav-workbench" : "right-workspace"}
      style={{width: placement === "nav" ? 208 : placement === "thread" ? 640 : 360}}>
    {phase && <BrowserControlBar
      status={{connection:"c",scope:"s",tab:"b",stopToken:"host-token",origin:"https://example.test",phase}}
      target="Browser 1"
      background={background}
      handoff={(paused) => { window.qa.push(paused); setPhase(paused ? "paused" : "running"); }}
      stop={() => { window.qa.push("stop"); setPhase(null); }}
    />}
    </div>
  </>;
}
window.qa = [];
createRoot(document.getElementById("root")).render(<Test />);
`;
const bundled = await build({
  stdin: { contents: entry, resolveDir: process.cwd(), loader: "tsx" },
  write: false,
  bundle: true,
  outdir: process.cwd(),
  jsx: "automatic",
  plugins: [rendererStyles()],
});
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL,
});
try {
  const page = await browser.newPage({ viewport: { width: 680, height: 800 } });
  await page.setContent(
    '<style>*{box-sizing:border-box}body{margin:0;font-family:sans-serif}</style><div id="root"></div>',
  );
  for (const file of bundled.outputFiles)
    if (file.path.endsWith(".css"))
      await page.addStyleTag({ content: file.text });
  await page.addScriptTag({
    content: bundled.outputFiles.find((f) => f.path.endsWith(".js")).text,
  });
  const handoff = page.getByTestId("browser-control-handoff");
  const checkCarrier = async (placement, maxWidth) => {
    const facts = await page
      .getByTestId("browser-control-bar")
      .evaluate((bar) => {
        const r = bar.getBoundingClientRect();
        const parent = bar.parentElement.getBoundingClientRect();
        const state = bar.querySelector('[role="status"]');
        const identity = bar.querySelector("bdi");
        const target = identity.firstElementChild.getBoundingClientRect();
        const bounds = identity.getBoundingClientRect();
        const stop = bar.querySelector('[data-testid="browser-control-stop"]');
        const sr = stop.getBoundingClientRect();
        return {
          placement: bar.dataset.placement,
          display: getComputedStyle(bar).display,
          width: r.width,
          insideParent: r.left >= parent.left && r.right <= parent.right + 1,
          stateClipped: state.scrollWidth > state.clientWidth + 1,
          targetClipped: target.right > bounds.right + 1,
          stopReachable: stop.contains(
            document.elementFromPoint(
              sr.x + sr.width / 2,
              sr.y + sr.height / 2,
            ),
          ),
        };
      });
    assert.equal(
      facts.placement,
      placement === "preview" ? "preview" : "background",
    );
    assert.equal(facts.display, placement === "nav" ? "grid" : "flex");
    assert(
      facts.width >= 150 && facts.width <= maxWidth + 1,
      JSON.stringify(facts),
    );
    assert(
      facts.insideParent &&
        !facts.stateClipped &&
        !facts.targetClipped &&
        facts.stopReachable,
      JSON.stringify(facts),
    );
  };
  await checkCarrier("preview", 360);
  await handoff.click();
  assert.equal(await handoff.getAttribute("aria-pressed"), "true");
  assert.match(
    await page.getByRole("status").innerText(),
    /你正在操作|in control/,
  );
  await handoff.click();
  assert.equal(await handoff.getAttribute("aria-pressed"), "false");
  await page.getByText("Hide native guest").click();
  assert.equal(await handoff.count(), 0);
  await checkCarrier("thread", 218);
  await page.getByText("Show navigation").click();
  await checkCarrier("nav", 192);
  await page.getByText("Show background in workspace").click();
  await checkCarrier("workspace", 290);
  await page.getByTestId("browser-control-stop").click();
  assert.equal(await page.getByTestId("browser-control-bar").count(), 0);
  assert.deepEqual(await page.evaluate(() => window.qa), [true, false, "stop"]);
  console.log(
    "PASS real Desktop toolbar: Take over, Return control and Stop are separate; preview/header/sidebar/workspace carrier geometry uses only foundation CSS",
  );
} finally {
  await browser.close();
}
