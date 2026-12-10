// Render the real trusted toolbar with synthetic host state. No native window.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const entry = `
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { BrowserControlBar } from "./src/renderer/BrowserPreview";
function Test() {
  const [phase, setPhase] = useState("acting");
  const [background, setBackground] = useState(false);
  return <>
    <button onClick={() => setBackground(true)}>Hide native guest</button>
    {phase && <BrowserControlBar
      status={{connection:"c",scope:"s",tab:"b",stopToken:"host-token",origin:"https://example.test",phase}}
      target="Browser 1"
      background={background}
      handoff={(paused) => { window.qa.push(paused); setPhase(paused ? "paused" : "running"); }}
      stop={() => { window.qa.push("stop"); setPhase(null); }}
    />}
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
});
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL,
});
try {
  const page = await browser.newPage();
  await page.setContent('<div id="root"></div>');
  for (const file of bundled.outputFiles)
    if (file.path.endsWith(".css"))
      await page.addStyleTag({ content: file.text });
  await page.addScriptTag({
    content: bundled.outputFiles.find((f) => f.path.endsWith(".js")).text,
  });
  const handoff = page.getByTestId("browser-control-handoff");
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
  await page.getByTestId("browser-control-stop").click();
  assert.equal(await page.getByTestId("browser-control-bar").count(), 0);
  assert.deepEqual(await page.evaluate(() => window.qa), [true, false, "stop"]);
  console.log(
    "PASS real Desktop toolbar: Take over, Return control and Stop are separate",
  );
} finally {
  await browser.close();
}
