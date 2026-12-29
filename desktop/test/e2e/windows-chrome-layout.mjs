import {
  workbenchLayout,
  windowRootLayout,
} from "../../src/renderer/workbench-layout.ts";
// Layout/DOM regression only; not a Windows native window simulation.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium } from "playwright-core";

const bin = process.env.CLEW_CHROME_BIN;
if (!bin)
  throw Error("Set CLEW_CHROME_BIN to an installed Chromium or Chrome.");
const css = await readFile(
  new URL("../../dist/renderer/index.css", import.meta.url),
  "utf8",
);
const bundle = await build({
  absWorkingDir: fileURLToPath(new URL("../..", import.meta.url)),
  entryPoints: ["src/renderer/windows-chrome.ts"],
  bundle: true,
  outfile: "out.js",
  write: false,
});
const js = bundle.outputFiles.find((f) => f.path.endsWith(".js")).text;
// Pull migrated utility classes from the actual component; assertions below
// still measure geometry, safe areas and interaction, not style text.
async function productionClass(file, hook) {
  const source = await readFile(
    new URL(`../../src/renderer/${file}`, import.meta.url),
    "utf8",
  );
  return source.match(new RegExp(`"(${hook}[^"\\n]*)"`))?.[1] ?? hook;
}
const conversationClass = await productionClass(
  "Conversation.tsx",
  "conversation ",
);
const headClass = await productionClass("Conversation.tsx", "thread-head ");
const titleClass = await productionClass("Conversation.tsx", "title-block ");
const actionsClass = await productionClass(
  "Conversation.tsx",
  "thread-actions ",
);
const toggleClass = await productionClass("App.tsx", "sidebar-toggle");
const splitterClass = await productionClass("resize.tsx", "splitter absolute ");
const panelClass = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace ",
);
const sidebarClass = await productionClass(
  "WorkbenchNav.tsx",
  "sidebar nav-workbench ",
);
const chromeClass = await productionClass("WorkbenchNav.tsx", "nav-chrome ");
const projectClass = await productionClass(
  "Conversation.tsx",
  "active-project ",
);
const titleIconClass = await productionClass(
  "Conversation.tsx",
  "thread-title-icon ",
);
const headingClass = await productionClass(
  "ConversationTitle.tsx",
  "conversation-title ",
);
const chatButtonClass = await productionClass("parts.tsx", "ib h-8 w-8 ");
const workspaceBar = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-bar ",
);
const workspaceBreadcrumb = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-breadcrumb ",
);
const workspaceTablist = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-tablist ",
);
const workspaceTab = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-tab ",
);
const workspaceActions = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-actions ",
);
const workspaceExit = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-exit ",
);
const workspacePage = await productionClass(
  "RightWorkspace.tsx",
  "right-workspace-page ",
);
const workspaceIcon = await productionClass(
  "RightWorkspace.tsx",
  "ib size-\\[27px\\] ",
);
const reviewPanel = await productionClass(
  "review.tsx",
  "review-panel review-polish ",
);
const reviewBar = await productionClass("review.tsx", "pane-head review-bar ");
const reviewTitle = await productionClass("review.tsx", "review-tab ");
const reviewActions = await productionClass("review.tsx", "review-actions ");
const reviewButton = await productionClass("review.tsx", "ib size-control-sm ");
const buttonBase =
  "m-0 font-sans inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap border border-solid border-transparent bg-transparent p-0";
const browser = await chromium.launch({
  executablePath: bin,
  headless: true,
  args: ["--disable-background-networking", "--disable-component-update"],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1330, height: 810 },
  });
  await page.route("**/*", (route) =>
    route.fulfill({
      contentType: "text/html",
      body: `<div id="root" class="${windowRootLayout}"><div class="${workbenchLayout} nav-on" style="--userreview:250px">
      <button class="${toggleClass}">侧栏</button>
      <div class="${splitterClass} nav left-[calc(var(--navw)-3px)]" role="separator"></div>
      <nav class="${sidebarClass}"><div class="${chromeClass}">Clew</div></nav>
      <main class="${conversationClass}"><div class="${headClass}">
        <div class="${titleClass}"><span class="${titleIconClass}">□</span><h1 class="${headingClass}">当前会话</h1><span class="${projectClass}">Project</span></div>
        <div class="${actionsClass}"><button class="${buttonBase} ${chatButtonClass}">查找</button><button class="${buttonBase} ${chatButtonClass}" aria-label="查看差异">◇</button><div class="thread-owner-actions"><button class="${buttonBase} ${chatButtonClass}">⋯</button></div></div>
      </div></main>
      <dialog><input aria-label="测试对话框"></dialog>
      <dialog class="${panelClass}" data-expanded="true">
        <header class="${workspaceBar}">
          <div class="${workspaceBreadcrumb}" data-expanded-only="true"><h1>当前会话</h1><span>›</span></div>
          <div class="${workspaceTablist}"><div class="${workspaceTab}" data-selected="true"><button class="${buttonBase} h-[31px] min-w-0 flex-1 justify-start gap-[7px] py-[5px] pr-1.5 pl-2.5 text-left text-xs font-normal text-workbench-text" role="tab" aria-selected="true"><span>新标签页</span></button></div></div>
          <button class="${buttonBase} ${workspaceIcon}">+</button>
          <div class="${workspaceActions}"><button class="${buttonBase} ${workspaceExit}" data-expanded-only="true">退出全屏视图</button><button class="${buttonBase} ${workspaceIcon}" style="display:none!important" data-split-only="true">扩大</button><button class="${buttonBase} ${workspaceIcon}" style="display:none!important" data-split-only="true">关闭</button></div>
        </header>
        <section class="${workspacePage}">
          <aside class="${reviewPanel}"><header class="${reviewBar}"><h2 class="${reviewTitle}">更改</h2><div class="${reviewActions}" role="group"><button class="${buttonBase} ${reviewButton}">刷新</button></div></header></aside>
        </section>
      </dialog>
    </div></div>`,
    }),
  );
  await page.addInitScript(() => {
    const winOverlay = new EventTarget();
    Object.assign(winOverlay, {
      visible: false,
      blockedRight: 138,
      offsetX: 0,
      height: 32,
      getTitlebarAreaRect() {
        return {
          x: this.offsetX,
          y: 0,
          width: innerWidth - this.blockedRight - this.offsetX,
          height: this.height,
        };
      },
    });
    Object.defineProperty(navigator, "windowControlsOverlay", {
      value: winOverlay,
    });
  });
  const mode = () =>
    page.locator("html").getAttribute("data-cba-window-chrome");
  const drag = (selector, pseudo = null) =>
    page.locator(selector).evaluate((el, pseudo) => {
      const style = getComputedStyle(el, pseudo);
      return (
        style.getPropertyValue("app-region") ||
        style.getPropertyValue("-webkit-app-region")
      );
    }, pseudo);
  const setOverlay = (patch) =>
    page.evaluate((p) => {
      Object.assign(navigator.windowControlsOverlay, p);
      navigator.windowControlsOverlay.dispatchEvent(
        new Event("geometrychange"),
      );
    }, patch);
  const box = (selector) => page.locator(selector).boundingBox();
  const conversationEdge = () =>
    page.locator(".conversation").evaluate((el) => {
      const border = getComputedStyle(el, "::before");
      const pixel = (color) => {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 1;
        const ctx = canvas.getContext("2d");
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, 1, 1);
        return Array.from(ctx.getImageData(0, 0, 1, 1).data);
      };
      return [
        pixel(border.borderTopColor),
        pixel(border.borderInlineStartColor),
      ];
    });
  const chatHeader = () =>
    page.locator(".thread-head").evaluate((el) => {
      const rect = el.getBoundingClientRect();
      const style = getComputedStyle(el);
      return [
        rect.y,
        rect.height,
        style.borderBottomWidth,
        style.borderBottomColor,
      ];
    });
  const title = ".thread-head .title-block";
  const close = ".review-bar button:last-child";
  const actionGeometry = (selector) =>
    page.locator(selector).evaluate((group) => ({
      gap: getComputedStyle(group).gap,
      sizes: Array.from(
        [...group.querySelectorAll("button")].filter(
          (button) => button.getClientRects().length,
        ),
        (button) => {
          const box = button.getBoundingClientRect();
          return [
            box.width,
            box.height,
            box.y + box.height / 2,
            box.left,
            box.right,
          ];
        },
      ),
    }));
  const checkActionBar = async (selector, expectedSize = 32) => {
    const { gap, sizes } = await actionGeometry(selector);
    assert.equal(gap, "4px");
    const expectedCount =
      selector === ".review-actions"
        ? 1
        : selector === ".right-workspace-actions"
          ? 2
          : 3;
    assert.equal(sizes.length, expectedCount, selector);
    assert(
      sizes.every(
        ([w, h, cy]) =>
          w >= expectedSize && h === expectedSize && cy === sizes[0][2],
      ),
      JSON.stringify({ selector, gap, sizes }),
    );
    assert(
      sizes.every(
        (box, index) => index === 0 || box[3] >= sizes[index - 1][4] + 3,
      ),
      `no overlapping ${selector} actions`,
    );
  };
  const constrain = async (selector, width, reserve) => {
    const r = await box(selector);
    assert.ok(
      r.x + r.width <= width - reserve,
      JSON.stringify({ selector, r, reserve }),
    );
  };

  await page.goto("https://cba-fixture.test/");
  await page.addStyleTag({ content: css });
  await page.addScriptTag({ content: js });
  await setOverlay({ visible: true });
  assert.equal(await mode(), null);
  assert.equal((await box(".app")).y, 0);
  assert.notEqual(await drag(title), "drag");
  for (const colorScheme of ["light", "dark"]) {
    await page.emulateMedia({ colorScheme });
    const [top, side] = await conversationEdge();
    assert.deepEqual(
      top,
      side,
      "without Windows Overlay, the shell edge stays unchanged",
    );
  }

  await page.goto("https://cba-fixture.test/?cba-window=overlay");
  await page.addStyleTag({ content: css });
  await page.addStyleTag({
    content:
      ":root[data-cba-window-chrome]{--cba-caption-bottom:32px;--cba-caption-right:138px}",
  });
  await page.addScriptTag({ content: js });
  assert.equal(await mode(), "inset");
  assert.equal((await box(".app")).y, 48);
  await setOverlay({ visible: true });
  assert.equal(await mode(), "inline");
  assert.equal((await box(".app")).y, 36);
  assert.notEqual(await drag(title), "drag");
  assert.equal(await drag("#root", "::before"), "drag");
  assert.equal(await drag(".sidebar-toggle"), "no-drag");
  const toggleButton = page.locator(".sidebar-toggle");
  for (const width of [1330, 900, 680]) {
    await page.setViewportSize({ width, height: 810 });
    await setOverlay({ visible: true });
    assert.equal((await box(".thread-head")).y, 36);
    const actions = await box(".thread-actions");
    assert.ok(actions.y >= 36);
    await constrain(".thread-actions", width, 0);
    await checkActionBar(".thread-actions");
    const toggle = await box(".sidebar-toggle");
    assert.equal(toggle.x, 8);
    assert.equal(toggle.y, 3);
    assert.equal(
      await toggleButton.evaluate((el) => {
        const r = el.getBoundingClientRect();
        return el.contains(
          document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2),
        );
      }),
      true,
    );
    await toggleButton.click();
  }
  await page.setViewportSize({ width: 1330, height: 810 });
  await setOverlay({ visible: true });

  for (const colorScheme of ["light", "dark"]) {
    await page.emulateMedia({ colorScheme });
    const [top, side] = await conversationEdge();
    assert(
      side[3] > top[3] && top[3] > 0,
      "only the top edge must have lower opacity",
    );
    const hidden = await chatHeader();
    assert.deepEqual(hidden, [36, 48, "1px", "rgba(0, 0, 0, 0)"]);
    await page.locator(".app").evaluate((app) => {
      app.classList.add("review-on");
      const panel = app.querySelector(".right-workspace");
      panel.removeAttribute("data-expanded");
      panel
        .querySelectorAll("[data-expanded-only]")
        .forEach((e) => e.style.setProperty("display", "none", "important"));
      panel
        .querySelectorAll("[data-split-only]")
        .forEach((e) => e.style.removeProperty("display"));
      panel.show();
    });
    const inSplit = await chatHeader();
    const bar = page.locator(".right-workspace-bar");
    assert.deepEqual(inSplit.slice(0, 3), hidden.slice(0, 3));
    assert.equal((await bar.boundingBox()).y, 36);
    assert.equal((await bar.boundingBox()).height, 48);
    assert.equal(
      inSplit[3],
      await bar.evaluate((el) => getComputedStyle(el).borderBottomColor),
    );
    assert.notEqual(inSplit[3], hidden[3]);
    await page.locator(".app").evaluate((app) => {
      app.classList.remove("review-on");
      const panel = app.querySelector(".right-workspace");
      panel.close();
      panel.setAttribute("data-expanded", "true");
      panel
        .querySelectorAll("[data-expanded-only]")
        .forEach((e) => e.style.removeProperty("display"));
      panel
        .querySelectorAll("[data-split-only]")
        .forEach((e) => e.style.setProperty("display", "none", "important"));
    });
    assert.deepEqual(await chatHeader(), hidden);
  }
  await page.locator(".app").evaluate((app) => {
    app.classList.add("review-on");
    const panel = app.querySelector(".right-workspace");
    panel.removeAttribute("data-expanded");
    panel
      .querySelectorAll("[data-expanded-only]")
      .forEach((e) => e.style.setProperty("display", "none", "important"));
    panel
      .querySelectorAll("[data-split-only]")
      .forEach((e) => e.style.removeProperty("display"));
    panel.show();
  });
  // Review lives inside the tabbed workspace page. Its 31px inner bar is
  // beneath the adjacent 48px workspace/chat headers, not a standalone pane.
  for (const colorScheme of ["light", "dark"]) {
    await page.emulateMedia({ colorScheme });
    await constrain(close, 1330, 0);
    assert.equal((await box(".right-workspace-bar")).y, 36);
    assert.equal(
      (await box(".right-workspace-bar")).height,
      (await box(".thread-head")).height,
    );
    assert.equal((await box(".review-bar")).y, 36 + 48);
    assert.equal((await box(".review-bar")).height, 31);
    await checkActionBar(".review-actions", 28);
    await checkActionBar(".right-workspace-actions", 27);
  }
  await page
    .locator("dialog:not(.right-workspace)")
    .evaluate((d) => d.showModal());
  assert.notEqual(await drag("#root", "::before"), "drag");
  await page.locator("dialog:not(.right-workspace)").evaluate((d) => d.close());
  // Radix portals are outside the React root; the native drag strip must still
  // yield to a modal surface in document.body.
  await page.evaluate(() => {
    const portal = document.createElement("div");
    portal.dataset.ui = "dialog-content";
    portal.dataset.state = "open";
    document.body.append(portal);
  });
  assert.notEqual(await drag("#root", "::before"), "drag");
  await page
    .locator('[data-ui="dialog-content"]')
    .evaluate((portal) => portal.remove());

  await page.setViewportSize({ width: 680, height: 510 });
  await setOverlay({ visible: true });
  await page.locator(".app").evaluate((app) => {
    app.classList.remove("review-on");
    app.setAttribute("data-right-overlay", "true");
    const panel = app.querySelector(".right-workspace");
    panel.close();
    panel.showModal();
  });
  // Narrow explicitly-opened workspace is top-layer, not a stale stacked aside.
  await constrain(close, 680, 0);
  assert.equal((await box(".right-workspace-bar")).y, 36);
  assert.equal((await box(".review-bar")).y, 36 + 48);
  assert.equal((await box(".review-bar")).height, 31);
  await checkActionBar(".review-actions", 28);
  await checkActionBar(".right-workspace-actions", 27);
  assert.notEqual(await drag(".review-actions"), "drag");
  assert.notEqual(await drag("#root", "::before"), "drag");
  await page.emulateMedia({ forcedColors: "active" });
  await constrain(close, 680, 0);
  await page.locator(".app").evaluate((app) => {
    app.removeAttribute("data-right-overlay");
    app.querySelector(".right-workspace").close();
    app.setAttribute("data-nav-drawer", "true");
  });
  assert.notEqual(await drag("#root", "::before"), "drag");

  await setOverlay({ offsetX: 68 });
  assert.equal(await mode(), "inset");
  assert.equal((await box(".app")).y, 48);
  await setOverlay({ offsetX: 0, blockedRight: 177 });
  assert.equal(await mode(), "inset");
  await setOverlay({ blockedRight: 138 });
  assert.equal(await mode(), "inline");
  await page.locator(".app").evaluate((app) => {
    app.removeAttribute("data-nav-drawer");
    app.classList.remove("review-on");
    app.setAttribute("data-right-expanded", "true");
    app.querySelector(".conversation").hidden = true;
    const panel = app.querySelector(".right-workspace");
    panel.setAttribute("data-expanded", "true");
    panel
      .querySelectorAll("[data-expanded-only]")
      .forEach((e) => e.style.removeProperty("display"));
    panel
      .querySelectorAll("[data-split-only]")
      .forEach((e) => e.style.setProperty("display", "none", "important"));
    panel.show();
  });
  for (const width of [1466, 900, 680, 420]) {
    await page.setViewportSize({ width, height: 913 });
    await setOverlay({ visible: true });
    for (const height of [36, 48]) {
      await page
        .locator("html")
        .evaluate(
          (root, h) => root.style.setProperty("--cba-caption-bottom", h + "px"),
          height,
        );
      const header = await box(".right-workspace-bar");
      const exit = await box(".right-workspace-exit");
      const work = await box(".right-workspace");
      assert.equal(header.y, height);
      assert.equal(work.y + work.height, 913);
      assert(exit.y >= height);
      assert(exit.x + exit.width <= width);
      assert.equal(await box(".conversation"), null);
      assert.equal(await drag("#root", "::before"), "drag");
      assert.notEqual(await drag(".right-workspace-bar"), "drag");
      assert.equal(
        await page
          .locator(".right-workspace")
          .evaluate((d) => d.matches(":modal")),
        false,
      );
      if (width > 750) {
        const side = await box(".sidebar");
        assert.equal(work.x, side.x + side.width);
      } else assert.equal(work.x, 0);
    }
  }
  // A manual narrow open is a top-layer modal, so #root padding alone
  // cannot protect the native caption. Exercise both normal and fallback modes.
  await page.locator(".app").evaluate((app) => {
    app.removeAttribute("data-right-expanded");
    const panel = app.querySelector(".right-workspace");
    panel.close();
    panel.removeAttribute("data-expanded");
    panel
      .querySelectorAll("[data-expanded-only]")
      .forEach((e) => e.style.setProperty("display", "none", "important"));
    panel
      .querySelectorAll("[data-split-only]")
      .forEach((e) => e.style.removeProperty("display"));
    panel.showModal();
  });
  for (const width of [690, 420]) {
    await page.setViewportSize({ width, height: 913 });
    for (const mode of ["inline", "inset"]) {
      await setOverlay({ offsetX: mode === "inset" ? 68 : 0 });
      for (const height of [36, 48]) {
        await page
          .locator("html")
          .evaluate(
            (root, h) =>
              root.style.setProperty("--cba-caption-bottom", h + "px"),
            height,
          );
        const safe = mode === "inset" ? Math.max(48, height) : height;
        const header = await box(".right-workspace-bar");
        const work = await box(".right-workspace");
        const exit = await box(".right-workspace-actions");
        assert.equal(header.y, safe);
        assert.equal(work.y + work.height, 913);
        assert(exit.y >= safe && exit.x + exit.width <= width);
      }
    }
  }
  console.log(
    "PASS: Windows chrome DOM geometry, compact review, drawer/dialog, native-mode fallback, and explicit narrow/expanded workspace below caption",
  );
} finally {
  await browser.close();
}
