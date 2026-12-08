// Real Desktop Send and automatic queue dispatch against the matching sidecar.
// The isolated loopback provider inspects the final tool list, not a UI flag.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const start = "QA start the manually submitted task.";
const queued = "QA this task was automatically sent from the queue.";
const manual = "QA send the next task manually.";
const finished = new Map([
  [start, "Manual start settled."],
  [queued, "Queued task settled."],
  [manual, "Manual display settled."],
]);
const declared = new Map();
const results = [];
let releaseStart;
const held = new Promise((resolve) => (releaseStart = resolve));
const f = await newFixture({
  async scriptTurn({ body, msgs, user, toolReply, emit }) {
    if (!finished.has(user)) return false;
    if (!toolReply) {
      declared.set(
        user,
        (body.tools ?? []).map((tool) => tool.function.name),
      );
      if (user === start) await held;
      if (user === manual) {
        emit(
          {
            tool_calls: [
              {
                index: 0,
                id: "qa-manual-display",
                type: "function",
                function: {
                  name: "open_in_clew",
                  arguments: JSON.stringify({
                    kind: "file",
                    path: "review.txt",
                    presentation: "show",
                  }),
                },
              },
            ],
          },
          "tool_calls",
        );
        return true;
      }
    } else if (user === manual) {
      results.push(JSON.parse(msgs.at(-1).content));
    }
    emit({ content: finished.get(user) }, "stop");
    return true;
  },
});
let app;
try {
  await writeFile(path.join(f.repo, "review.txt"), "Isolated review fixture.");
  app = await _electron.launch({
    executablePath: createRequire(import.meta.url)("electron"),
    args: [
      desktop,
      "--user-data-dir=" + f.userData,
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
    ],
    env: f.env,
    cwd: f.repo,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10000);
  await app.evaluate(
    ({ app, BrowserWindow, dialog }, { userData, repo }) => {
      if (app.getPath("userData") !== userData) throw Error("Not isolated");
      BrowserWindow.getAllWindows()[0].setContentSize(1320, 810);
      dialog.showOpenDialog = async (_owner, options) => {
        if (!options.properties.includes("openDirectory"))
          throw Error("Unexpected file picker");
        return { filePaths: [repo], canceled: false };
      };
    },
    { userData: f.userData, repo: f.repo },
  );
  await page.getByTestId("project-open").click();
  await page.locator(".nav-project-row[aria-current=true]").waitFor();
  await page.getByTestId("settings").click();
  await page
    .getByTestId("settings-page")
    .getByRole("tab", { name: "通用", exact: true })
    .click();
  await page.getByTestId("settings-follow-up").selectOption("queue");
  await page.keyboard.press("Escape");
  await page.getByTestId("settings-page").waitFor({ state: "hidden" });
  const send = async (message) => {
    await page.getByTestId("composer-input").fill(message);
    await page.getByTestId("send").click();
  };
  await send(start);
  await page.getByTestId("stop").waitFor();
  await send(queued);
  await page.locator(".queued-text").filter({ hasText: queued }).waitFor();
  releaseStart();
  await page.getByText(finished.get(queued), { exact: true }).waitFor();

  const desktopTools = ["open_in_clew", "workspace_control", "browser_control"];
  assert(desktopTools.every((name) => declared.get(start).includes(name)));
  assert.deepEqual(
    declared.get(queued).filter((name) => desktopTools.includes(name)),
    [],
    "automatic queue delivery has no Desktop display/control origin",
  );
  assert(declared.get(queued).includes("read_file"), "ordinary tools remain");
  await send(manual);
  await page.getByText(finished.get(manual), { exact: true }).waitFor();
  assert(desktopTools.every((name) => declared.get(manual).includes(name)));
  assert.equal(results[0].status, "opened", JSON.stringify(results[0]));
  assert(results[0].panel_visible);
  await page.getByText("Isolated review fixture.", { exact: true }).waitFor();
  assert.deepEqual(f.errors, []);
  console.log(
    "PASS manual → queued → manual final tool lists and real file display",
  );
} finally {
  releaseStart();
  await app?.close();
  await f.clean();
}
