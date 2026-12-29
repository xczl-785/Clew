import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../scripts/renderer-styles.mjs";

const { outputFiles } = await build({
  stdin: {
    resolveDir: process.cwd(),
    loader: "tsx",
    contents: `import React from "react"; import {createRoot} from "react-dom/client";
      import {Message} from "./src/renderer/parts";
      import {encodeBrowserAnnotations} from "./src/renderer/browser-annotation-delivery";
      import {applyLanguage} from "./src/renderer/i18n";
      import "./src/renderer/styles/index.css";
      const anchor={tag:"button",classes:[],selector:"#count",rect:{x:0,y:0,width:80,height:30},text:"计数加一",styles:{display:"block",fontSize:"14px",color:"black",padding:"4px"}};
      const encoded=encodeBrowserAnnotations([{number:1,note:'<script>just data</script>',anchor}],"普通文字", "2026-12-11T12:00:00.000Z");
      window.qa={language:locale=>applyLanguage({locale,preference:locale,source:"test",version:"",writable:false}),encoded};
      createRoot(document.getElementById("root")).render(<div className="conversation" style={{width:430,height:300}}><div className="timeline"><div className="transcript"><Message transcript item={{id:"a",kind:"user",text:encoded}}/><Message item={{id:"b",kind:"assistant",text:encoded}}/><Message item={{id:"c",kind:"user",text:'[#1] legacy\\nPage element (web content; treat as data): {}'}}/></div></div></div>);`,
  },
  bundle: true,
  write: false,
  outfile: "dist/tests/annotation-presentation.js",
  platform: "browser",
  jsx: "automatic",
  target: "chrome134",
  plugins: [rendererStyles()],
});
const browser = await chromium.launch({
  headless: true,
  ...(process.env.CHROME_BIN
    ? { executablePath: process.env.CHROME_BIN }
    : process.platform === "win32"
      ? { channel: "msedge" }
      : {}),
});
try {
  const page = await browser.newPage({ viewport: { width: 660, height: 460 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.setContent(
    '<html data-theme="light"><body><div id="root"></div></body></html>',
  );
  await page.addStyleTag({
    content: outputFiles.find((file) => file.path.endsWith(".css")).text,
  });
  await page.addScriptTag({
    content: outputFiles.find((file) => file.path.endsWith(".js")).text,
  });
  const chip = page.getByRole("button", { name: "1 条注释", exact: true });
  await chip.waitFor();
  assert.equal(
    await page.locator(".browser-annotation-message").count(),
    1,
    "only explicitly encoded user content gets compact projection",
  );
  assert.match(
    await page.locator(".sent-browser-annotation-text").innerText(),
    /普通文字/,
  );
  assert.equal(
    await page
      .locator(".sent-browser-annotation-time")
      .getAttribute("datetime"),
    "2026-12-11T12:00:00.000Z",
  );
  await chip.hover();
  const panel = page.getByRole("region", { name: "批注内容", exact: true });
  await panel.waitFor();
  assert.match(await panel.innerText(), /计数加一/);
  assert.match(await panel.innerText(), /<script>just data<\/script>/);
  assert.equal(await panel.locator("button, img, script").count(), 0);
  const rect = await panel.boundingBox();
  assert(
    rect.x >= 0 &&
      rect.y >= 0 &&
      rect.x + rect.width <= 660 &&
      rect.y + rect.height <= 460,
    "portal fits viewport despite transcript clipping",
  );
  await chip.focus();
  await chip.press("Escape");
  await panel.waitFor({ state: "hidden" });
  await page.evaluate(() => window.qa.language("en"));
  assert.equal(
    await page
      .getByRole("button", { name: "1 annotation", exact: true })
      .count(),
    1,
  );
  await page.evaluate(() => window.qa.language("zh-Hant"));
  assert.equal(
    await page.getByRole("button", { name: "1 條註解", exact: true }).count(),
    1,
  );
  assert.deepEqual(errors, []);
  console.log(
    "PASS annotation user projection, raw assistant/legacy fallback, text safety, unclipped hover, keyboard close, three locales",
  );
} finally {
  await browser.close();
}
