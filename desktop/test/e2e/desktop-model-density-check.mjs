import { settingsSection, settingsSurface } from "./settings-navigation.mjs";
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

assert.equal(
  process.platform,
  "darwin",
  "This evidence verifies the Mac package",
);
assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "Set an absolute, isolated CLEW_QA_TMPDIR before running the fixture",
);
const option = (name) => {
  const index = process.argv.indexOf(name);
  assert(index >= 0, name);
  return path.resolve(process.argv[index + 1]);
};
const fixtures = option("--fixtures");
const exe = option("--packaged");
const output = option("--artifacts");
const baseline = process.argv.includes("--baseline");
const narrow = process.argv.includes("--narrow");
const noDefault = process.argv.includes("--no-default");
const mixed = process.argv.includes("--mixed");
const measureOnly = process.argv.includes("--measure-density");
const { _electron } = createRequire(
  path.resolve(fixtures, "../../package.json"),
)("playwright-core");
const { newFixture } = await import(
  pathToFileURL(path.join(fixtures, "fixture.mjs"))
);
const f = await newFixture();
let app, page;
const evidence = [];
try {
  await mkdir(output, { recursive: true });
  const configPath = path.join(f.home, ".clew", "config.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  const original = config.models.profiles.qa;
  config.models.services["qa-missing-models"] = {
    ...config.models.services.qa,
    auth: {
      type: "bearer_env",
      variable: "CLEW_QA_STATEMENT_WITHOUT_CREDENTIAL",
    },
  };
  config.models.profiles = Object.fromEntries(
    Array.from({ length: 133 }, (_, i) => {
      const suffix = String(i + 1).padStart(3, "0");
      return [
        "missing-" + suffix,
        {
          ...original,
          service: "qa-missing-models",
          model: "synthetic-model-" + suffix,
          display_name:
            "Synthetic Observatory " +
            suffix +
            (i > 2 && i % 3 === 0
              ? " extended preview label for layout checks"
              : ""),
        },
      ];
    }),
  );
  if (mixed) {
    config.models.profiles.qa = {
      ...original,
      display_name: "Synthetic Usable Alpha",
    };
    config.models.profiles["qa-alternate"] = {
      ...original,
      model: "mock-available-beta",
      display_name: "Synthetic Usable Beta",
    };
  }
  if (noDefault) delete config.models.default_profile;
  else config.models.default_profile = mixed ? "qa" : "missing-001";
  assert.equal(f.env.CLEW_QA_STATEMENT_WITHOUT_CREDENTIAL, undefined);
  await writeFile(configPath, JSON.stringify(config));
  app = await _electron.launch({
    executablePath: exe,
    args: ["--user-data-dir=" + f.userData],
    cwd: f.repo,
    timeout: 23000,
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
  });
  page = await app.firstWindow({ timeout: 15000 });
  page.setDefaultTimeout(9000);
  await app.evaluate(({ dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
  }, f.repo);
  const by = (id) => page.getByTestId(id);
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  const dialog = page.getByRole("dialog", { name: "模型配置", exact: true });
  const settings = settingsSurface(page);
  const toggle = by("composer-unavailable-trigger");
  const search = by("composer-model-search");
  const rows = by("composer-unavailable-profile");
  const opener = by("composer-model");
  const input = by("composer-input");
  const draft = "QA unchanged draft while filtering this model list.";
  async function setFrame(w, h, theme) {
    if (!(await nav.isVisible()))
      await page.getByRole("button", { name: "切换侧栏", exact: true }).click();
    await nav.getByRole("button", { name: "设置", exact: true }).click();
    await settingsSection(page, "桌面外观");
    await settings
      .getByRole("button", {
        name: theme === "light" ? "浅色" : "深色",
        exact: true,
      })
      .click();
    await page.keyboard.press("Escape");
    await settings.waitFor({ state: "hidden" });
    await app.evaluate(
      ({ BrowserWindow }, [w, h]) =>
        BrowserWindow.getAllWindows()[0].setContentSize(w, h),
      [w, h],
    );
    await page.waitForFunction(
      ([w, h]) => innerWidth === w && innerHeight === h,
      [w, h],
    );
    if (w <= 750) {
      const coveringDrawer = page.getByRole("button", {
        name: "关闭侧栏",
        exact: true,
      });
      await coveringDrawer.waitFor();
      await coveringDrawer.click();
      await coveringDrawer.waitFor({ state: "hidden" });
    }
  }
  const geometry = () =>
    dialog.evaluate((popup) => {
      const search = popup.querySelector("[data-testid=composer-model-search]");
      const group = popup.querySelector(
        "[data-testid=composer-unavailable-profiles]",
      );
      const entries = Array.from(
        group?.querySelectorAll("[data-testid=composer-unavailable-profile]") ??
          [],
      );
      const box = (e) => {
        const { x, y, width, height, bottom, right } =
          e.getBoundingClientRect();
        return { x, y, width, height, bottom, right };
      };
      const r = box(popup),
        field = box(search),
        rows = entries.map(box);
      const actualRegion = group?.querySelector("[role=list]");
      const results = popup.querySelector(".compose-model-results");
      const resultsRect = results && box(results);
      const ancestors = [];
      let clip = { top: r.y, bottom: r.bottom };
      for (let el = entries[0]?.parentElement; el; el = el.parentElement) {
        const { overflowY } = getComputedStyle(el),
          { height, y, bottom } = box(el);
        if (/auto|scroll|hidden|clip/.test(overflowY)) {
          const top = y + el.clientTop;
          if (el !== popup) {
            clip.top = Math.max(clip.top, top);
            clip.bottom = Math.min(clip.bottom, top + el.clientHeight);
          }
          ancestors.push({
            el: el.className,
            height,
            y,
            bottom,
            client: el.clientHeight,
            content: el.scrollHeight,
            scrollTop: el.scrollTop,
            overflow: overflowY,
          });
        }
        if (el === popup) break;
      }
      const fullyVisible = rows.filter(
        (x) => x.y >= clip.top - 1 && x.bottom <= clip.bottom + 1,
      ).length;
      const partlyVisible = rows.filter(
        (x) => x.bottom > clip.top + 1 && x.y < clip.bottom - 1,
      ).length;
      const groupHeight = actualRegion ? box(actualRegion).height : 0;
      return {
        viewport: { w: innerWidth, h: innerHeight },
        popup: r,
        search: field,
        clip,
        groupHeight,
        resultsRect,
        fullyVisible,
        partlyVisible,
        count: entries.length,
        blankBelowClippedGroup: Math.max(0, Math.round(r.bottom - clip.bottom)),
        unusedResultsBelowGroup:
          resultsRect &&
          Math.max(0, Math.round(resultsRect.bottom - clip.bottom)),
        hasEffortFooter: !!popup.querySelector(".compose-popup-setting"),
        resultScrollOwners: ancestors
          .filter(
            (a) => /auto|scroll/.test(a.overflow) && a.content > a.client + 5,
          )
          .map((a) => a.el),

        scrollFocus: document.activeElement === search,
        ancestors,
        firstFullyVisible: entries
          .find(
            (_, i) =>
              rows[i].y >= clip.top - 1 && rows[i].bottom <= clip.bottom + 1,
          )
          ?.querySelector("b")?.textContent,
      };
    });
  function assertStable(before, after, action) {
    for (const [field, key] of [
      ["search", "y"],
      ["popup", "y"],
      ["popup", "bottom"],
    ]) {
      assert(
        Math.abs(after[field][key] - before[field][key]) <= 2,
        field + " " + key + " moved after " + action,
      );
    }
    const outer = after.ancestors.at(-1);
    if (outer)
      assert.equal(outer.scrollTop, 0, action + " cannot scroll exterior");
  }
  function write(label, data) {
    evidence.push({ label, ...data });
    console.log(label, JSON.stringify(data));
  }
  const shot = (name) =>
    page.screenshot({
      path: path.join(output, name + ".png"),
      animations: "disabled",
    });
  await by("project-open").click();
  await opener.waitFor();
  const frames = [
    { w: 1330, h: 838, theme: "light" },
    { w: 820, h: 680, theme: "dark" },
    ...(narrow ? [{ w: 680, h: 530, theme: "dark" }] : []),
  ];
  for (const { w, h, theme } of frames) {
    const frame = w + "-" + theme;
    await setFrame(w, h, theme);
    await input.focus();
    await page.keyboard.press("Meta+a");
    await page.keyboard.insertText(draft);
    assert.equal(await input.inputValue(), draft);
    await opener.click();
    await toggle.waitFor();
    await page.waitForFunction(
      () =>
        document.activeElement?.getAttribute("data-testid") ===
        "composer-model-search",
    );
    assert.match(await toggle.innerText(), /133/);
    assert.equal(await toggle.getAttribute("aria-expanded"), "false");
    const selected = by("composer-profile-option").filter({
      hasText: "使用共享默认",
    });
    assert.equal(await selected.getAttribute("aria-selected"), "true");
    const collapsed = await geometry();
    await toggle.click();
    await rows.nth(132).waitFor({ state: "attached" });
    const opened = await geometry();
    assert.equal(opened.count, 133);
    const scrolling = opened.ancestors.find(
      (a) => /auto|scroll/.test(a.overflow) && a.content > a.client + 5,
    );
    assert(scrolling, "large result needs a scroll owner");
    assert(opened.partlyVisible >= 1);
    assert.equal(
      opened.hasEffortFooter,
      baseline && !noDefault,
      "expected evidence for old combined footer vs candidate's separate controls",
    );
    if (baseline) {
      assert.equal(scrolling.el, "compose-choice-unavailable-list");
      assert(
        opened.fullyVisible < 3 && opened.blankBelowClippedGroup > 65,
        "reproduce the shallow inner list with unused popup space",
      );
    } else {
      await by("composer-model-results").waitFor();
      assert.deepEqual(
        opened.resultScrollOwners,
        ["compose-model-results"],
        "one unified result scroll region; never a nested short model list",
      );
      assert(
        opened.groupHeight > 56,
        "missing models must be in ordinary flow, not a short clipping region",
      );
      assert.equal(
        opened.unusedResultsBelowGroup,
        0,
        "long results should use remaining panel height",
      );
      if (!mixed) {
        const densityPass = opened.fullyVisible >= 4;
        console.log(
          "INITIAL_DENSITY_" + frame,
          JSON.stringify({
            target: 4,
            fullyVisible: opened.fullyVisible,
            partlyVisible: opened.partlyVisible,
            densityPass,
          }),
        );
        if (!measureOnly)
          assert(
            densityPass,
            "four fully visible missing entries are the independent proposed initial visual target",
          );
      }
    }
    assertStable(collapsed, opened, "expand");
    write("OPEN_" + frame, opened);
    await shot(frame + "-expanded-133");
    const scrollBox = await dialog.evaluate((popup) => {
      for (
        let el = popup.querySelector(
          "[data-testid=composer-unavailable-profile]",
        )?.parentElement;
        el && el !== popup;
        el = el.parentElement
      ) {
        if (
          el.scrollHeight > el.clientHeight + 5 &&
          /auto|scroll/.test(getComputedStyle(el).overflowY)
        ) {
          const r = el.getBoundingClientRect();
          return {
            x: r.x + Math.min(r.width / 2, r.width - 8),
            y: r.y + Math.min(r.height / 2, r.height - 8),
          };
        }
      }
      return null;
    });
    assert(scrollBox);
    await page.mouse.move(scrollBox.x, scrollBox.y);
    await page.mouse.wheel(0, 520);
    await page.waitForFunction(
      (cls) => document.getElementsByClassName(cls)[0]?.scrollTop > 300,
      scrolling.el,
    );
    const scrolled = await geometry();
    assert.notEqual(scrolled.firstFullyVisible, opened.firstFullyVisible);
    assertStable(opened, scrolled, "real wheel");
    if (!baseline)
      assert(
        scrolled.fullyVisible >= 4,
        "four complete missing entries must be readable after scrolling",
      );
    write("WHEEL_" + frame, scrolled);
    await shot(frame + "-wheel");
    await search.fill("observatory 132");
    await rows.first().waitFor();
    assert.equal(await rows.count(), 1);
    assert.match(await rows.first().innerText(), /132/);
    const filtered = await geometry();
    assert(filtered.scrollFocus);
    assertStable(opened, filtered, "single-result query");
    write("FILTER_" + frame, filtered);
    await shot(frame + "-filtered-one");
    await page.keyboard.press("Enter");
    assert(
      await dialog.isVisible(),
      "read-only matching unavailable item must not activate",
    );
    await search.fill("qa-no-such-model-anywhere");
    await page.getByText("没有匹配的可选模型。", { exact: true }).waitFor();
    assert.equal(await rows.count(), 0);
    const empty = await geometry();
    assert(
      Math.abs(empty.search.y - opened.search.y) <= 2,
      "zero results cannot move search",
    );
    assert(empty.scrollFocus);
    await search.fill("");
    await toggle.waitFor();
    assert.match(await toggle.innerText(), /133/);
    assert(
      Math.abs((await geometry()).search.y - opened.search.y) <= 2,
      "clearing the search cannot move it",
    );
    if (mixed) {
      const available = by("composer-profile-option").filter({
        hasText: "Synthetic Usable Beta",
      });
      await search.fill("Synthetic Usable Beta");
      await available.waitFor();
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      await dialog.waitFor({ state: "hidden" });
      assert(
        await by("composer-input").evaluate(
          (el) => document.activeElement === el,
        ),
      );
      await opener.click();
      await available.waitFor();
      assert.equal(await available.getAttribute("aria-selected"), "true");
      await selected.click();
      await dialog.waitFor({ state: "hidden" });
      assert.deepEqual(f.seen, []);
    } else {
      await page.keyboard.press("Escape");
      await dialog.waitFor({ state: "hidden" });
      assert(await opener.evaluate((el) => document.activeElement === el));
    }
    assert.equal(await input.inputValue(), draft);
    await opener.click();
    await search.waitFor();
    const visiblePoint = await input.evaluate((el) => {
      const r = el.getBoundingClientRect(),
        y = r.y + r.height / 2;
      for (const x of [
        r.x + 12,
        r.right - 12,
        r.x + 24,
        r.right - 24,
        r.x + 48,
        r.right - 48,
      ]) {
        if (document.elementFromPoint(x, y) === el) return { x, y };
      }
      return null;
    });
    assert(
      visiblePoint,
      "draft input needs a real visible outside-click target",
    );
    await page.mouse.click(visiblePoint.x, visiblePoint.y);
    await dialog.waitFor({ state: "hidden" });
    assert(await input.evaluate((el) => document.activeElement === el));
    assert.equal(await input.inputValue(), draft);
  }
  assert.deepEqual(f.seen, []);
  assert.deepEqual(f.errors, []);
  await writeFile(
    path.join(output, "measurements.json"),
    JSON.stringify(evidence, null, 2),
  );
} catch (e) {
  if (page)
    await page
      .screenshot({ path: path.join(output, "failure.png") })
      .catch(() => {});
  throw e;
} finally {
  if (app) await app.close().catch(() => {});
  await f.clean();
}
