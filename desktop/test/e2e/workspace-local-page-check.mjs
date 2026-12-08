// Stock Electron and matching Rust sidecar. Synthetic HOME, readable paths,
// denied fixture paths, and loopback model only; no HTTP server for the pages.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const evidence = process.env.CLEW_QA_EVIDENCE_DIR;
const local = (path, presentation = "show") => ({
  name: "open_in_clew",
  args: { kind: "local_page", path, presentation },
});
const control = (action, tab_id) => ({
  name: "workspace_control",
  args: { action, tab_id },
});
const title = "本机离线报告";
const bigTitle = "约 1.4 MB 的离线原型";
const partialTitle = "缺少一项获准资源";
const svgTitle = "相对 SVG 图表";
const svgLeaf = "output_v2/proliferation_fit.svg";
const privateMarker = "LOCAL_PAGE_PRIVATE_SOURCE_CANARY";
const deniedMarker = "LOCAL_PAGE_DENIED_SOURCE_CANARY";
const sourceLine = "<!-- " + privateMarker + " -->";
const line = 58;
const width = 186;
const height = 66;
const teal = [12, 157, 131];
const amber = [246, 171, 42];
const red = [222, 36, 114];
const pageHtml = (heading, picture = "chart.png") =>
  [
    "<!doctype html>",
    '<html lang="zh"><meta charset="utf-8">',
    "<title>" + heading + "</title>",
    '<link rel="stylesheet" href="./assets/report.css">',
    ...Array(line - 5).fill("<!-- offline report -->"),
    sourceLine,
    '<main id="report">',
    "<h1>" + heading + "</h1>",
    "<p>本地样式、位图与用户交互，不需要另开服务。</p>",
    '<img id="chart" src="./assets/' + picture + '" alt="两色统计图">',
    '<p><button id="advance" type="button">更新报告计数</button></p>',
    '<output id="counter">计数 0</output>',
    "</main>",
    "<script>",
    "let clicks = 0;",
    'document.getElementById("advance").addEventListener("click", (ev) => {',
    '  const counter = document.getElementById("counter");',
    '  counter.textContent = "计数 " + ++clicks;',
    "  counter.dataset.trusted = String(ev.isTrusted);",
    "});",
    "</script></html>",
    "",
  ].join("\n");
const css =
  "html{background:#e8edf4;color:#192536;font:14px system-ui}" +
  "body{margin:0;padding:18px}main{background:white;border-top:7px solid #1d4a84;" +
  "padding:14px;border-radius:8px;box-shadow:0 2px 9px #9da8b8}" +
  "h1{font-size:22px;margin:0}p{margin:.6em 0}" +
  "button{padding:7px 11px;border:0;border-radius:4px;background:#1d4a84;color:white}" +
  "output{font-weight:bold}img{display:block;max-width:100%;height:auto}";
function makePng(left, right) {
  const pixels = Buffer.alloc((1 + width * 3) * height);
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++)
      pixels.set(x < width / 2 ? left : right, y * (1 + width * 3) + 1 + x * 3);
  const chunk = (name, data) => {
    const body = Buffer.concat([Buffer.from(name), data]);
    const output = Buffer.alloc(body.length + 8);
    output.writeUInt32BE(data.length);
    body.copy(output, 4);
    output.writeUInt32BE(crc32(body), output.length - 4);
    return output;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width);
  header.writeUInt32BE(height, 4);
  header[8] = 8;
  header[9] = 2;
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(pixels)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
const chart = makePng(teal, amber);
const restrictedChart = makePng(red, red);
const tasks = new Map();
let app, page, failure;
const by = (id) => page.getByTestId(id);
const pane = () => by("right-workspace");
const tab = (name) => pane().getByRole("tab", { name, exact: true });
const selected = async (name) => {
  await tab(name).waitFor();
  assert.equal(await tab(name).getAttribute("aria-selected"), "true");
};
const localTabs = (receipt) =>
  receipt.tabs.filter((t) => t.kind === "local_page");
const task = (name, ...steps) => {
  tasks.set(name, { steps, cursor: 0, outputs: [] });
  return name;
};
const guestState = (heading, click = false) =>
  app.evaluate(
    async ({ BrowserWindow, webContents }, { heading, click }) => {
      const appWindow = BrowserWindow.getAllWindows()[0];
      const guest = webContents
        .getAllWebContents()
        .find(
          (wc) =>
            wc.getURL().startsWith("cba-local-page://") &&
            wc.getTitle() === heading,
        );
      const view = appWindow.contentView.children.find(
        (v) => v.webContents === guest,
      );
      if (!guest || !view) return null;
      if (click) {
        const id = typeof click === "string" ? click : "advance";
        const point = await guest.executeJavaScript(
          `(() => {const r = document.getElementById(${JSON.stringify(id)}).getBoundingClientRect(); return {x:Math.round(r.x+r.width/2), y:Math.round(r.y+r.height/2)};})()`,
        );
        // Send real Chromium input to this isolated Guest, not element.click().
        // The page itself reports the observed event's isTrusted flag.
        guest.debugger.attach("1.3");
        try {
          for (const type of ["mousePressed", "mouseReleased"])
            await guest.debugger.sendCommand("Input.dispatchMouseEvent", {
              ...point,
              type,
              button: "left",
              clickCount: 1,
            });
        } finally {
          guest.debugger.detach();
        }
      }
      const state = await guest.executeJavaScript(`(() => {
      const image = document.querySelector("#chart");
      const counter = document.querySelector("#counter");
      const report = document.querySelector("#report");
      return {
        heading: document.querySelector("h1")?.textContent,
        ready: document.readyState,
        imageComplete: image?.complete,
        imageWidth: image?.naturalWidth,
        imageHeight: image?.naturalHeight,
        css: report && getComputedStyle(report).borderTopColor,
        imageCss: image && getComputedStyle(image).display,
        counter: counter?.textContent,
        trusted: counter?.dataset.trusted,
        network: performance.getEntriesByType("resource")
          .map((r) => new URL(r.name).protocol).filter((p) => p !== "cba-local-page:"),
        desktopBridge: typeof window.clew,
        nativeRequire: typeof require,
      };
    })()`);
      return { id: guest.id, bounds: view.getBounds(), ...state };
    },
    { heading, click },
  );
async function visibleGuest(heading) {
  await selected(heading);
  let state;
  for (let n = 0; n < 70; n++) {
    state = await guestState(heading);
    if (state?.ready === "complete" && state?.imageComplete) break;
    await pause(40);
  }
  assert.equal(state?.heading, heading, JSON.stringify(state));
  assert.equal(state.ready, "complete");
  assert.equal(state.imageComplete, true);
  assert.equal(state.css, "rgb(29, 74, 132)");
  assert.equal(state.imageCss, "block");
  assert.equal(state.desktopBridge, "undefined");
  assert.equal(state.nativeRequire, "undefined");
  assert.deepEqual(state.network, []);
  const box = await by("local-page-viewport")
    .filter({ visible: true })
    .boundingBox();
  assert(box);
  for (const dim of ["x", "y", "width", "height"])
    assert(
      Math.abs(state.bounds[dim] - box[dim]) <= 2,
      JSON.stringify({ bounds: state.bounds, box }),
    );
  return state;
}
async function capture(heading, basename, colors) {
  const png = await app.evaluate(
    async ({ webContents }, { heading, colors }) => {
      const guest = webContents
        .getAllWebContents()
        .find(
          (wc) =>
            wc.getURL().startsWith("cba-local-page://") &&
            wc.getTitle() === heading,
        );
      if (!guest) throw Error("Guest missing at capture");
      const screenshot = await guest.capturePage();
      if (screenshot.isEmpty()) throw Error("Guest did not draw");
      const bytes = screenshot.toBitmap();
      // Native color conversion can round a channel; the flat chart colors
      // are deliberately far apart and unlike the page chrome.
      const near = (actual, expected) => Math.abs(actual - expected) <= 3;
      const counts = colors.map(([r, g, b]) => {
        let matches = 0;
        for (let i = 0; i + 3 < bytes.length; i += 4)
          if (
            bytes[i + 3] === 255 &&
            near(bytes[i + 1], g) &&
            ((near(bytes[i], b) && near(bytes[i + 2], r)) ||
              (near(bytes[i], r) && near(bytes[i + 2], b)))
          )
            matches++;
        return matches;
      });
      return { counts, png: screenshot.toPNG().toString("base64") };
    },
    { heading, colors },
  );
  if (evidence) {
    await writeFile(
      path.join(evidence, basename + "-guest.png"),
      Buffer.from(png.png, "base64"),
    );
    // Playwright captures trusted renderer chrome separately; it does not
    // promise to composite a native child view into the BrowserWindow image.
    await page.screenshot({
      path: path.join(evidence, basename + "-workbench.png"),
    });
  }
  assert(
    png.counts.every((count) => count > 50),
    JSON.stringify(png.counts),
  );
}
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    const current = tasks.get(user);
    if (!current) return false;
    try {
      const declaration = body.tools?.find(
        (t) => t.function?.name === "open_in_clew",
      );
      assert(declaration);
      if (!toolReply && current.cursor === 0) {
        // Still exercise the actual typed Rust dispatch on the red baseline.
        current.declaredLocal = JSON.stringify(
          declaration.function.parameters,
        ).includes('"local_page"');
      }
      let reply;
      if (toolReply) {
        const raw = msgs.at(-1).content;
        for (const forbidden of [
          privateMarker,
          deniedMarker,
          "iVBORw0KGgo",
          f.root,
          "snapshot_id",
        ])
          assert(
            !raw.includes(forbidden),
            "Private content or path in model receipt",
          );
        reply = JSON.parse(raw);
        current.outputs.push(reply);
      }
      const step = current.steps[current.cursor++];
      const call =
        typeof step === "function" ? await step(reply, current) : step;
      if (call) {
        assert.equal(typeof call.name, "string", "Invalid QA fixture step");
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "qa-local-page-" + current.cursor,
                type: "function",
                function: {
                  name: call.name,
                  arguments: JSON.stringify(call.args),
                },
              },
            ],
          },
          "tool_calls",
        );
      } else {
        emit({ content: "Done: " + user }, "stop");
      }
    } catch (error) {
      failure = error;
      emit({ content: "Failed: " + user }, "stop");
    }
    return true;
  },
});
let svgOutboundRequests = 0;
const svgNetworkGuard = createServer((_request, response) => {
  ++svgOutboundRequests;
  response.writeHead(200, { "Content-Type": "image/png" });
  response.end(restrictedChart);
});
try {
  await new Promise((resolve, reject) => {
    svgNetworkGuard.once("error", reject);
    svgNetworkGuard.listen(0, "127.0.0.1", resolve);
  });
  const svgNetworkOrigin = "http://127.0.0.1:" + svgNetworkGuard.address().port;
  const external = path.join(f.root, "验收本机文档");
  const assets = path.join(external, "assets");
  await mkdir(assets, { recursive: true });
  const report = path.join(external, "报告.html");
  const large = path.join(external, "离线原型.html");
  const omitted = path.join(external, "部分载入.html");
  const svgReport = path.join(external, "图表.html");
  const svgDir = path.join(assets, "output_v2");
  await mkdir(svgDir, { recursive: true });
  const svgAsset = path.join(assets, svgLeaf);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="186" height="66">
    <style>#left { fill: rgb(${teal}); }</style>
    <rect id="left" width="93" height="66" fill="rgb(${red})"/>
    <rect x="93" width="93" height="66" fill="rgb(${amber})"/>
    <script>document.getElementById("left").style.fill = "rgb(${red})";</script>
    <image href="../nested.png" width="186" height="66" opacity="0.5"/>
    <image href="${svgNetworkOrigin}/not-requested.png" width="186" height="66" opacity="0.5"/>
  </svg>`;
  const svgHtml = pageHtml(svgTitle, svgLeaf).replace(
    "</main>",
    `<img src="./assets/nested.png" style="display:none">
      <a id="svg-link" href="./assets/${svgLeaf}">将 SVG 图片另作网页打开</a></main>`,
  );
  const denied = path.join(external, "拒绝.html");
  const invalid = path.join(external, "无效编码.html");
  const privateImage = path.join(assets, "denied.png");
  const largeBase = pageHtml(bigTitle);
  const largeBody =
    largeBase +
    "<!--" +
    "a".repeat(1_400_000 - Buffer.byteLength(largeBase) - 7) +
    "-->";
  assert.equal(Buffer.byteLength(largeBody), 1_400_000);
  assert.equal(pageHtml(title).split("\n")[line - 1], sourceLine);
  await Promise.all([
    writeFile(report, pageHtml(title)),
    writeFile(large, largeBody),
    writeFile(omitted, pageHtml(partialTitle, "denied.png")),
    writeFile(svgReport, svgHtml),
    writeFile(svgAsset, svg),
    writeFile(path.join(assets, "nested.png"), restrictedChart),
    writeFile(denied, "<title>" + deniedMarker + "</title>"),
    writeFile(invalid, Buffer.from([0xff, 0xfe, 0x81])),
    writeFile(path.join(assets, "report.css"), css),
    writeFile(path.join(assets, "chart.png"), chart),
    writeFile(privateImage, restrictedChart),
    writeFile(
      path.join(f.repo, "review.txt"),
      "Genuine worktree QA difference.\n",
    ),
  ]);
  const configPath = path.join(f.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  config.permissions.readwrite = [external];
  config.permissions.denied = [denied, privateImage];
  await writeFile(configPath, JSON.stringify(config));
  if (evidence) await mkdir(evidence, { recursive: true });

  let reportId, sourceId, largeId, partialId, nativeId;
  const opened = (r) => assert.equal(r.status, "opened", JSON.stringify(r));
  const presented = (r, id) => {
    assert.equal(r.selected_tab_id, id, JSON.stringify(r));
    assert.equal(r.panel_visible, true, JSON.stringify(r));
  };
  const ready = (r, id, heading) => {
    const metadata = localTabs(r).find((t) => t.tab_id === id);
    assert.equal(metadata?.label, heading, JSON.stringify(r));
    assert.equal(metadata.content_state, "ready");
    assert.equal(metadata.operable, false);
    return metadata;
  };
  const render = task(
    "QA render a real offline report",
    local(report),
    async (r, current) => {
      opened(r);
      assert.equal(current.declaredLocal, true);
      reportId = r.tab_id;
      assert(reportId);
      presented(r, reportId);
      const state = await visibleGuest(title);
      assert.equal(state.imageWidth, width);
      assert.equal(state.imageHeight, height);
      nativeId = state.id;
      const clicked = await guestState(title, true);
      assert.equal(clicked.counter, "计数 1");
      assert.equal(clicked.trusted, "true");
      await capture(title, "local-page", [teal, amber]);
      return control("query");
    },
    (r) => {
      ready(r, reportId, title);
      presented(r, reportId);
      return { name: "browser_control", args: { action: "list" } };
    },
    (r) => assert(!r.tabs.some((t) => t.tab === reportId)),
  );
  const representations = task(
    "QA compare the page, the same file source, and Git",
    {
      name: "open_in_clew",
      args: { kind: "file", path: report, line, presentation: "show" },
    },
    async (r) => {
      opened(r);
      sourceId = r.tab_id;
      assert(sourceId && sourceId !== reportId);
      presented(r, sourceId);
      const source = pane()
        .getByTestId("workspace-external-file-view")
        .filter({ visible: true });
      await selected("报告.html");
      const marker = source.locator('[data-source-line="' + line + '"]');
      assert.equal(await marker.textContent(), sourceLine);
      assert(
        await marker.evaluate((el) => {
          const line = el.getBoundingClientRect();
          const parent = el
            .closest(".workspace-file-scroll")
            ?.getBoundingClientRect();
          return (
            parent && line.top >= parent.top && line.bottom <= parent.bottom
          );
        }),
      );
      assert.equal(await source.locator("script,img").count(), 0);
      return local(report, "background");
    },
    async (r) => {
      opened(r);
      assert.equal(r.tab_id, reportId);
      assert.equal(r.reused, true);
      presented(r, sourceId);
      assert.equal(await guestState(title), null);
      await selected("报告.html");
      if (evidence)
        await page.screenshot({
          path: path.join(evidence, "local-page-source.png"),
        });
      return control("activate", reportId);
    },
    async (r) => {
      assert.equal(r.status, "activated");
      presented(r, reportId);
      const state = await visibleGuest(title);
      assert.equal(state.id, nativeId);
      assert.equal(state.counter, "计数 1");
      // Even freshly changed bytes may not replace a visible user instance
      // on background prepare. A separate explicit show may refresh later.
      await writeFile(report, pageHtml(title + "（磁盘新版本）"));
      return local(report, "background");
    },
    async (r) => {
      opened(r);
      assert.equal(r.tab_id, reportId);
      assert.equal(r.reused, true);
      presented(r, reportId);
      const state = await visibleGuest(title);
      assert.equal(state.id, nativeId);
      assert.equal(state.counter, "计数 1");
      return {
        name: "open_in_clew",
        args: {
          kind: "file",
          path: "review.txt",
          line: 1,
          presentation: "show",
        },
      };
    },
    async (r) => {
      opened(r);
      presented(r, r.tab_id);
      await selected("review.txt");
      assert.equal(
        await pane().locator('[data-source-line="1"]').textContent(),
        "Genuine worktree QA difference.",
      );
      return {
        name: "open_in_clew",
        args: { kind: "changes", presentation: "show" },
      };
    },
    async (r) => {
      opened(r);
      presented(r, r.tab_id);
      await selected("更改");
      await pane()
        .getByTestId("review-file")
        .filter({ hasText: "review.txt" })
        .click();
      await pane()
        .locator(".review-diff")
        .getByText("Genuine worktree QA difference.", { exact: false })
        .first()
        .waitFor();
    },
  );
  const reloadedTitle = title + "（磁盘新版本）";
  const refresh = task(
    "QA present the updated local document under the original tab",
    local(report),
    async (r) => {
      opened(r);
      assert.equal(r.tab_id, reportId);
      assert.equal(r.reused, true);
      assert.notEqual(r.snapshot_preserved, true);
      presented(r, reportId);
      const current = await visibleGuest(reloadedTitle);
      assert.notEqual(current.id, nativeId);
      assert.equal(current.counter, "计数 0");
      assert.equal(await guestState(title), null);
      return control("query");
    },
    (r) => {
      ready(r, reportId, reloadedTitle);
    },
  );
  const big = task(
    "QA prepare and show an exact 1400000-byte local page",
    local(large, "background"),
    async (r) => {
      opened(r);
      assert(r.tab_id && r.tab_id !== reportId);
      largeId = r.tab_id;
      await selected(reloadedTitle);
      return control("activate", largeId);
    },
    async (r) => {
      assert.equal(r.status, "activated");
      presented(r, largeId);
      const state = await visibleGuest(bigTitle);
      assert.equal(state.imageWidth, width);
      assert.equal(state.imageHeight, height);
      await capture(bigTitle, "large-local-page", [teal, amber]);
      return control("query");
    },
    (r) => {
      ready(r, largeId, bigTitle);
    },
  );
  const reject = task(
    "QA keep denied or invalid local content out",
    local(denied),
    (r) => {
      assert.equal(r.code, "target_unavailable", JSON.stringify(r));
      assert(!r.tab_id);
      return local(invalid);
    },
    (r) => {
      assert.equal(r.code, "local_page_format_unsupported", JSON.stringify(r));
      assert(!r.tab_id);
      return local(path.join(external, "文件不存在.html"));
    },
    async (r) => {
      assert.equal(r.code, "target_unavailable", JSON.stringify(r));
      assert(!r.tab_id);
      await selected(bigTitle);
      return local(omitted);
    },
    async (r) => {
      opened(r);
      partialId = r.tab_id;
      presented(r, partialId);
      const state = await visibleGuest(partialTitle);
      assert.equal(state.imageWidth, 0);
      await by("local-page")
        .filter({ visible: true })
        .getByRole("status")
        .getByText("部分页面资源未载入。")
        .waitFor();
      return control("query");
    },
    (r) => {
      assert.equal(ready(r, partialId, partialTitle).problem, "assets_omitted");
      assert.deepEqual(
        localTabs(r)
          .map((t) => t.tab_id)
          .sort(),
        [reportId, largeId, partialId].sort(),
      );
      assert.equal(r.tabs.filter((t) => t.kind === "external_file").length, 1);
    },
  );
  let svgId;
  const svgCase = task(
    "QA authorized relative vector graphic stays an image",
    local(svgReport),
    async (r) => {
      opened(r);
      svgId = r.tab_id;
      presented(r, svgId);
      const state = await visibleGuest(svgTitle);
      assert.equal(state.imageWidth, width, "SVG must be decoded as an image");
      assert.equal(state.imageHeight, height);
      await capture(svgTitle, "local-svg-chart", [teal, amber]);
      return local(svgAsset);
    },
    async (r) => {
      assert.equal(r.code, "local_page_format_unsupported");
      await selected(svgTitle);
      return control("query");
    },
    async (r) => {
      assert.equal(ready(r, svgId, svgTitle).problem, undefined);
      await guestState(svgTitle, "svg-link");
      await by("local-page")
        .filter({ visible: true })
        .getByRole("status")
        .getByText("本机预览没有跳到其他文件。")
        .waitFor();
      assert.equal((await visibleGuest(svgTitle)).imageWidth, width);
      return control("close", svgId);
    },
    (r) => {
      assert.equal(r.status, "closed");
      assert(!r.tabs.some((tab) => tab.tab_id === svgId));
    },
  );
  const isolate = task(
    "QA the other conversation cannot see or activate the report",
    control("query"),
    (r) => {
      assert.equal(localTabs(r).length, 0);
      assert.equal(r.panel_visible, false);
      return control("activate", reportId);
    },
    (r) => {
      assert.equal(r.status, "unknown_tab");
      assert(!r.tab_id);
    },
  );

  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(15000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { userData, repo }) => {
      if (app.getPath("userData") !== userData) throw Error("Not isolated");
      const window = BrowserWindow.getAllWindows()[0];
      window.setContentSize(1320, 840);
      window.show();
      window.focus();
      globalThis.unexpectedPicker = false;
      dialog.showOpenDialog = async (_owner, options) => {
        if (options.properties.includes("openDirectory"))
          return { filePaths: [repo], canceled: false };
        globalThis.unexpectedPicker = true;
        throw Error("No picker is needed for an authorized local page");
      };
    },
    { userData: f.userData, repo: f.repo },
  );
  await by("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await page.evaluate(
    ({ markers, external }) => {
      globalThis.localLeaks = [];
      globalThis.localStateEvents = 0;
      globalThis.localOffers = 0;
      const inspect = (kind, frame) => {
        const raw = JSON.stringify(frame);
        if (markers.some((m) => raw.includes(m)))
          globalThis.localLeaks.push(kind);
      };
      // Source preview's authorized, separate renderer route intentionally carries
      // its own text. Neither ordinary events nor local-page state carry it.
      window.clew.onFrame((value) => inspect("public frame", value));
      window.clew.onLocalPage?.((value) => {
        globalThis.localStateEvents++;
        inspect("page state", value);
      });
      window.clew.onDesktopDisplay((value) => {
        if (value.target?.kind !== "local_page") return;
        globalThis.localOffers++;
        // Existing project route is allowed. The local page target is only
        // an intent: all preview data and snapshot identity stay native.
        const raw = JSON.stringify(value);
        if (
          raw.includes(external) ||
          markers.some((m) => raw.includes(m)) ||
          Object.keys(value.target).sort().join(",") !== "kind,presentation"
        )
          globalThis.localLeaks.push("local page offer");
      });
    },
    {
      markers: [privateMarker, deniedMarker, "iVBORw0KGgo", "snapshot_id"],
      external,
    },
  );
  const run = async (name) => {
    await by("composer-input").fill(name);
    await by("send").click();
    await page
      .getByText("Done: " + name, { exact: true })
      .or(page.getByText("Failed: " + name, { exact: true }))
      .waitFor({ timeout: 35000 });
    if (failure) throw failure;
    console.log("PASS", name);
  };
  await run(render);
  await run(representations);
  await run(refresh);
  await run(big);
  await run(reject);
  await run(svgCase);
  assert.equal(svgOutboundRequests, 0);
  await by("new-thread").first().click();
  await pane().waitFor({ state: "hidden" });
  assert.equal(await guestState(partialTitle), null);
  await run(isolate);
  assert.equal(await app.evaluate(() => globalThis.unexpectedPicker), false);
  assert.deepEqual(await page.evaluate(() => globalThis.localLeaks), []);
  assert((await page.evaluate(() => globalThis.localStateEvents)) > 0);
  assert((await page.evaluate(() => globalThis.localOffers)) > 0);
  for (const folder of ["threads", "logs"]) {
    const dir = path.join(f.home, ".clew", folder);
    for (const child of await readdir(dir, {
      recursive: true,
      withFileTypes: true,
    }).catch(() => [])) {
      if (!child.isFile()) continue;
      const raw = await readFile(
        path.join(child.parentPath, child.name),
        "utf8",
      );
      for (const forbidden of [
        privateMarker,
        deniedMarker,
        "iVBORw0KGgo",
        "snapshot_id",
      ])
        assert(
          !raw.includes(forbidden),
          "Private payload in fixture durable state",
        );
    }
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS no local-page body or pixels in public renderer events, model results, history or diagnostics",
  );
} finally {
  try {
    if (evidence)
      await writeFile(
        path.join(evidence, "local-page-receipts.json"),
        JSON.stringify(
          Object.fromEntries(
            [...tasks].map(([name, { outputs }]) => [name, outputs]),
          ),
          null,
          2,
        ),
      );
  } finally {
    if (app) await app.close();
    svgNetworkGuard.closeAllConnections();
    await new Promise((resolve) => svgNetworkGuard.close(resolve));
    await f.clean();
  }
}
