// Uses the actual workbench, native PTY, real local shell and disposable Git roots.
import assert from "node:assert/strict";
import path from "node:path";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, receipt } from "./fixture.mjs";

assert(
  path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""),
  "Use an isolated test root",
);
const desktop =
  process.env.CBA_TERMINAL_DEV_ROOT ||
  fileURLToPath(new URL("../..", import.meta.url));
const f = await newFixture();
const packaged = process.env.CBA_TERMINAL_PACKAGED_EXECUTABLE;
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
    await by("workspace-add-tab").click();
    await right.getByRole("menuitem", { name: "终端", exact: true }).click();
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
  const textInOutput = async (value) =>
    termRows().getByText(value, { exact: true }).waitFor();
  const tabClose = async (number, confirm) => {
    const waiting = app.waitForEvent("window");
    await right
      .getByRole("button", {
        name: "关闭此标签页: 终端 " + number,
        exact: true,
      })
      .click();
    const popup = await waiting;
    const closed = popup.waitForEvent("close", { timeout: 8000 });
    await popup
      .getByRole("button", { name: confirm ? "关闭终端" : "取消", exact: true })
      .click();
    await closed;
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
    page.evaluate((p) => window.cba.terminalOpen(p), f.repo),
    /unknown_project/,
  );
  await assert.rejects(
    page.evaluate(() => window.cba.terminalInput("x", "not-addressed")),
    /terminal_unavailable/,
  );
  await launchTerminal();
  await terminalTab(1).waitFor();
  await sendCommand(recordPath("cwd-a.txt"));
  const samePath = (a, b) =>
    win ? a.toLowerCase() === b.toLowerCase() : a === b;
  assert.ok(samePath(await waitFile("cwd-a.txt"), f.repo));
  await sendCommand(stamped("终端", "·明暗"));
  await textInOutput("终端·明暗");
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
    stamped("CBA-foreground-", "running") +
      (win ? "; Start-Sleep -Seconds 60" : "; sleep 60"),
  );
  await textInOutput("CBA-foreground-running");
  await page.keyboard.press("Control+c");
  await sendCommand(stamped("CBA-after-", "interrupt"));
  await textInOutput("CBA-after-interrupt");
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
      stamped("CBA-hidden-", "same-PTY"),
  );
  await toggle.click();
  await right.waitFor({ state: "hidden" });
  const greeting = "Terminal fixture: promote this draft";
  await composer.fill(greeting);
  await by("send").click();
  await page.getByText(receipt, { exact: true }).waitFor();
  await toggle.click();
  await terminalTab(1).waitFor();
  await textInOutput("CBA-hidden-same-PTY");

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
    await termRows().getByText("CBA-hidden-same-PTY", { exact: true }).count(),
    0,
  );
  const out = process.env.CBA_TERMINAL_SCREENSHOT;
  if (out) {
    await sendCommand(
      win ? "function prompt { 'fixture> ' }; Clear-Host" : "clear",
    );
    await sendCommand(stamped("第二个", "本机终端"));
    await textInOutput("第二个本机终端");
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
  await tabClose(2, false);
  await terminalTab(2).waitFor();
  process.kill(pidB, 0);
  await tabClose(2, true);
  await terminalTab(2).waitFor({ state: "hidden" });
  await waitGone(foregroundPid ? [pidB, foregroundPid] : [pidB]);
  await textInOutput("CBA-hidden-same-PTY");
  console.log(
    "PASS background output and draft promotion keep the original tab; second PTY isolated; cancel and confirm close",
  );

  await by("new-thread").first().click();
  await toggle.click();
  await right.waitFor();
  assert.equal(await terminalTab(1).count(), 0);
  await toggle.click();
  const nav = page.getByRole("navigation", { name: "项目与会话" });
  await nav.getByText(greeting, { exact: true }).click();
  await toggle.click();
  await textInOutput("CBA-hidden-same-PTY");

  await by("project-open").click();
  await toggle.click();
  await launchTerminal();
  await sendCommand(recordPath("cwd-c.txt"));
  assert.ok(samePath(await waitFile("cwd-c.txt"), f.worktree));
  await assert.rejects(
    page.evaluate(async (p) => {
      const project = (await window.cba.projects()).find(
        ({ path }) => path === p,
      );
      return window.cba.removeProject(project.id);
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
  await tabClose(lastNumber, false);
  await right.waitFor();
  process.kill(pidLast, 0);
  await tabClose(lastNumber, true);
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
    "PASS conversation and linked worktree scope; actual shell exit code shown and no confirmation for exited tab",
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
