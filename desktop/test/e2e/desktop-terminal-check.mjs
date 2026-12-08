// Uses the actual workbench, native PTY, real local shell and disposable Git roots.
import assert from "node:assert/strict";
import path from "node:path";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";

assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "Use an isolated test root",
);
const desktop =
  process.env.CLEW_TERMINAL_DEV_ROOT ||
  fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
const packaged = process.env.CLEW_TERMINAL_PACKAGED_EXECUTABLE;
const win = process.platform === "win32";
if (!win)
  await writeFile(
    path.join(f.home, ".profile"),
    "PS1='fixture$ '; export PS1\n",
  );
const q = (s) => "'" + s.replaceAll("'", win ? "''" : "'\\''") + "'";
const waitFile = async (rel) => {
  for (let i = 0; i < 100; i++) {
    const raw = await readFile(path.join(f.repo, rel), "utf8").catch(() => "");
    if (raw.trim()) return raw.trim().replace(/^\ufeff/, "");
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.fail("The terminal did not create the expected fixture file: " + rel);
};
const waitGone = async (pids) => {
  let pending = pids;
  for (let i = 0; i < 100 && pending.length; i++) {
    pending = pending.filter((pid) => {
      try {
        process.kill(pid, 0);
        return true;
      } catch (error) {
        if (error.code === "ESRCH") return false;
        throw error;
      }
    });
    if (pending.length) await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.deepEqual(pending, [], "attached PTY processes must die");
};

let app, page;
const stderr = [];
try {
  app = await _electron.launch({
    executablePath: packaged || createRequire(import.meta.url)("electron"),
    args: [
      ...(packaged ? [] : [desktop]),
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "--disable-backgrounding-occluded-windows",
    ],
    env: { ...f.env, ...(win ? {} : { SHELL: "/bin/sh" }) },
    cwd: f.repo,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(8000);
  page.on("pageerror", (error) => stderr.push(error.message));
  const styleViolations = [];
  page.on("console", (message) => {
    if (
      message.type() === "error" &&
      /Content Security Policy/.test(message.text()) &&
      /style-src/.test(message.text())
    )
      styleViolations.push(message.text());
  });
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, fixture) => {
      if (app.getPath("userData") !== fixture.userData)
        throw Error("not isolated");
      BrowserWindow.getAllWindows()[0].hide();
      let picks = 0;
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [picks++ ? fixture.worktree : fixture.repo],
      });
    },
    { userData: f.userData, repo: f.repo, worktree: f.worktree },
  );
  const by = (id) => page.getByTestId(id);
  const right = by("right-workspace");
  const toggle = by("right-workspace-toggle");
  const terminalTab = (n) =>
    right.getByRole("tab", { name: "终端 " + n, exact: true });
  const term = () => right.locator('[role="tabpanel"]:visible .local-terminal');
  const termRows = () => term().locator(".xterm-rows");
  const composer = by("composer-input");
  const stamped = (begin, end) =>
    win
      ? "Write-Output (" + q(begin) + " + " + q(end) + ")"
      : "printf '%s%s\\n' " + q(begin) + " " + q(end);
  const launchTerminal = async () => {
    const before = await right.getByRole("tab", { name: /^终端 / }).count();
    await by("workspace-add-tab").click();
    await right
      .getByRole("tab", { name: "新标签页", exact: true, selected: true })
      .waitFor();
    assert.equal(
      await right.getByRole("tab", { name: /^终端 / }).count(),
      before,
      "plus must not spawn a shell",
    );
    assert.equal(await right.getByRole("menu").count(), 0);
    const cards = right
      .locator(".right-workspace-launches")
      .getByRole("button");
    assert.deepEqual(await cards.allTextContents(), ["文件", "终端", "浏览器"]);
    await right.getByRole("button", { name: "终端", exact: true }).click();
    await term()
      .getByTestId("terminal-status")
      .getByText("运行中", { exact: true })
      .waitFor();
  };
  const sendCommand = async (command) => {
    await term().locator("textarea.xterm-helper-textarea").focus();
    // Pressing through DOM input also exercises the xterm UTF-8 input bridge.
    await page.keyboard.insertText(command);
    await page.keyboard.press("Enter");
  };
  const textInOutput = async (value) => {
    // Match an entire rendered row, not a glyph run inside the echoed command.
    await page.waitForFunction(
      (expected) => {
        const active = document.querySelector(
          '[data-testid="right-workspace"] [role="tabpanel"]:not([hidden]) .xterm-rows',
        );
        return Array.from(active?.children || []).some(
          (row) => row.textContent.trim() === expected,
        );
      },
      value,
      { timeout: 8000 },
    );
  };
  let unexpectedModals = 0;
  app.on("window", () => {
    unexpectedModals++;
  });
  const tabClose = async (number) => {
    const action = right.getByRole("button", {
      name: "关闭此标签页: 终端 " + number + "（会停止此终端内运行的程序）",
      exact: true,
    });
    await action.click();
    await terminalTab(number).waitFor({ state: "hidden" });
    assert.equal(
      unexpectedModals,
      0,
      "closing an open terminal must not open a confirmation",
    );
  };
  const recordPath = (rel) =>
    win
      ? "(Get-Location).Path | Set-Content -Encoding UTF8 -LiteralPath " +
        q(path.join(f.repo, rel))
      : "pwd -P > " + q(path.join(f.repo, rel));
  const recordPid = (rel) =>
    win
      ? "$PID | Set-Content -Encoding UTF8 -LiteralPath " +
        q(path.join(f.repo, rel))
      : "printf '%s\\n' $$ > " + q(path.join(f.repo, rel));

  await by("project-open").click();
  await toggle.click();
  // The launcher, not a renderer-provided cwd, creates the native PTY.
  await assert.rejects(
    page.evaluate((p) => window.clew.terminalOpen(p), f.repo),
    /unknown_project|invalid_text/,
  );
  await assert.rejects(
    page.evaluate(() => window.clew.terminalInput("x", "not-addressed")),
    /terminal_unavailable/,
  );
  const out = process.env.CLEW_TERMINAL_SCREENSHOT;
  if (out) {
    await right.getByRole("button", { name: "终端", exact: true }).waitFor();
    await page.screenshot({
      path: out.replace(/\.png$/i, ".launcher.png"),
      scale: "css",
    });
  }
  await launchTerminal();
  await terminalTab(1).waitFor();
  await sendCommand(recordPath("cwd-a.txt"));
  const samePath = (a, b) =>
    win ? a.toLowerCase() === b.toLowerCase() : a === b;
  assert.ok(samePath(await waitFile("cwd-a.txt"), f.repo));
  await sendCommand(stamped("终端", "·明暗"));
  await textInOutput("终端·明暗");
  await sendCommand(
    win
      ? "Write-Host ('Row1-'+'red') -ForegroundColor Red; Write-Output ('Row2-'+'中文'); Write-Output ('Row3-'+'gjpq')"
      : "printf '\\033[31m%s%s\\033[0m\\n%s%s\\n%s%s\\n' 'Row1-' 'red' 'Row2-' '中文' 'Row3-' 'gjpq'",
  );
  await textInOutput("Row3-gjpq");
  const metrics = () =>
    termRows().evaluate((container) => {
      const rows = [...container.children];
      const style = getComputedStyle(container);
      const font = style.fontFamily;
      const sample = rows.find((row) => row.textContent.includes("终端·明暗"));
      const span = sample.querySelector("span");
      const canvas = document.createElement("canvas").getContext("2d");
      canvas.font = style.fontSize + " " + font;
      return {
        font,
        fontSize: parseFloat(style.fontSize),
        whiteSpace: style.whiteSpace,
        cell: sample.getBoundingClientRect().height,
        span: span.getBoundingClientRect().height,
        leading: parseFloat(getComputedStyle(sample).lineHeight),
        narrow: canvas.measureText("iiiiiii").width,
        wide: canvas.measureText("MMMMMMM").width,
        dpr: devicePixelRatio,
        lineSteps: ["Row1-red", "Row2-中文", "Row3-gjpq"].map((text) => {
          const row = rows.find((node) => node.textContent.trim() === text);
          return row.getBoundingClientRect().top;
        }),
        ansiColor: getComputedStyle(
          rows
            .find((node) => node.textContent.trim() === "Row1-red")
            .querySelector("span"),
        ).color,
        textColor: style.color,
      };
    });
  const policy = await page
    .locator('meta[http-equiv="Content-Security-Policy"]')
    .all();
  assert.equal(policy.length, 1);
  const csp = await policy[0].getAttribute("content");
  assert.match(csp, /default-src 'none'; script-src 'self'; style-src 'self';/);
  assert.match(csp, /style-src-elem 'self' 'unsafe-inline'; font-src 'self'/);
  assert.match(csp, /connect-src 'none'; object-src 'none';/);
  const { dpr } = await metrics();
  for (const zoom of [1, 1.25, 1.5, 1]) {
    await app.evaluate(
      ({ BrowserWindow }, scale) =>
        BrowserWindow.getAllWindows()[0].webContents.setZoomFactor(scale),
      zoom,
    );
    await page.waitForFunction(
      (expected) => Math.abs(devicePixelRatio - expected) < 0.05,
      zoom * dpr,
    );
    if (!win) {
      await page.evaluate((z) => {
        // Exercise Windows-shaped caption CSS without claiming native controls.
        if (z !== 1)
          document.documentElement.dataset.cbaWindowChrome = "inline";
        else delete document.documentElement.dataset.cbaWindowChrome;
      }, zoom);
      if (zoom !== 1) assert.ok((await right.boundingBox()).y >= 36);
    }
    await termRows().getByText("终端·明暗", { exact: true }).waitFor();
    const layout = await metrics();
    console.log(
      "TERMINAL_METRICS",
      JSON.stringify({ zoom, ...layout }),
      "CSP_STYLE_VIOLATIONS",
      styleViolations.length,
    );
    assert.equal(
      styleViolations.length,
      0,
      "xterm's local styles must not be rejected",
    );
    assert.match(
      layout.font,
      /mono|Consolas|Menlo/i,
      "rows must actually use the measured monospace font",
    );
    assert.ok(
      Math.abs(layout.narrow - layout.wide) < 0.5,
      "ASCII cell widths agree",
    );
    assert.equal(layout.whiteSpace, "pre");
    assert.notEqual(layout.ansiColor, layout.textColor);
    for (let i = 1; i < layout.lineSteps.length; i++) {
      assert.ok(
        Math.abs(layout.lineSteps[i] - layout.lineSteps[i - 1] - layout.cell) <
          0.2,
      );
    }
    assert.ok(
      layout.cell >= 20 &&
        Math.abs(layout.leading - layout.cell) < 0.2 &&
        layout.span <= layout.cell + 1,
    );
  }
  const cdp = await page.context().newCDPSession(page);
  await term().locator("textarea.xterm-helper-textarea").focus();
  await page.keyboard.insertText(
    win ? "Write-Output ('IME-' + '" : "printf '%s%s\\n' 'IME-' '",
  );
  await termRows().getByText(/IME-/).waitFor();
  await cdp.send("Input.imeSetComposition", {
    text: "输入",
    selectionStart: 2,
    selectionEnd: 2,
  });
  await term()
    .locator(".composition-view.active")
    .getByText("输入", { exact: true })
    .waitFor();
  await cdp.send("Input.insertText", { text: "输入" });
  // xterm commits composition on its ensuing task; wait for the PTY's real
  // echo before typing the closing syntax rather than racing that task.
  await termRows().getByText(/输入/).waitFor();
  await page.keyboard.insertText(win ? "')" : "'");
  await page.keyboard.press("Enter");
  await textInOutput("IME-输入");
  await cdp.detach();
  await sendCommand("git --version");
  await termRows()
    .getByText(/^git version/)
    .last()
    .waitFor();
  console.log(
    "PASS native shell created only from trusted project, real cwd, UTF-8 and inherited PATH",
  );

  // Sending a long foreground process a physical-style key interrupts it;
  // subsequent marker proves the original shell is still usable.
  await sendCommand(
    stamped("Clew-foreground-", "running") +
      (win ? "; Start-Sleep -Seconds 60" : "; sleep 60"),
  );
  await textInOutput("Clew-foreground-running");
  await page.keyboard.press("Control+c");
  await sendCommand(stamped("Clew-after-", "interrupt"));
  await textInOutput("Clew-after-interrupt");
  const dims = (rel) =>
    win
      ? "$Host.UI.RawUI.BufferSize.Width | Set-Content -Encoding UTF8 -LiteralPath " +
        q(path.join(f.repo, rel))
      : "stty size > " + q(path.join(f.repo, rel));
  await sendCommand(dims("size-split.txt"));
  const columns = (s) => Number(s.trim().split(/\s+/).at(-1));
  const before = columns(await waitFile("size-split.txt"));
  assert(before > 10);
  await right.getByRole("button", { name: "扩大工作区", exact: true }).click();
  await page.waitForTimeout(120); // allow ResizeObserver and native resize
  await sendCommand(dims("size-full.txt"));
  assert(columns(await waitFile("size-full.txt")) > before);
  await right
    .getByRole("button", { name: "退出全屏视图", exact: true })
    .click();
  console.log(
    "PASS Ctrl+C is sent to the current PTY; terminal size follows the actual pane",
  );

  // Changing/hiding the tab does not stop I/O. One original draft can be
  // promoted by the real agent independently of this manually opened PTY.
  await sendCommand(
    (win
      ? "Start-Sleep -Seconds 1; 1..4200 | ForEach-Object { Write-Output ('PTY line ' + $_) }"
      : "sleep 1; awk 'BEGIN {for (i=1;i<=4200;i++) print \"PTY line \" i}'") +
      "; " +
      stamped("Clew-hidden-", "same-PTY"),
  );
  await right
    .getByRole("button", { name: "关闭右侧工作区", exact: true })
    .click();
  await right.waitFor({ state: "hidden" });
  const greeting = "Terminal fixture: promote this draft";
  await composer.fill(greeting);
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await toggle.click();
  await terminalTab(1).waitFor();
  await textInOutput("Clew-hidden-same-PTY");

  await launchTerminal();
  await terminalTab(2).waitFor();
  assert.equal(
    await terminalTab(2).evaluate((button) => {
      const tab = button
        .closest(".right-workspace-tab")
        .getBoundingClientRect();
      const rail = button.closest('[role="tablist"]').getBoundingClientRect();
      return tab.right <= rail.right + 1 && tab.left >= rail.left - 1;
    }),
    true,
    "the selected terminal tab and its close affordance must be visible",
  );
  await sendCommand(recordPid("pid-b.txt"));
  const pidB = Number(await waitFile("pid-b.txt"));
  assert(Number.isSafeInteger(pidB) && pidB > 0);
  assert.equal(
    await termRows().getByText("Clew-hidden-same-PTY", { exact: true }).count(),
    0,
  );
  if (out) {
    await sendCommand(
      win ? "function prompt { 'fixture> ' }; Clear-Host" : "clear",
    );
    await sendCommand("echo 第一行; echo 第二行");
    await textInOutput("第二行");
    await page.screenshot({ path: out, scale: "css" });
  }
  let foregroundPid;
  if (!win) {
    const script =
      "printf '%s\\n' $$ > " +
      q(path.join(f.repo, "foreground-pid.txt")) +
      "; exec sleep 60";
    await sendCommand("/bin/sh -c " + q(script));
    foregroundPid = Number(await waitFile("foreground-pid.txt"));
    assert(Number.isSafeInteger(foregroundPid) && foregroundPid > 0);
  }
  process.kill(pidB, 0);
  await tabClose(2);
  await waitGone(foregroundPid ? [pidB, foregroundPid] : [pidB]);
  await textInOutput("Clew-hidden-same-PTY");
  console.log(
    "PASS background output and draft promotion keep the original tab; second PTY isolated; direct close stops its attached foreground process",
  );

  await by("new-thread").first().click();
  await toggle.click();
  await right.waitFor();
  assert.equal(await terminalTab(1).count(), 0);
  await right
    .getByRole("button", { name: "关闭右侧工作区", exact: true })
    .click();
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  await nav.getByText(greeting, { exact: true }).click();
  await toggle.click();
  await textInOutput("Clew-hidden-same-PTY");

  await by("project-open").click();
  await toggle.click();
  await launchTerminal();
  await sendCommand(recordPath("cwd-c.txt"));
  assert.ok(samePath(await waitFile("cwd-c.txt"), f.worktree));
  await assert.rejects(
    page.evaluate(async (p) => {
      const project = (await window.clew.projects()).find(
        ({ path }) => path === p,
      );
      return window.clew.removeProject(project.id);
    }, f.worktree),
    /project_has_running_terminals/,
  );
  const closeHome = () =>
    right
      .getByRole("button", { name: "关闭此标签页: 新标签页", exact: true })
      .click();
  await closeHome();
  await sendCommand("exit 17");
  await term()
    .getByTestId("terminal-status")
    .getByText("已退出 · 17", { exact: true })
    .waitFor();
  await right
    .getByRole("button", { name: "关闭此标签页: 终端 1", exact: true })
    .click();
  await right.waitFor({ state: "hidden" });
  await toggle.click();
  await right
    .getByRole("tab", { name: "新标签页", exact: true, selected: true })
    .waitFor();
  await launchTerminal();
  await closeHome();
  await sendCommand(recordPid("pid-last.txt"));
  const pidLast = Number(await waitFile("pid-last.txt"));
  const lastTitle = await right
    .getByRole("tab", { selected: true })
    .textContent();
  const lastNumber = Number(lastTitle.match(/\d+$/)[0]);
  process.kill(pidLast, 0);
  await tabClose(lastNumber);
  await right.waitFor({ state: "hidden" });
  await waitGone([pidLast]);
  await toggle.click();
  await right
    .getByRole("tab", { name: "新标签页", exact: true, selected: true })
    .waitFor();
  await launchTerminal();
  await sendCommand(recordPid("pid-c.txt"));
  const pidC = Number(await waitFile("pid-c.txt"));
  await nav.getByText(greeting, { exact: true }).click();
  await toggle.click();
  await sendCommand(recordPid("pid-a.txt"));
  const pidA = Number(await waitFile("pid-a.txt"));
  assert(Number.isSafeInteger(pidA) && pidA > 0 && pidA !== pidC);
  console.log(
    "PASS conversation and linked worktree scope; exit code shown, and direct last-tab closure with no prompt",
  );

  assert.equal(
    f.seen.length,
    1,
    "manual terminal output doesn't enter the agent",
  );
  assert.deepEqual(stderr, []);
  assert.deepEqual(f.errors, []);
  await app.close();
  app = undefined;
  await waitGone([pidA, pidC]);
  console.log(
    "PASS application exit reaps the visible and hidden native shells",
  );
} finally {
  if (app) await app.close();
  await f.clean();
}
