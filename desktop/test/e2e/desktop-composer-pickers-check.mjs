import assert from "node:assert/strict";
import { mkdir, symlink, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
const dir = "product/module/src";
const nestedRequest = "Inspect " + dir + " for QA.";
const fileInFolder = "entry-in-folder.txt";
const listed = "QA: the referenced directory listed successfully.";
const f = await newFixture({
  scriptTurn({ user, toolReply, msgs, emit }) {
    if (user !== nestedRequest) return false;
    if (!toolReply) {
      // Validate the exact path the renderer submitted, then use the ordinary
      // read-only tool to prove it resolves in the bound repository.
      emit(
        {
          role: "assistant",
          tool_calls: [
            {
              index: 0,
              id: "qa-directory",
              type: "function",
              function: {
                name: "list_files",
                arguments: JSON.stringify({ path: user.slice(8, -8) }),
              },
            },
          ],
        },
        "tool_calls",
      );
    } else {
      assert.match(msgs.at(-1).content, new RegExp(fileInFolder));
      emit({ role: "assistant", content: listed }, "stop");
    }
    return true;
  },
});
const out = process.env.CBA_RENDERER_OUTPUT;
let app, page, inspector;
const typeMismatches = [];
const picker = () => page.locator(".ext-candidate-card");
const paths = () => page.getByRole("listbox", { name: "项目路径候选" });
const skills = () => page.getByRole("listbox", { name: "技能候选" });
const input = () => page.getByTestId("composer-input");
const rects = () =>
  page
    .locator(".composer.composer-surface")
    .evaluate((form) =>
      [
        form,
        form.querySelector("textarea"),
        form.querySelector(".compose-bar"),
      ].map((el) => el.getBoundingClientRect().toJSON()),
    );
const chooseAt = async (text, position = text.length) => {
  await input().focus();
  await input().fill(text);
  await input().evaluate((textarea, offset) => {
    textarea.setSelectionRange(offset, offset);
    textarea.dispatchEvent(new Event("select"));
  }, position);
};
async function shot(name) {
  if (!out) return;
  await mkdir(out, { recursive: true });
  await page.screenshot({
    path: path.join(out, name + ".png"),
    animations: "disabled",
  });
}
// Compare actual rendered styles, not stylesheets that may lose the cascade.
async function typography(name, panel, selectors) {
  await placed(panel);
  const box = await panel.evaluate((el, selectors) => {
    const read = (el) => {
      const style = getComputedStyle(el);
      return {
        size: style.fontSize,
        weight: style.fontWeight,
        line: style.lineHeight,
        family: style.fontFamily,
        color: style.color,
        opacity: style.opacity,
      };
    };
    const row = el.querySelector('[role="option"][aria-selected="true"]');
    const list = el.querySelector('[role="listbox"]');
    return {
      viewport: [innerWidth, innerHeight],
      scale: devicePixelRatio,
      scheme: getComputedStyle(el).colorScheme,
      locale: document.documentElement.lang,
      background: getComputedStyle(el).backgroundColor,
      selectedBackground: row && getComputedStyle(row).backgroundColor,
      width: el.getBoundingClientRect().width,
      height: el.getBoundingClientRect().height,
      rowHeight: row?.getBoundingClientRect().height ?? null,
      overflows:
        el.scrollWidth > el.clientWidth ||
        (!!list && list.scrollWidth > list.clientWidth),
      text: Object.fromEntries(
        Object.entries(selectors).map(([role, selector]) => {
          const part = el.querySelector(selector);
          if (!part?.textContent.trim())
            throw Error("missing text part: " + selector);
          return [role, read(part)];
        }),
      ),
    };
  }, selectors);
  assert.equal(box.overflows, false, name + " must not scroll sideways");
  if (box.selectedBackground)
    assert.notEqual(
      box.background,
      box.selectedBackground,
      "selection retains its visual surface",
    );
  const luminance = (color) =>
    color
      .match(/\d+/g)
      .slice(0, 3)
      .reduce((sum, channel, i) => {
        const v = Number(channel) / 255;
        return (
          sum +
          [0.2126, 0.7152, 0.0722][i] *
            (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
        );
      }, 0);
  for (const [role, style] of Object.entries(box.text)) {
    assert.equal(style.opacity, "1", name + ": no additional text fade");
    for (const bg of [box.background, box.selectedBackground].filter(Boolean)) {
      const [low, high] = [luminance(style.color), luminance(bg)].sort(
        (a, b) => a - b,
      );
      assert((high + 0.05) / (low + 0.05) >= 4.5, name + ": readable " + role);
    }
  }
  if (out) {
    inspector ??= await page.context().newCDPSession(page);
    await inspector.send("DOM.enable");
    await inspector.send("CSS.enable");
    const { root } = await inspector.send("DOM.getDocument");
    const scope = await panel.getAttribute("data-testid");
    box.fonts = {};
    for (const [role, selector] of Object.entries(selectors)) {
      const { nodeId } = await inspector.send("DOM.querySelector", {
        nodeId: root.nodeId,
        selector: '[data-testid="' + scope + '"] ' + selector,
      });
      box.fonts[role] = (
        await inspector.send("CSS.getPlatformFontsForNode", { nodeId })
      ).fonts;
    }
    console.log("PICKER_TYPOGRAPHY", name, JSON.stringify(box));
    await shot(name);
  }
  for (const [role, actual] of Object.entries(box.text)) {
    const values = [actual.size, actual.weight, actual.line];
    const expected =
      role === "primary"
        ? ["13px", "500", "18px"]
        : role === "heading"
          ? ["12px", "500", "17px"]
          : ["12px", "400", "17px"];
    if (JSON.stringify(values) !== JSON.stringify(expected))
      typeMismatches.push({ name, role, values, expected });
  }
}
const textParts = {
  primary: 'li[aria-selected="true"] strong',
  secondary: 'li[aria-selected="true"] small',
};
const pickerTest = (name) => page.getByTestId(name);

async function placed(surface = picker()) {
  const viewport = await page.evaluate(() => [innerWidth, innerHeight]);
  const [form] = await rects();
  const r = await surface.boundingBox();
  const header = await page.locator(".conversation .thread-head").boundingBox();
  assert(
    r && r.y >= (header ? header.y + header.height : 0) && r.x >= 0,
    "popup clipped or covers the conversation header",
  );
  assert(r.x + r.width <= viewport[0], "popup overflows horizontally");
  assert(
    r.y + r.height <= form.top - 4,
    "popup must be above, never inside the composer: " +
      JSON.stringify({ popup: r, composer: form }),
  );
  return rects();
}
async function size(width, height, scheme) {
  await app.evaluate(
    ({ BrowserWindow }, [w, h]) =>
      BrowserWindow.getAllWindows()[0].setContentSize(w, h),
    [width, height],
  );
  await page.emulateMedia({ colorScheme: scheme });
  await page.waitForFunction(
    ([w, h]) => innerWidth === w && innerHeight === h,
    [width, height],
  );
}
try {
  await mkdir(path.join(f.repo, dir), { recursive: true });
  await writeFile(path.join(f.repo, dir, fileInFolder), "");
  await mkdir(path.join(f.repo, "CodebaseAgent"));
  await mkdir(path.join(f.repo, "codebaseagent-cache"));
  await writeFile(path.join(f.repo, ".gitignore"), "codebaseagent-cache/\n");
  await mkdir(path.join(f.repo, "docs", "dev"), { recursive: true });
  await writeFile(
    path.join(f.repo, "docs", "dev", "codebase-agent-integration.md"),
    "",
  );
  for (let n = 0; n < 14; n++) {
    const name = "qa-test-case-" + n;
    const folder = path.join(f.repo, ".agents", "skills", name);
    await mkdir(folder, { recursive: true });
    await writeFile(
      path.join(folder, "SKILL.md"),
      "---\nname: " +
        name +
        "\ndescription: Inspect an intentionally long English skill description while keeping the title readable and the candidate panel inside the composer viewport.\n---\nQA test only.\n",
    );
  }
  // More matches than the 8-item limit; the nested exact folder must not be
  // lost behind short, unrelated filenames.
  for (let n = 0; n < 12; n++)
    await writeFile(path.join(f.repo, "src" + n), "");
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      fileURLToPath(new URL("../..", import.meta.url)),
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: f.env,
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(7000);
  const pageErrors = [];
  page.on("pageerror", (e) => pageErrors.push(e.message));
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, data) => {
      if (app.getPath("userData") !== data.userData)
        throw Error("not isolated");
      BrowserWindow.getAllWindows()[0].hide();
      dialog.showOpenDialog = async () => ({
        filePaths: [data.repo],
        canceled: false,
      });
    },
    { userData: f.userData, repo: f.repo },
  );
  await size(1320, 840, "light");
  await page.getByTestId("project-open").click();

  const slash = () => page.getByRole("listbox", { name: "本地命令" });
  await chooseAt("/");
  await slash().getByRole("option").first().waitFor();
  await typography(
    "type-slash-wide-light-zh",
    pickerTest("slash-candidates"),
    textParts,
  );
  await input().press("Escape");
  await chooseAt("@");
  await pickerTest("inline-references").getByRole("status").waitFor();
  await typography("type-at-empty-light-zh", pickerTest("inline-references"), {
    heading: ".ext-toolbar small",
    secondary: '[role="status"]',
  });
  await input().press("Escape");
  await chooseAt("@codebase-agent-integration");
  await paths()
    .getByRole("option", {
      name: "docs/dev/codebase-agent-integration.md",
      exact: true,
    })
    .waitFor();
  await typography(
    "type-at-file-light-zh",
    pickerTest("inline-references"),
    textParts,
  );
  await input().press("Escape");
  await chooseAt("$qa-test-case");
  await skills().getByRole("option").first().waitFor();
  await typography(
    "type-skill-light-zh",
    pickerTest("inline-skills"),
    textParts,
  );
  await input().press("Escape");
  await chooseAt("/c");
  await slash().getByRole("option").first().waitFor();
  await shot("00-slash-wide-light");
  const slashGeometry = await placed(slash());
  await input().press("Escape");
  await slash().waitFor({ state: "hidden" });
  assert.deepEqual(await rects(), slashGeometry);
  assert.equal(await input().inputValue(), "/c");
  assert.equal(f.seen.length, 0);

  await chooseAt("/co");
  await slash()
    .getByRole("option", { name: /\/configure/ })
    .waitFor();
  await input().press("ArrowDown");
  await slash()
    .getByRole("option", { name: /\/configure/, selected: true })
    .waitFor();
  await input().press("ArrowDown");
  await slash()
    .getByRole("option", { name: /\/compact/, selected: true })
    .waitFor();
  await input().evaluate((el) => {
    // The native layer may signal IME via 229 or composition lifecycle.
    const pressed = (extra) =>
      el.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Enter",
          bubbles: true,
          cancelable: true,
          ...extra,
        }),
      );
    if (!pressed({ keyCode: 229 })) throw Error("IME key was consumed");
    el.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true }),
    );
    if (!pressed({})) throw Error("composition Enter was consumed");
    el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
  });
  assert.equal(await input().inputValue(), "/co");
  await input().press("Enter");
  assert.equal(await input().inputValue(), "/compact");
  await slash().waitFor({ state: "hidden" });
  await chooseAt("/cl");
  await slash().getByRole("option", { name: /\/new/ }).waitFor();
  await input().press("Tab");
  assert.equal(await input().inputValue(), "/new");
  await chooseAt("/us");
  await slash()
    .getByRole("option", { name: /\/usage/ })
    .click();
  assert.equal(await input().inputValue(), "/usage");
  assert(await input().evaluate((el) => el === document.activeElement));
  assert.equal(f.seen.length, 0);
  console.log(
    "PASS slash above form without reflow; Escape, keyboard aliases, click and IME do not submit",
  );

  await chooseAt("@codebaseagent");
  await paths()
    .getByRole("option", { name: "CodebaseAgent", exact: true })
    .waitFor();
  const visible = await placed();
  await shot("01-at-folder-wide-light");
  await input().press("Escape");
  await picker().waitFor({ state: "hidden" });
  assert.deepEqual(await rects(), visible);
  assert.equal(await input().inputValue(), "@codebaseagent");
  assert.equal(await f.seen.length, 0);

  await chooseAt("Inspect @SRC for QA.", "Inspect @SRC".length);
  await paths().getByRole("option").first().waitFor();
  assert.equal(
    await paths().getByRole("option").first().getAttribute("aria-label"),
    dir,
  );
  assert(
    (await paths()
      .getByRole("option", { name: /^src\d+$/ })
      .count()) > 0,
  );
  await input().press("Tab");
  assert.equal(await input().inputValue(), nestedRequest);
  assert.equal(f.seen.length, 0);
  await page.getByTestId("send").click();
  await page.getByText(listed, { exact: true }).waitFor();
  assert(
    f.seen.some((record) => record.user === nestedRequest && record.toolReply),
  );
  console.log(
    "PASS exact folders survive the result cap; normal submit and read-only listing use selected path",
  );

  // Attached-session worker also ranks an exact path, with trailing slash.
  await chooseAt("@PRODUCT/MODULE/SRC/");
  await paths().getByRole("option").first().waitFor();
  assert.equal(
    await paths().getByRole("option").first().getAttribute("aria-label"),
    dir,
  );
  const seen = f.seen.length;
  await input().press("Enter");
  assert.equal(await input().inputValue(), dir + " ");
  assert.equal(f.seen.length, seen);

  if (process.platform !== "win32")
    await symlink(f.root, path.join(f.repo, "codebaseagent-link"), "dir");
  await chooseAt("@codebaseagent");
  await paths()
    .getByRole("option", { name: "CodebaseAgent", exact: true })
    .waitFor();
  assert.equal(
    await paths()
      .getByRole("option", { name: "codebaseagent-cache", exact: true })
      .count(),
    0,
  );
  await input().press("F9");
  await paths()
    .getByRole("option", { name: "codebaseagent-cache", exact: true })
    .waitFor();
  assert.equal(
    await paths()
      .getByRole("option", { name: "codebaseagent-link", exact: true })
      .count(),
    0,
  );
  await input().press("Escape");
  await chooseAt("@");
  await chooseAt("@codebaseagent");
  await paths()
    .getByRole("option", { name: "CodebaseAgent", exact: true })
    .waitFor();
  assert.equal(
    await paths()
      .getByRole("option", { name: "codebaseagent-cache", exact: true })
      .count(),
    0,
  );
  await input().press("Escape");

  await size(690, 530, "dark");
  const navMask = page.getByRole("button", { name: "关闭侧栏", exact: true });
  if (await navMask.isVisible()) await navMask.click();
  const multiline =
    Array.from({ length: 20 }, (_, i) => "Unsent draft line " + i).join("\n") +
    "\n$qa";
  await chooseAt(multiline);
  await skills().getByRole("option").first().waitFor();
  await size(680, 510, "dark");
  const narrow = await placed();
  assert(await skills().evaluate((box) => box.scrollHeight > box.clientHeight));
  await input().press("ArrowUp");
  assert(await skills().evaluate((box) => box.scrollTop > 0));
  await shot("02-skill-narrow-dark");
  await input().press("Escape");
  await picker().waitFor({ state: "hidden" });
  assert.deepEqual(await rects(), narrow);
  assert.equal(await input().inputValue(), multiline);
  await chooseAt("$qa-w");
  await skills().getByRole("option").first().waitFor();
  await input().evaluate((el) => {
    el.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true }),
    );
    el.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        isComposing: true,
        bubbles: true,
      }),
    );
  });
  await picker().waitFor({ state: "hidden" });
  assert.equal(await input().inputValue(), "$qa-w");
  assert.equal(f.seen.length, seen);
  await input().evaluate((el) =>
    el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })),
  );
  await skills().getByRole("option").first().waitFor();
  await input().press("Enter");
  assert.equal(await input().inputValue(), "$qa-workflow ");
  assert.equal(f.seen.length, seen);
  assert.equal(
    await input().evaluate((el) => el === document.activeElement),
    true,
  );
  console.log(
    "PASS picker is outside composer; no reflow, scope or keyboard regression",
  );
  await chooseAt("/");
  await slash().getByRole("option").first().waitFor();
  await placed(slash());
  assert(await slash().evaluate((box) => box.scrollHeight > box.clientHeight));
  await input().press("ArrowUp");
  await slash()
    .getByRole("option", { name: /\/compact/, selected: true })
    .waitFor();
  assert(await slash().evaluate((box) => box.scrollTop > 0));
  await shot("03-slash-narrow-dark");
  await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
  await navMask.waitFor();
  await slash().waitFor({ state: "hidden" });
  await navMask.click();
  await chooseAt("/local/path");
  assert.equal(await slash().count(), 0);
  await chooseAt(" /c");
  assert.equal(await slash().count(), 0);
  await chooseAt("/co");
  await slash().getByRole("option").first().waitFor();
  const oneLine = (await rects())[1];
  const normal =
    "/c\nOrdinary composer body\n" + "Multiline remains editable.\n".repeat(6);
  await chooseAt(normal);
  await slash().waitFor({ state: "hidden" });
  assert.equal(await input().inputValue(), normal);
  const manyLines = (await rects())[1];
  assert(
    manyLines.height > oneLine.height ||
      (await input().evaluate((e) => e.scrollHeight > e.clientHeight)),
  );
  assert.equal(f.seen.length, seen);
  await page.getByTestId("send").click();
  await page.getByText("QA: request complete.", { exact: true }).waitFor();
  assert(
    f.seen.some(({ user }) => user === normal),
    "literal multiline slash draft delivered as ordinary text: " +
      JSON.stringify(f.seen.at(-1)?.user),
  );

  // Type the real local language command, then verify both translated label
  // and option copy inside the same portal, rather than faking renderer state.
  await chooseAt("/language");
  await page.getByTestId("send").click();
  await page.getByTestId("settings-language").selectOption("en");
  await page.waitForFunction(() => document.documentElement.lang === "en");
  await page.keyboard.press("Escape");
  await page.getByTestId("settings-page").waitFor({ state: "hidden" });
  await chooseAt("/co");
  const english = page.getByRole("listbox", { name: "Local commands" });
  await english
    .getByRole("option", { name: /Compact the current conversation/ })
    .waitFor();
  await placed(english);
  await typography(
    "type-slash-narrow-dark-en",
    pickerTest("slash-candidates"),
    textParts,
  );
  await input().press("Escape");
  await english.waitFor({ state: "hidden" });
  console.log(
    "PASS narrow slash list scrolls, yields to drawer, preserves real text delivery and translates to English",
  );

  await chooseAt("@codebase-agent-integration");
  await page
    .getByRole("listbox", { name: "Project path suggestions" })
    .getByRole("option")
    .first()
    .waitFor();
  await typography(
    "type-at-file-narrow-dark-en",
    pickerTest("inline-references"),
    textParts,
  );
  await input().press("Escape");
  await chooseAt("$qa-test-case");
  await page
    .getByRole("listbox", { name: "Skill suggestions" })
    .getByRole("option")
    .first()
    .waitFor();
  await typography(
    "type-skill-narrow-dark-en",
    pickerTest("inline-skills"),
    textParts,
  );

  assert.deepEqual(
    typeMismatches,
    [],
    "working picker typography scale and hierarchy",
  );
  assert.deepEqual(pageErrors, []);
  assert.deepEqual(f.errors, []);
} catch (error) {
  if (page) await shot("failure").catch(() => {});
  throw error;
} finally {
  if (app) await app.close();
  await f.clean();
}
