// Real renderer/main and Rust, with a scratch-only SDK loopback transport.
// Refuses a normal production sidecar before supplying the fake credential.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import {
  cp,
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  realpath,
  symlink,
  writeFile,
} from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { _electron } from "playwright-core";
import { settingsSection, settingsSurface } from "./settings-navigation.mjs";

const option = (name) => {
  const at = process.argv.indexOf(name);
  return at < 0 ? undefined : process.argv[at + 1];
};
const fixtureBin = option("--fixture-sidecar");
assert(
  path.isAbsolute(fixtureBin ?? ""),
  "explicit --fixture-sidecar required",
);
assert(
  path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""),
  "isolated CBA_QA_TMPDIR required",
);
assert.equal(
  execFileSync(fixtureBin, ["--qa-image-fixture-identity"], {
    encoding: "utf8",
    timeout: 10000,
  }).trim(),
  "cba-image-loopback-test-only",
);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const root = await mkdtemp(path.join(process.env.CBA_QA_TMPDIR, "cba-images-"));
const f = {
  root,
  home: path.join(root, "home"),
  repo: path.join(root, "image-project"),
  userData: path.join(root, "app-state"),
};
for (const dir of [f.repo, f.userData, path.join(f.home, ".cba")])
  await mkdir(dir, { recursive: true });
await writeFile(
  path.join(f.home, ".cba", "settings.json"),
  JSON.stringify({ schema_version: 1, ui: { language: "zh-Hans" } }),
);
f.env = {
  PATH: process.env.PATH,
  HOME: f.home,
  USERPROFILE: f.home,
  LOCALAPPDATA: f.home,
  APPDATA: f.userData,
  XDG_DATA_HOME: f.home,
  XDG_CONFIG_HOME: f.userData,
  TMPDIR: root,
  LANG: "en_US.UTF-8",
  TERM: "xterm-256color",
  NO_PROXY: "127.0.0.1",
  no_proxy: "127.0.0.1",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_CONFIG_GLOBAL: path.join(root, "no-global-git-config"),
  GIT_TERMINAL_PROMPT: "0",
};
const artifacts = option("--artifacts") ?? path.join(f.root, "evidence");
assert(path.isAbsolute(artifacts));
await mkdir(artifacts, { recursive: true });
const observations = [],
  results = [],
  errors = [];
let failure = null;
const response = createServer(async (req, res) => {
  try {
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    assert.equal(req.method, "POST");
    assert.equal(req.url, "/v1/responses");
    assert.equal(
      req.headers.authorization,
      "Bearer cba-image-fixture-not-a-secret",
    );
    const chunks = [];
    let size = 0;
    for await (const chunk of req) {
      size += chunk.length;
      assert(size < 16 * 1024 * 1024);
      chunks.push(chunk);
    }
    const body = JSON.parse(Buffer.concat(chunks).toString());
    assert.equal(body.model, "gpt-5.4");
    const parts = (body.input ?? []).flatMap((item) =>
      Array.isArray(item.content) ? item.content : [],
    );
    const texts = (body.input ?? [])
      .filter((item) => item.role === "user")
      .map((item) =>
        typeof item.content === "string"
          ? item.content
          : (item.content ?? [])
              .filter((part) => part.type === "input_text")
              .map((part) => part.text)
              .join("\n"),
      );
    const images = parts.filter((part) => part.type === "input_image");
    for (const image of images)
      assert(
        /^data:image\/(png|jpeg);base64,[A-Za-z0-9+/=]+$/.test(image.image_url),
      );
    const compact = texts.some((text) =>
      text.includes("CONTEXT CHECKPOINT COMPACTION"),
    );
    observations.push({
      number: observations.length + 1,
      bytes: size,
      images: images.length,
      user: texts.at(-1) ?? "",
      compact,
      failure,
    });
    if (failure) {
      const code = failure;
      failure = null;
      res.writeHead(code, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          error: {
            message: "Synthetic bounded response failure",
            type: "invalid_request_error",
            code: "fixture_rejected",
          },
        }),
      );
      return;
    }
    const answer = compact
      ? "Checkpoint: synthetic image test completed. Preserve future user instructions."
      : `Image fixture response ${observations.length}.`;
    const output = [
      {
        id: "message-" + observations.length,
        type: "message",
        role: "assistant",
        status: "completed",
        content: [{ type: "output_text", text: answer, annotations: [] }],
      },
    ];
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    res.write(
      "data: " +
        JSON.stringify({
          type: "response.output_text.delta",
          output_index: 0,
          content_index: 0,
          item_id: output[0].id,
          delta: answer,
        }) +
        "\n\n",
    );
    res.end(
      "data: " +
        JSON.stringify({
          type: "response.completed",
          response: {
            id: "response-" + observations.length,
            status: "completed",
            model: "gpt-5.4",
            output,
            usage: { input_tokens: 100, output_tokens: 20, total_tokens: 120 },
          },
        }) +
        "\n\n",
    );
  } catch (e) {
    errors.push(e.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});
await new Promise((resolve) => response.listen(0, "127.0.0.1", resolve));
const sdkBase = `http://127.0.0.1:${response.address().port}/v1/`;
const cfg = {
  permissions: { mode: "ask", include_temp: false },
  models: {
    default_profile: "fixture",
    services: {
      openai: {
        backend: "openai_sdk",
        auth: { type: "bearer_env", variable: "CBA_QA_OPENAI_KEY" },
      },
    },
    profiles: {
      fixture: {
        service: "openai",
        model: "gpt-5.4",
        protocol: "responses",
        context_window_tokens: 65536,
        max_output_tokens: 1024,
        output_reserve_tokens: 1024,
        compact_threshold_tokens: 20000,
        connect_timeout_seconds: 4,
        wait_notice_seconds: 5,
        read_timeout_seconds: 15,
        request_deadline_seconds: 20,
      },
    },
  },
};
await writeFile(path.join(f.home, ".cba", "config.json"), JSON.stringify(cfg));
const shell = path.join(f.root, "desktop");
await mkdir(path.join(shell, "resources", "bin"), { recursive: true });
await cp(path.join(desktop, "dist"), path.join(shell, "dist"), {
  recursive: true,
});
await cp(path.join(desktop, "assets"), path.join(shell, "assets"), {
  recursive: true,
});
await writeFile(
  path.join(shell, "package.json"),
  JSON.stringify({ name: "cba-image-fixture", main: "dist/main.cjs" }),
);
await symlink(
  path.join(desktop, "node_modules"),
  path.join(shell, "node_modules"),
);
await symlink(
  await realpath(fixtureBin),
  path.join(shell, "resources", "bin", "codebase-agent"),
);
let app, page;
const by = (id) => page.getByTestId(id);
const input = () => by("composer-input");
const until = async (fn, label, limit = 25000) => {
  const end = Date.now() + limit;
  while (Date.now() < end) {
    if (await fn()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw Error("Timed out: " + label);
};
const mark = (name) => {
  results.push(name);
  console.log("PASS", name);
};
const launch = async () => {
  app = await _electron.launch({
    args: [shell, "--user-data-dir=" + f.userData],
    env: {
      ...f.env,
      CBA_QA_OPENAI_KEY: "cba-image-fixture-not-a-secret",
      CBA_IMAGES_QA_LOOPBACK_BASE: sdkBase,
    },
    cwd: f.repo,
    timeout: 25000,
  });
  page = await app.firstWindow();
  page.setDefaultTimeout(18000);
  page.on("pageerror", (error) => errors.push(error.message));
  await app.evaluate(({ dialog }, repo) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [repo],
    });
  }, f.repo);
};
const endTurn = async (count) => {
  await until(() => observations.length >= count, "local wire request");
  await until(
    async () =>
      (await by("release-session").isVisible()) &&
      (await by("release-session").isEnabled()),
    "real terminal event",
  );
};
const sendText = async (text) => {
  const count = observations.length + 1;
  await input().fill(text);
  await input().press("Enter");
  await endTurn(count);
  return observations.at(-1);
};
const readyImages = () => page.locator(".image-draft-tile > img");
const pick = async (file) => {
  await app.evaluate(({ dialog }, file) => {
    dialog.showOpenDialog = async () => ({
      canceled: false,
      filePaths: [file],
    });
  }, file);
  await by("composer-add").click();
  await by("composer-images-pick").click();
  await until(
    async () => (await readyImages().count()) > 0,
    "prepared thumbnail",
  );
};
const imageRecords = async () => {
  const root = path.join(f.home, ".cba", "threads");
  const rows = [];
  for (const shard of await readdir(root, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const name of await readdir(path.join(root, shard.name))) {
      if (!name.endsWith(".jsonl")) continue;
      const text = await readFile(path.join(root, shard.name, name), "utf8");
      assert(!text.includes("data:image/"));
      const lines = text.trim().split("\n").map(JSON.parse);
      rows.push(
        ...lines.filter(
          (row) =>
            row.event === "image_user_message_submitted" &&
            row.image_attachments?.length,
        ),
      );
    }
  }
  return rows;
};
try {
  await launch();
  await by("project-open").click();
  await input().waitFor();
  const synthetic = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 3840;
    canvas.height = 2160;
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = "#162941";
    ctx.font = "28px monospace";
    for (let row = 0; row < 50; row++)
      ctx.fillText(
        `Synthetic 4K image: row ${row} ABC xyz 0123456789`,
        36,
        50 + row * 40,
      );
    ctx.fillStyle = "#e25837";
    ctx.fillRect(2200, 500, 1200, 1200);
    return canvas.toDataURL("image/png");
  });
  const file = path.join(f.root, "synthetic-4k.png");
  await writeFile(file, Buffer.from(synthetic.split(",")[1], "base64"));
  await pick(file);
  await input().fill("QA image with text");
  await page.screenshot({
    path: path.join(artifacts, "wide-ready-images.png"),
  });
  const firstCount = observations.length + 1;
  await input().press("Enter");
  await endTurn(firstCount);
  assert.equal(observations.at(-1).images, 1);
  await until(
    async () => (await readyImages().count()) === 0,
    "durable receipt consumed only submitted image",
  );
  const firstRecords = await imageRecords();
  assert.equal(firstRecords.length, 1);
  assert(firstRecords[0].image_attachments[0].width <= 2048);
  assert(firstRecords[0].image_attachments[0].byte_len <= 512 * 1024);
  mark(
    "native file selection → bounded 4K preparation → real Rust image request and metadata-only durable receipt",
  );
  for (const text of ["QA text follow-up one", "QA text follow-up two"])
    assert.equal((await sendText(text)).images, 0);
  mark("two later text turns do not resend the historical image");
  await page
    .getByTestId("history-image")
    .first()
    .getByRole("button", { name: /查看|View/ })
    .click();
  await page.locator(".history-image-preview").waitFor();
  await page.locator(".history-image-preview").first().scrollIntoViewIfNeeded();
  await page.screenshot({
    path: path.join(artifacts, "wide-history-preview.png"),
  });
  assert.equal(
    observations.length,
    firstCount + 2,
    "viewing history does not sample model",
  );
  await by("history-image-reattach").first().click();
  await until(
    async () => (await readyImages().count()) === 1,
    "explicit history reattach",
  );
  assert.equal(await input().inputValue(), "");
  const pureCount = observations.length + 1;
  await input().press("Enter");
  await endTurn(pureCount);
  assert.equal(observations.at(-1).images, 1);
  mark(
    "history image is fetched on demand; explicit reattachment and image-only Enter work",
  );
  await by("release-session").click();
  await app.close();
  app = undefined;
  await launch();
  await input().waitFor();
  assert.equal((await sendText("QA after cold reopen")).images, 0);
  assert((await by("history-image").count()) >= 2);
  mark(
    "cold reopen retains image history without automatic reattachment or retransmission",
  );
  // Chromium paste ingress, without reading or replacing the user's OS clipboard.
  await input().evaluate((element, data) => {
    const bytes = Uint8Array.from(atob(data.split(",")[1]), (c) =>
      c.charCodeAt(0),
    );
    const clipboardData = new DataTransfer();
    clipboardData.items.add(
      new File([bytes], "pasted.png", { type: "image/png" }),
    );
    element.dispatchEvent(
      new ClipboardEvent("paste", {
        bubbles: true,
        cancelable: true,
        clipboardData,
      }),
    );
  }, synthetic);
  await until(
    async () => (await readyImages().count()) === 1,
    "image paste event ingress",
  );
  failure = 413;
  const failedCount = observations.length + 1;
  await input().fill("QA one bounded 413");
  await input().press("Enter");
  await endTurn(failedCount);
  assert.equal(observations.at(-1).failure, 413);
  assert.equal(observations.at(-1).images, 1);
  await page.getByText(/模型服务拒绝了过大的请求/).waitFor();
  await page.screenshot({
    path: path.join(artifacts, "request-too-large-recovery.png"),
  });
  assert.equal((await sendText("QA recover after 413")).images, 0);
  mark(
    "Chromium image paste ingress and request 413 leave the same conversation usable for text",
  );
  const beforeBad = observations.length;
  await input().evaluate((element) => {
    const data = new DataTransfer();
    data.items.add(new File(["invalid PNG"], "bad.png", { type: "image/png" }));
    element.dispatchEvent(
      new DragEvent("drop", {
        bubbles: true,
        cancelable: true,
        dataTransfer: data,
      }),
    );
  });
  await page.locator(".image-draft-error").waitFor();
  assert.equal(observations.length, beforeBad);
  await page.getByRole("button", { name: "移除图片 1", exact: true }).click();
  const untouchedPaste = await input().evaluate((element) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "QA text paste");
    const event = new ClipboardEvent("paste", {
      bubbles: true,
      cancelable: true,
      clipboardData,
    });
    element.dispatchEvent(event);
    return !event.defaultPrevented;
  });
  assert(untouchedPaste, "pure-text paste retains the browser's default path");
  await input().focus();
  await page.keyboard.insertText("QA text paste");
  assert.equal(await input().inputValue(), "QA text paste");
  await input().press("Enter");
  await endTurn(beforeBad + 1);
  assert.equal(observations.at(-1).images, 0);
  mark(
    "malformed actual File drop is recoverable; pure-text paste is not cancelled and ordinary text input remains usable",
  );
  failure = 413;
  const failedCompact = observations.length;
  await input().fill("/compact");
  await input().press("Enter");
  await endTurn(failedCompact + 1);
  assert(observations.at(-1).compact);
  assert.equal(observations.at(-1).images, 0);
  assert.equal((await sendText("QA after failed compact")).images, 0);
  mark(
    "failed compaction preserves a usable conversation and does not retransmit historical images",
  );
  const beforeCompact = observations.length;
  await input().fill("/compact");
  await input().press("Enter");
  await endTurn(beforeCompact + 1);
  assert(observations.at(-1).compact);
  assert.equal(observations.at(-1).images, 0);
  assert.equal((await sendText("QA after compact")).images, 0);
  mark(
    "explicit compaction and its following turn do not re-upload old images",
  );
  await pick(file);
  const originRow = await page
    .locator(".thread-row[aria-current='page']")
    .getAttribute("data-testid");
  await by("new-thread").click();
  assert.equal(await readyImages().count(), 0);
  await input().fill("Unsent other conversation draft");
  await by(originRow).click();
  await until(
    async () => (await readyImages().count()) === 1,
    "origin attachment after view switch",
  );
  assert.equal(await input().inputValue(), "");
  mark(
    "prepared images remain with the original thread when another draft is selected",
  );
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0].setContentSize(680, 760);
  });
  await page.waitForFunction(() => innerWidth === 680);
  const sidebarToggle = page.getByRole("button", {
    name: "切换侧栏",
    exact: true,
  });
  if ((await sidebarToggle.getAttribute("aria-expanded")) === "true")
    await sidebarToggle.click();
  await input().click();
  await page.waitForFunction(
    () => !document.querySelector(".conversation")?.hasAttribute("inert"),
  );
  await page.screenshot({
    path: path.join(artifacts, "narrow-ready-and-history.png"),
  });
  assert.equal(
    await page
      .locator(".composer")
      .evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
    true,
  );
  await input().fill("/settings");
  await input().press("Enter");
  await settingsSection(page, "桌面外观");
  await settingsSurface(page)
    .getByRole("button", { name: "深色", exact: true })
    .click();
  await by("settings-back").click();
  await settingsSurface(page).waitFor({ state: "hidden" });
  await input().click();
  await page.screenshot({
    path: path.join(artifacts, "narrow-ready-dark.png"),
  });
  // IME composition Enter must not submit; this is event-level, not a native OS IME claim.
  const beforeIme = observations.length;
  await input().evaluate((element) => {
    element.dispatchEvent(
      new CompositionEvent("compositionstart", { bubbles: true }),
    );
    element.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        bubbles: true,
        isComposing: true,
        keyCode: 229,
      }),
    );
    element.dispatchEvent(
      new CompositionEvent("compositionend", { bubbles: true }),
    );
  });
  assert.equal(observations.length, beforeIme);
  assert.equal(await readyImages().count(), 1);
  mark(
    "narrow composer remains within bounds; composition Enter preserves unsent image",
  );
  await page.getByRole("button", { name: "移除图片 1", exact: true }).click();
  assert.equal(await readyImages().count(), 0);
  assert.equal(
    await input().evaluate((element) => document.activeElement === element),
    true,
  );
  const dropPair = () =>
    input().evaluate((element) => {
      const data = new DataTransfer();
      for (const color of ["#245ea8", "#bf6c22"]) {
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 32;
        const context = canvas.getContext("2d");
        context.fillStyle = color;
        context.fillRect(0, 0, 32, 32);
        const bytes = Uint8Array.from(
          atob(canvas.toDataURL("image/png").split(",")[1]),
          (c) => c.charCodeAt(0),
        );
        data.items.add(
          new File([bytes], `${color.slice(1)}.png`, { type: "image/png" }),
        );
      }
      element.dispatchEvent(
        new DragEvent("drop", {
          bubbles: true,
          cancelable: true,
          dataTransfer: data,
        }),
      );
    });
  await dropPair();
  await until(
    async () => (await readyImages().count()) === 2,
    "two actual File drop inputs prepared serially",
  );
  await page.getByRole("button", { name: "移除图片 2", exact: true }).click();
  await page.getByRole("button", { name: "移除图片 1", exact: true }).click();
  assert.equal((await sendText("QA after draft removal")).images, 0);
  mark(
    "actual two-File drop, removal/focus and later text do not leak discarded attachments",
  );
  await dropPair();
  await until(
    async () => (await readyImages().count()) === 2,
    "two reselected files prepared",
  );
  const multi = await sendText("QA two image submission");
  assert.equal(multi.images, 2);
  await until(
    async () => (await readyImages().count()) === 0,
    "both images consumed by matching receipt",
  );
  assert.equal((await imageRecords()).at(-1).image_attachments.length, 2);
  mark(
    "two distinct File-drop images reach one user request and one durable metadata receipt",
  );
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(artifacts, "results.json"),
    JSON.stringify(
      {
        results,
        observations,
        platform: process.platform,
        limitations: [
          "Synthetic local Responses transport, not a paid provider or actual model vision",
          "Mac Electron; OS clipboard was not read or overwritten. Chromium paste event ingress only; native clipboard and IME not verified",
          "IME dispatch regression is not real system candidate selection",
          "Native chooser result prefilled with only the isolated synthetic file",
        ],
      },
      null,
      2,
    ),
  );
  console.log("EVIDENCE", artifacts);
} finally {
  if (app) {
    await app.close().catch(() => {});
  }
  response.closeAllConnections?.();
  await new Promise((resolve) => response.close(resolve));
  // Only this synthetic fixture remains for evidence review; no user paths were read.
  console.log("ISOLATED_FIXTURE", f.root);
}
