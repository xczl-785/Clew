// Isolated actual-component browser check. No legacy business CSS, user profile,
// model calls, real history or sidecar. Set CLEW_QA_TMPDIR and browser explicitly.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { createServer } from "node:http";
import { mkdir, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";
const desktop = fileURLToPath(new URL("../../", import.meta.url));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR || ""));
assert(process.env.CLEW_QA_BROWSER_EXECUTABLE);
const work = path.join(
  process.env.CLEW_QA_TMPDIR,
  "workspace-surfaces-ui-build",
);
await mkdir(work, { recursive: true });
const fixture = `
import React,{useState,useRef} from 'react';
import {createRoot} from 'react-dom/client';
import {WorkspaceTree,WorkspaceFileView,WorkspaceExternalFileView,readSourceLineStatus} from './src/renderer/WorkspaceFiles';
import {ReviewPane} from './src/renderer/review';
import {Button} from './src/renderer/ui';
import './src/renderer/styles/index.css';
const project={id:'p',path:'/fixture',name:'项目夹具'};
const position={};
const snapshot={name:'外部只读.txt',preview:{kind:'text',text:'外部快照不可改',size:20}};
function App(){
 const [mode,setMode]=useState('tree'),[path,setPath]=useState('README.md'),[expanded,setExpanded]=useState([]),[wideTree,setWideTree]=useState(false),[jump,setJump]=useState(undefined);
 const openFile=path=>{setPath(path);setMode('file');setJump(undefined)};
 const props={project,expanded,toggleFolder:p=>setExpanded(old=>old.includes(p)?old.filter(x=>x!==p):[...old,p]),openFile};
 const jumpTo=line=>{setPath('notes/源码.md');setMode('file');setJump({line,request:line})};
 window.statusFor=readSourceLineStatus;
 return <main style={{height:"100vh"}} className="box-border flex h-screen min-h-0 flex-col bg-workbench-review font-sans text-workbench-text">
 <div className="flex flex-wrap gap-1 p-2"><Button onClick={()=>{setMode('tree');setJump(undefined)}}>目录</Button><Button onClick={()=>openFile('README.md')}>文档</Button><Button onClick={()=>jumpTo(129)}>跳转129</Button><Button onClick={()=>jumpTo(142)}>跳转空行</Button><Button onClick={()=>jumpTo(182)}>无效行</Button><Button onClick={()=>setMode('snapshot')}>外部快照</Button><Button onClick={()=>setMode('review')}>审阅</Button></div>
 <section data-testid="right-workspace" open={true} className="flex min-h-0 min-w-0 flex-1 overflow-hidden" style={{width:'min(100%,900px)'}}>
 {mode==='tree'&&<WorkspaceTree {...props}/>}
 {mode==='file'&&<WorkspaceFileView key={path} {...props} path={path} active wideTree={wideTree} toggleWideTree={()=>setWideTree(v=>!v)} jump={jump}/>}
 {mode==='snapshot'&&<WorkspaceExternalFileView active snapshot={snapshot} onContent={()=>{}}/>}
 {mode==='review'&&<ReviewPane project={project} active position={position} onNote={note=>{window.notes.push(note);return window.acceptNote}}/>}
 </section>
 </main>
}
createRoot(document.getElementById('root')).render(<App/>);
`;
await build({
  absWorkingDir: desktop,
  stdin: { contents: fixture, resolveDir: desktop, loader: "tsx" },
  bundle: true,
  format: "iife",
  platform: "browser",
  jsx: "automatic",
  outfile: path.join(work, "app.js"),
  plugins: [
    {
      name: "no-legacy-css",
      setup(b) {
        b.onLoad({ filter: /\.css$/ }, (args) =>
          args.path.includes("/src/renderer/") &&
          !args.path.includes("/src/renderer/styles/")
            ? { contents: "", loader: "css" }
            : undefined,
        );
      },
    },
    rendererStyles(),
  ],
});
const server = createServer(async (req, res) => {
  try {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      res.end(
        '<!doctype html><html data-theme="light"><head><meta charset="utf-8"><link rel="stylesheet" href="/app.css"></head><body style="margin:0"><div id="root"></div><script src="/app.js"></script></body></html>',
      );
    } else {
      res.setHeader(
        "Content-Type",
        req.url.endsWith(".css") ? "text/css" : "text/javascript",
      );
      res.end(await readFile(path.join(work, req.url.slice(1))));
    }
  } catch {
    res.statusCode = 404;
    res.end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CLEW_QA_BROWSER_EXECUTABLE,
});
const checks = [];
try {
  const page = await browser.newPage({
    viewport: { width: 1000, height: 800 },
  });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.addInitScript(() => {
    window.events = [];
    window.notes = [];
    window.acceptNote = false;
    const item = (path, kind = "file") => ({ path, kind });
    const md =
      "# Local handbook\n\n[Local note](notes/a.txt)\n\n[External](https://example.invalid/)\n";
    const long =
      Array.from({ length: 180 }, (_, i) =>
        i === 141 ? "" : `# 源码第 ${i + 1} 行`,
      ).join("\r\n") + "\r\n";
    const entry = (kind, text) => ({ kind, text, size: text.length });
    window.clew = {
      workspaceFilesList: async (_p, dir) => ({
        items:
          dir === "notes"
            ? [item("notes/a.txt"), item("notes/源码.md")]
            : dir === "empty"
              ? []
              : [
                  item("notes", "directory"),
                  item("empty", "directory"),
                  item("README.md"),
                  item("report.pdf"),
                  item("missing.txt"),
                ],
        limited: false,
      }),
      workspaceFilesSearch: async (_p, query) => ({
        items: query === "nota" ? [] : [item("README.md"), item("notes/a.txt")],
        limited: false,
      }),
      workspaceFilesPreview: async (_p, path) => {
        window.events.push("preview:" + path);
        if (path === "missing.txt") throw Error("workspace_files_missing");
        if (path === "report.pdf") return { kind: "unsupported", size: 30 };
        if (path === "README.md") return entry("markdown", md);
        if (path === "notes/源码.md") return entry("markdown", long);
        return entry("text", "只读文本");
      },
      workspaceFilesReveal: async (_p, path) =>
        window.events.push("reveal:" + path),
      openWebLink: async (url) => window.events.push("web:" + url),
      reviewFiles: async () => ({
        kind: "git",
        files: [
          { path: "src/a.txt", status: " M", staged: false, unstaged: true },
          { path: "new.txt", status: "??", staged: false, unstaged: true },
          { path: "binary.png", status: " M", staged: false, unstaged: true },
        ],
        truncated: false,
      }),
      reviewPatch: async (_p, path) => ({
        path,
        binary: path === "binary.png",
        truncated: false,
        patch:
          path === "src/a.txt"
            ? "@@ -1,1 +1,1 @@\n-old line\n+" +
              "Long changed text ".repeat(60) +
              "\n"
            : "@@ -0,0 +1,200 @@\n" +
              Array.from(
                { length: 200 },
                (_, i) => "+" + "Review row " + (i + 1),
              ).join("\n"),
      }),
      openReviewFile: async (_p, path) => {
        window.events.push("editor:" + path);
        throw Error("fixture editor unavailable");
      },
    };
  });
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  const checks = [];
  const pass = (s) => {
    checks.push(s);
    console.log("PASS " + s);
  };
  const by = (id) => page.getByTestId(id);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const treeRow = (path) => page.locator(`[data-tree-path="${path}"]`);
  const evidence = path.join(
    process.env.CLEW_QA_TMPDIR,
    "workspace-surfaces-evidence",
  );
  await mkdir(evidence, { recursive: true });
  await treeRow("notes").click();
  await treeRow("notes/a.txt").waitFor();
  assert.equal(await treeRow("notes").getAttribute("aria-expanded"), "true");
  await treeRow("empty").click();
  await page.getByText("此文件夹为空").waitFor();
  const field = page.getByRole("searchbox", { name: "筛选文件" });
  await field.fill("note");
  await page.locator('[data-file-result="notes/a.txt"]').waitFor();
  await field.press("ArrowDown");
  assert.equal(
    await page
      .locator('[data-file-result="notes/a.txt"]')
      .getAttribute("data-picked"),
    "true",
  );
  await field.press("Enter");
  await by("workspace-file-source").getByText("只读文本").waitFor();
  pass(
    "directory expansion/empty and filtered keyboard search open actual file",
  );
  await button("文档").click();
  await page.getByRole("heading", { name: "Local handbook" }).waitFor();
  assert.equal(await button("External").count(), 0);
  await button("源码").click();
  assert(
    (await by("workspace-file-source").textContent()).includes("[Local note]"),
  );
  await button("渲染预览").click();
  await button("Local note").click();
  await by("workspace-file-source").getByText("只读文本").waitFor();
  assert(
    !(await page.evaluate(() =>
      window.events.some((x) => x.startsWith("web:")),
    )),
  );
  await button("显示文件目录").click();
  await by("workspace-tree").waitFor();
  const slot = await page.locator(".workspace-file-tree-slot").boundingBox();
  const preview = await page.locator(".workspace-file-scroll").boundingBox();
  assert(slot.width >= 200 && slot.x >= preview.x + preview.width - 1);
  await button("隐藏文件目录").click();
  await by("workspace-tree").waitFor({ state: "hidden" });
  pass(
    "markdown source/preview and local link; external remains passive; wide tree remains beside preview",
  );
  await button("跳转129").click();
  await page.waitForFunction(() => window.statusFor(129) === "presented");
  assert.equal(
    await page.locator('[data-source-line="129"]').textContent(),
    "# 源码第 129 行",
  );
  await page.screenshot({ path: path.join(evidence, "source-jump-light.png") });
  await button("跳转空行").click();
  await page.waitForFunction(() => window.statusFor(142) === "presented");
  assert.equal(
    await page.locator('[data-source-line="142"]').textContent(),
    "",
  );
  assert(
    (await page.locator('[data-source-line="142"]').boundingBox()).height > 0,
  );
  await button("无效行").click();
  await page.getByText("文件没有第 182 行。").waitFor();
  assert.equal(await page.locator("[data-source-line]").count(), 0);
  pass(
    "exact source line visible at 129, blank CRLF line 142, invalid line explicit",
  );
  await button("目录").click();
  await treeRow("report.pdf").click();
  await page.getByText("此文件无法在此预览").waitFor();
  await button("在文件管理器中显示").click();
  assert(
    await page.evaluate(() => window.events.includes("reveal:report.pdf")),
  );
  await button("目录").click();
  await treeRow("missing.txt").click();
  await page.getByText("文件或文件夹已不存在。").waitFor();
  await button("重试").click();
  await page.getByText("文件或文件夹已不存在。").waitFor();
  const before = await page.evaluate(() => window.events.length);
  await button("外部快照").click();
  await by("workspace-external-file-view")
    .getByText("外部快照不可改")
    .waitFor();
  assert.equal(await page.evaluate(() => window.events.length), before);
  pass(
    "unsupported reveal/missing retry and independent readonly snapshot without fetch",
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => (document.documentElement.dataset.theme = "dark"));
  await button("文档").click();
  await button("显示文件目录").click();
  await by("workspace-tree").waitFor();
  await page.waitForFunction(
    () => document.activeElement?.getAttribute("type") === "search",
  );
  await page.screenshot({ path: path.join(evidence, "tree-dark-390.png") });
  await page.keyboard.press("Escape");
  await by("workspace-tree").waitFor({ state: "hidden" });
  assert.equal(
    await button("显示文件目录").evaluate(
      (el) => el === document.activeElement,
    ),
    true,
  );
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  pass(
    "390px compact tree, search focus, Escape returns to preview and toggle focus",
  );
  await button("审阅").click();
  const review = page.getByRole("complementary", { name: "改动审阅" });
  const code = review.getByLabel("文件差异");
  await by("review-file").filter({ hasText: "a.txt" }).click();
  await code.waitFor();
  const scrollWidth = () =>
    code.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
  assert((await scrollWidth()).scroll > (await scrollWidth()).client);
  assert(
    (await code
      .locator(".code-line.add")
      .evaluate((el) => getComputedStyle(el).backgroundColor)) !==
      "rgba(0, 0, 0, 0)",
  );
  await button("长行换行").click();
  await page.waitForFunction(() => {
    const el = document.querySelector(".review-code");
    return el.scrollWidth <= el.clientWidth + 1;
  });
  await page.locator(".review-files-toggle").click();
  assert.equal(await page.locator(".review-file-list").isVisible(), false);
  assert.equal(await code.isVisible(), true);
  await page.locator(".review-files-toggle").click();
  const action = page.getByRole("button", { name: "给第 1 行写反馈（新）" });
  await code.focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  assert(await action.evaluate((el) => el === document.activeElement));
  assert.equal(
    await action.evaluate((el) => getComputedStyle(el).opacity),
    "1",
  );
  await action.press("Enter");
  const note = page.locator("#review-note-input");
  await note.fill("真实草稿反馈");
  await by("review-file").filter({ hasText: "new.txt" }).click();
  assert.equal(await note.inputValue(), "真实草稿反馈");
  await button("刷新更改").click();
  assert.equal(await note.inputValue(), "真实草稿反馈");
  await button("加入对话草稿").click();
  assert.equal(await note.inputValue(), "真实草稿反馈");
  assert(
    (await page.evaluate(() => window.notes.at(-1))).includes("真实草稿反馈"),
  );
  await page.evaluate(() => (window.acceptNote = true));
  await button("加入对话草稿").click();
  await note.waitFor({ state: "hidden" });
  pass(
    "real diff nowrap/wrap, disclosure, visible focus action and feedback draft retained on blocked switch/refresh/submit",
  );
  await by("review-open-editor").click();
  await review
    .getByRole("alert")
    .getByText("fixture editor unavailable")
    .waitFor();
  await code.evaluate((el) => el.scrollTo({ top: 0, left: 0 }));
  await page.screenshot({ path: path.join(evidence, "review-dark-390.png") });
  await by("review-file").filter({ hasText: "new.txt" }).click();
  await code.getByText("+Review row 1", { exact: true }).waitFor();
  assert((await code.locator(".review-line").count()) <= 150);
  await button("下页").click();
  await code.getByText("+Review row 200", { exact: true }).waitFor();
  await button("上页").click();
  await code.getByText("+Review row 1", { exact: true }).waitFor();
  await by("review-file").filter({ hasText: "binary.png" }).click();
  await review.getByText("二进制文件").waitFor();
  assert.equal(await by("review-open-editor").count(), 0);
  assert(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  pass(
    "editor error, bounded diff pagination, binary fallback and 390px viewport",
  );
  assert.deepEqual(errors, []);
  console.log(JSON.stringify({ passed: checks.length, checks }));
} finally {
  await browser.close();
  await new Promise((resolve) => server.close(resolve));
  await rm(work, { recursive: true, force: true });
}
