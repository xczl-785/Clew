// Render actual content surfaces with only the foundation and xterm's own CSS.
// Host RPCs are synthetic; native Electron Guest/PTY integration is checked separately.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";

const entry = `
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { BrowserPreview, BrowserTab } from "./src/renderer/BrowserPreview";
import { LocalPagePreview } from "./src/renderer/LocalPagePreview";
import { TerminalPane, TerminalTab } from "./src/renderer/LocalTerminal";
import "./src/renderer/styles/index.css";
window.qa={browser:[], local:[], resized:[], navigate:[]};
window.clew={
  onBrowserPreview:()=>()=>{}, onLocalPage:()=>()=>{},
  browserPreviewPresent:async(id,bounds)=>window.qa.browser.push(bounds),
  browserPreviewNavigate:async(...args)=>window.qa.navigate.push(args),
  localPagePresent:async(project,scope,id,bounds)=>window.qa.local.push(bounds),
  localPageState:async()=>local.state,
  terminalResize:async(id,cols,rows)=>window.qa.resized.push([cols,rows]),
  terminalInput:async()=>{},terminalConsumed:async()=>{},
};
const browser=new BrowserTab("test-browser","test-project",{
  url:"https://example.test",attempted:"https://example.test",loading:false,canBack:false,canForward:false,
});
const local={id:"test-local",project:"test-project",scope:"test-scope",state:{
  content:"ready",title:"Local fixture page",visible:true,omissions:{unavailable:0,unsupported:0,too_large:0},
}};
const terminal=new TerminalTab("test-terminal","fixture shell","test-project");
function App(){
  const [selected,setSelected]=useState("browser");
  return <>
    <button onClick={()=>setSelected("browser")}>Browser panel</button>
    <button onClick={()=>setSelected("local")}>Local panel</button>
    <button onClick={()=>setSelected("terminal")}>Terminal panel</button>
    <div className="right-workspace" style={{width:"100%",maxWidth:520,height:400}}>
      {selected==="browser"&&<BrowserPreview browser={browser} active annotationDelivery={{bind:()=>{},finish:()=>{}}}/>}
      {selected==="local"&&<LocalPagePreview page={local} active onState={()=>{}}/>}
      {selected==="terminal"&&<TerminalPane terminal={terminal} active/>}
    </div>
  </>;
}
createRoot(document.getElementById("root")).render(<App/>);
`;
const result = await build({
  stdin: { contents: entry, resolveDir: process.cwd(), loader: "tsx" },
  write: false,
  bundle: true,
  outdir: process.cwd(),
  jsx: "automatic",
  plugins: [rendererStyles()],
});
const browser = await chromium.launch({
  executablePath: process.env.CLEW_QA_CHROMIUM_HEADLESS_SHELL,
  headless: true,
});
try {
  const page = await browser.newPage({ viewport: { width: 600, height: 520 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.setContent(
    '<style>*{box-sizing:border-box} body {margin:0;font-family:sans-serif}</style><div id="root"></div>',
  );
  for (const file of result.outputFiles)
    if (file.path.endsWith(".css"))
      await page.addStyleTag({ content: file.text });
  await page.addScriptTag({
    content: result.outputFiles.find((f) => f.path.endsWith(".js")).text,
  });
  const matchBounds = async (key, testId) => {
    await page.waitForFunction(
      ([key, testId]) => {
        const node = document.querySelector('[data-testid="' + testId + '"]');
        const reported = window.qa[key].at(-1);
        if (!node || !reported) return false;
        const rect = node.getBoundingClientRect();
        return (
          rect.height > 300 &&
          rect.width > 300 &&
          ["x", "y", "width", "height"].every(
            (prop) => Math.abs(rect[prop] - reported[prop]) < 1,
          )
        );
      },
      [key, testId],
    );
  };
  await matchBounds("browser", "browser-preview-viewport");
  const toolbarBorder = await page
    .locator(".browser-preview-tools")
    .evaluate((node) => {
      const css = getComputedStyle(node);
      return [
        css.borderTopWidth,
        css.borderRightWidth,
        css.borderBottomWidth,
        css.borderLeftWidth,
      ];
    });
  assert.deepEqual(
    toolbarBorder,
    ["0px", "0px", "1px", "0px"],
    "toolbar uses only its intended divider",
  );
  const label = page.locator(".browser-ask-clew span");
  assert(await label.isVisible());
  await page.setViewportSize({ width: 390, height: 520 });
  await label.waitFor({ state: "hidden" });
  await matchBounds("browser", "browser-preview-viewport");
  const input = page.getByTestId("browser-preview-address");
  await input.fill("http://localhost:9999");
  await input.press("Enter");
  assert.deepEqual(await page.evaluate(() => window.qa.navigate.at(-1)), [
    "test-browser",
    "address",
    "http://localhost:9999",
  ]);
  await page.getByText("Local panel").click();
  await matchBounds("local", "local-page-viewport");
  assert.equal(await page.evaluate(() => window.qa.browser.at(-1)), null);
  assert.equal(
    await page.locator(".local-page-label bdi").innerText(),
    "Local fixture page",
  );
  await page.getByText("Terminal panel").click();
  const screen = page.getByTestId("terminal-screen");
  await screen.locator(".xterm").waitFor();
  await page.waitForFunction(() => window.qa.resized.length > 0);
  const geometry = await screen.evaluate((host) => {
    const box = host.querySelector(".local-terminal-emulator");
    const xterm = host.querySelector(".xterm");
    const viewport = host.querySelector(".xterm-viewport");
    const colors = getComputedStyle(host);
    return {
      hostWidth: host.clientWidth,
      hostHeight: host.clientHeight,
      boxWidth: box.clientWidth,
      boxHeight: box.clientHeight,
      xtermWidth: xterm.clientWidth,
      xtermHeight: xterm.clientHeight,
      consistentTheme:
        getComputedStyle(viewport).backgroundColor === colors.backgroundColor,
    };
  });
  assert(geometry.hostWidth >= 380 && geometry.hostHeight > 300);
  assert.equal(geometry.boxWidth, geometry.hostWidth - 16);
  assert.equal(geometry.boxHeight, geometry.hostHeight - 12);
  assert.equal(geometry.xtermWidth, geometry.boxWidth);
  assert.equal(geometry.xtermHeight, geometry.boxHeight);
  assert(geometry.consistentTheme, JSON.stringify(geometry));
  assert.equal(await page.evaluate(() => window.qa.local.at(-1)), null);
  const before = await page.evaluate(() => window.qa.resized.at(-1));
  await page.setViewportSize({ width: 600, height: 520 });
  await page.waitForFunction(
    (before) => window.qa.resized.at(-1)[0] > before,
    before[0],
  );
  assert.deepEqual(errors, []);
  console.log(
    "PASS real preview content surfaces: browser and local viewport IPC mirrors DOM, annotation label collapses, address navigation unchanged, terminal xterm fills host, theme and resize cells match",
  );
} finally {
  await browser.close();
}
