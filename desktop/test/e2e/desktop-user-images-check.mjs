// Real renderer/main and Rust, with a scratch-only SDK loopback transport.
// Refuses a normal production sidecar before supplying the fake credential.
import { releaseSession, releaseState } from "./thread-menu.mjs";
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
  rename,
  rm,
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
const fixtureModel = option("--model") ?? "gpt-5.4";
const captureOnly = process.argv.includes("--capture-only");
const attachmentsOnly = process.argv.includes("--attachments-only");
const idleImagesOnly = process.argv.includes("--idle-image-capability-only");
assert(
  [captureOnly, idleImagesOnly, attachmentsOnly].filter(Boolean).length <= 1,
  "choose one focused fixture",
);
assert(
  path.isAbsolute(fixtureBin ?? ""),
  "explicit --fixture-sidecar required",
);
assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "isolated CLEW_QA_TMPDIR required",
);
assert.equal(
  execFileSync(fixtureBin, ["--qa-image-fixture-identity"], {
    encoding: "utf8",
    timeout: 10000,
  }).trim(),
  "cba-image-loopback-test-only",
);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const root = await mkdtemp(
  path.join(process.env.CLEW_QA_TMPDIR, "cba-images-"),
);
const f = {
  root,
  home: path.join(root, "home"),
  repo: path.join(root, "image-project"),
  userData: path.join(root, "app-state"),
};
for (const dir of [f.repo, f.userData, path.join(f.home, ".clew")])
  await mkdir(dir, { recursive: true });
await writeFile(
  path.join(f.home, ".clew", "settings.json"),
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
// Same production tool-image path, but only a synthetic ordinary local preview.
const guest = createServer((_req, res) => {
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(
    `<!doctype html><title>Image capability fixture</title>
      <style>html,body{margin:0;background:#fff}
      canvas{position:fixed;inset:0;width:100vw;height:100vh}
      main{position:relative}</style>
      <canvas width="120" height="120"></canvas>
      <main><button>Next frame</button>
        <input type="range" aria-label="Animation frame" min="0" max="120">
        <select aria-label="Camera"><option>Overview</option><option>Details</option></select>
      </main>
      <script>
        const view=document.querySelector("canvas").getContext("2d");
        const draw=(background,marker)=>{
          view.fillStyle=background;view.fillRect(0,0,120,120);
          view.fillStyle=marker;view.fillRect(34,34,50,50);
        };
        draw("#d00","#f80");
        document.querySelector("button").addEventListener("click",()=>draw("#04c","#08f"));
      </script>`,
  );
});
await new Promise((r) => guest.listen(0, "127.0.0.1", r));
const guestOrigin = `http://127.0.0.1:${guest.address().port}`;
const captureQuestion = "检查项目页面的排版和视觉效果。";
let captureStep = 0,
  captureTab,
  frameRef;
const receivedFrames = [];
async function captureOutput(body) {
  const spec = body.tools.find((t) => t.name === "browser_control");
  assert(spec.parameters.properties.action.enum.includes("screenshot"));
  const outputs = body.input.filter((x) => x.type === "function_call_output");
  const last = outputs.at(-1);
  const receipt =
    last &&
    (typeof last.output === "string"
      ? JSON.parse(last.output)
      : JSON.parse(last.output.find((x) => x.type === "input_text").text));
  let name, args;
  if (captureStep === 0) {
    name = "open_in_clew";
    args = { kind: "web", url: guestOrigin + "/", presentation: "show" };
  } else if (captureStep === 1) {
    assert.equal(receipt.status, "opened", JSON.stringify(receipt));
    captureTab = receipt.tab_id;
    assert(typeof captureTab === "string");
    if (!receipt.panel_visible) {
      console.log("Initial presentation receipt", JSON.stringify(receipt));
      if (!(await by("right-workspace").isVisible()))
        await by("right-workspace-toggle").click({ timeout: 4000 });
      const tab = page.locator(
        "[data-workspace-tab-id=" + JSON.stringify(captureTab) + "]",
      );
      await tab.click({ timeout: 4000 });
      await by("right-workspace").waitFor({ state: "visible", timeout: 4000 });
    }
    await until(
      () =>
        app.evaluate(
          ({ webContents }, url) =>
            webContents
              .getAllWebContents()
              .some((w) => w.getURL() === url && !w.isLoading()),
          guestOrigin + "/",
        ),
      "real Guest ready",
    );
    name = "browser_control";
    args = { action: "observe", tab: captureTab };
  } else if (captureStep === 2) {
    assert.equal(receipt.status, "observed");
    frameRef = receipt.controls.find(
      (x) => x.label === "Next frame",
    )?.reference;
    assert(Number.isInteger(frameRef));
    name = "browser_control";
    args = { action: "screenshot" };
  } else if (captureStep === 4) {
    assert.equal(receipt.status, "action_issued");
    // Screenshot production capture hides the active pointer overlay itself.
    // The current control session keeps that overlay until pause/end, so do
    // not wait for its removal while the provider is holding the turn open.
    name = "browser_control";
    args = { action: "screenshot" };
  } else {
    assert.equal(receipt.status, "captured", JSON.stringify(receipt));
    const sourceCall = body.input.find(
      (entry) =>
        entry.type === "function_call" && entry.call_id === last.call_id,
    );
    assert.equal(sourceCall?.name, "browser_control");
    assert.equal(JSON.parse(sourceCall.arguments).action, "screenshot");
    assert(Array.isArray(last.output), "capture receipt without typed image");
    const images = last.output.filter((x) => x.type === "input_image");
    assert.equal(images.length, 1);
    assert.match(images[0].image_url, /^data:image\/png;base64,/);
    const pixels = await app.evaluate(({ nativeImage }, url) => {
      const image = nativeImage.createFromDataURL(url),
        bytes = image.toBitmap();
      return {
        size: image.getSize(),
        center: [
          ...bytes.subarray(
            Math.floor(image.getSize().height / 2) * image.getSize().width * 4 +
              Math.floor(image.getSize().width / 2) * 4,
            Math.floor(image.getSize().height / 2) * image.getSize().width * 4 +
              Math.floor(image.getSize().width / 2) * 4 +
              4,
          ),
        ],
      };
    }, images[0].image_url);
    assert(pixels.size.width > 0 && pixels.size.height > 0);
    // Native capture color management is not an exact CSS-byte round trip.
    const first = captureStep === 3;
    assert(first || captureStep === 5);
    const expected = first ? pixels.center[2] : pixels.center[0];
    const other = first ? pixels.center[0] : pixels.center[2];
    assert(expected > other + 100, JSON.stringify(pixels));
    assert.equal(pixels.center[3], 255);
    const viewport = await app.evaluate(({ BrowserWindow }, url) => {
      const win = BrowserWindow.getAllWindows()[0];
      return win.contentView.children
        .find((v) => v.webContents?.getURL() === url)
        .getBounds();
    }, guestOrigin + "/");
    assert(
      Math.abs(
        pixels.size.width / pixels.size.height -
          viewport.width / viewport.height,
      ) < 0.02,
    );
    assert(pixels.size.width <= 1024 && pixels.size.height <= 1024);
    assert(
      !body.input.some(
        (x) =>
          x.role === "user" &&
          Array.isArray(x.content) &&
          x.content.some((p) => p.type === "input_image"),
      ),
    );
    assert(!receivedFrames.some((frame) => frame.call_id === last.call_id));
    receivedFrames.push({ call_id: last.call_id, ...pixels });
    if (!first) return null;
    name = "browser_control";
    args = { action: "click", reference: frameRef };
  }
  captureStep++;
  return [
    {
      type: "function_call",
      id: "fc-capture-" + captureStep,
      call_id: "capture-" + captureStep,
      status: "completed",
      name,
      arguments: JSON.stringify(args),
    },
  ];
}
const compactPrompt = (
  await readFile(path.join(desktop, "../src/prompts/compact.md"), "utf8")
).trim();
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
    assert.equal(body.model, fixtureModel);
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
    const compact = texts.some((text) => text === compactPrompt);
    const title = /Name this code research conversation/.test(
      JSON.stringify(body),
    );
    if (!title)
      observations.push({
        number: observations.length + 1,
        bytes: size,
        images: images.length,
        user: texts.at(-1) ?? "",
        compact,
        failure,
      });
    if (failure && !title) {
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
    const answer = title
      ? JSON.stringify({ title: "Image fixture session" })
      : compact
        ? "Checkpoint: synthetic image test completed. Preserve future user instructions."
        : `Image fixture response ${observations.length}.`;
    let output = [
      {
        id: "message-" + observations.length,
        type: "message",
        role: "assistant",
        status: "completed",
        content: [{ type: "output_text", text: answer, annotations: [] }],
      },
    ];
    const capture =
      !title && texts.at(-1) === captureQuestion
        ? await captureOutput(body)
        : null;
    if (capture) output = capture;
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    if (!capture)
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
            model: fixtureModel,
            output,
            usage: { input_tokens: 100, output_tokens: 20, total_tokens: 120 },
          },
        }) +
        "\n\n",
    );
  } catch (e) {
    errors.push(e.message);
    console.error("fixture request failed", e);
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
        auth: { type: "bearer_env", variable: "CLEW_QA_OPENAI_KEY" },
      },
    },
    profiles: {
      fixture: {
        service: "openai",
        model: fixtureModel,
        protocol: "responses",
        ...(idleImagesOnly ? { image_input: "disabled" } : {}),
        context_window_tokens: 65536,
        max_output_tokens: 1024,
        output_reserve_tokens: 1024,
        compact_threshold_tokens: 45000,
        connect_timeout_seconds: 4,
        wait_notice_seconds: 5,
        read_timeout_seconds: 15,
        request_deadline_seconds: 20,
      },
    },
  },
};
await writeFile(path.join(f.home, ".clew", "config.json"), JSON.stringify(cfg));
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
  path.join(shell, "resources", "bin", "clew"),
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
      CLEW_QA_OPENAI_KEY: "cba-image-fixture-not-a-secret",
      CLEW_IMAGES_QA_LOOPBACK_BASE: sdkBase,
      CLEW_QA_CONTROL_FOREGROUND: "1",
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
    () => releaseState(page, "ready").isVisible(),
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
const historyViewer = () => by("history-image-viewer");
const viewerImage = () => by("history-image-viewer-image");
const thumbImage = (thumb) => thumb.locator(".history-image-thumbnail");
const waitPixels = async (locator, label, expected) => {
  await locator.waitFor();
  await until(
    async () =>
      locator.evaluate(
        (img, width) =>
          img.complete &&
          img.naturalWidth > 0 &&
          (width === null || img.naturalWidth === width),
        expected ?? null,
      ),
    label,
  );
};
const scrollPosition = () =>
  page.locator(".timeline").evaluate((el) => el.scrollTop);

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
const threadRecords = async () => {
  const root = path.join(f.home, ".clew", "threads");
  const rows = [];
  for (const shard of await readdir(root, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const name of await readdir(path.join(root, shard.name))) {
      if (!name.endsWith(".jsonl")) continue;
      const text = await readFile(path.join(root, shard.name, name), "utf8");
      assert(!text.includes("data:image/"));
      const lines = text.trim().split("\n").map(JSON.parse);
      rows.push(...lines);
    }
  }
  return rows;
};
const imageRecords = async () =>
  (await threadRecords()).filter(
    (row) =>
      row.event === "image_user_message_submitted" &&
      row.image_attachments?.length,
  );
async function runCapture() {
  await app.evaluate(({ BrowserWindow }) => {
    const win = BrowserWindow.getAllWindows()[0];
    win.setContentSize(1320, 840);
    win.isFocused = () => true;
  });
  await input().fill("");
  await sendText(captureQuestion);
  await until(
    () => receivedFrames.length === 2,
    "received both actual tool PNG frames",
  );
  await endTurn(observations.length);
  await imageRecords(); // no data:image in durable history
  await writeFile(
    path.join(artifacts, "browser-current-frames.json"),
    JSON.stringify(receivedFrames, null, 2),
  );
  mark(
    "two real Canvas frames reach original typed function_call_output after an ordinary Guest action",
  );
}
async function runIdleImageCapabilityChecks() {
  const configPath = path.join(f.home, ".clew", "config.json");
  const setImageInput = async (imageInput) => {
    const next = JSON.parse(await readFile(configPath, "utf8"));
    next.models.profiles.fixture.image_input = imageInput;
    await writeFile(configPath + ".next", JSON.stringify(next));
    await rename(configPath + ".next", configPath);
  };
  const file = path.join(f.root, "idle-capability.png");
  const png = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 16;
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "#457acb";
    ctx.fillRect(0, 0, 16, 16);
    return canvas.toDataURL("image/png").split(",")[1];
  });
  await writeFile(file, Buffer.from(png, "base64"));

  await pick(file);
  await page.getByText(/尚未支持用户图片/).waitFor();
  await input().press("Enter");
  assert.equal(observations.length, 0);
  await page.getByRole("button", { name: "移除图片 1" }).click();

  assert.equal((await sendText("QA attach while disabled")).images, 0);
  const originalTurn = (await threadRecords()).find(
    (row) => row.event === "turn_started",
  );
  const session = originalTurn?.session_id;
  assert(session, "fixture must exercise an already open session");
  await setImageInput("enabled");
  await pick(file);
  assert.equal((await sendText("QA enabled on same connection")).images, 1);
  assert.equal(await readyImages().count(), 0);

  await setImageInput("disabled");
  await pick(file);
  const beforeRejected = observations.length;
  const rejectedText = "QA disabled on same connection, then restored";
  await input().fill(rejectedText);
  await input().press("Enter");
  await page.getByText(/当前模型不支持这些图片/).waitFor();
  // Failed attachment groups are held intact until the user restores them.
  await by("queue-restore").click();
  await until(
    async () =>
      (await readyImages().count()) === 1 &&
      (await input().inputValue()) === rejectedText,
    "rejected image and text return to the editable draft",
  );
  assert.equal(observations.length, beforeRejected);
  await setImageInput("enabled");
  assert.equal((await sendText(rejectedText)).images, 1);
  assert.equal(
    (await sendText("QA later text never reuploads old images")).images,
    0,
  );
  const records = await imageRecords();
  assert.equal(records.length, 2);
  assert(records.every((record) => record.session_id === session));
  mark(
    "open session permits fresh enabling, rejects fresh disabling without wire, and recovers the same attachment without resending old pixels",
  );
}
async function runAttachmentChecks() {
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
  const firstThumb = by("history-image").first();
  await firstThumb.scrollIntoViewIfNeeded();
  await waitPixels(thumbImage(firstThumb), "tiny history derivative");
  assert(
    (await thumbImage(firstThumb).evaluate((img) => img.naturalWidth)) <= 160,
  );
  assert.equal(await historyViewer().isVisible(), false);
  const position = await by("history-image-strip")
    .first()
    .evaluate((strip) => {
      const outer = strip.getBoundingClientRect();
      const text = strip
        .closest("[data-transcript-entry]")
        .querySelector(".message.user")
        .getBoundingClientRect();
      const icon = strip.querySelector("button").getBoundingClientRect();
      return {
        above: icon.bottom <= text.top + 1,
        alignedRight: Math.abs(icon.right - text.right) <= 2,
        width: icon.width,
        stripRight: outer.right,
      };
    });
  assert(position.above && position.alignedRight, JSON.stringify(position));
  assert(
    position.width >= 77 && position.width <= 82,
    JSON.stringify(position),
  );
  await page.screenshot({
    path: path.join(artifacts, "wide-history-thumbnails.png"),
  });
  await firstThumb.focus();
  const previousScroll = await scrollPosition();
  // The native button must open the exact scoped gallery using the keyboard too.
  await firstThumb.press("Enter");
  await historyViewer().waitFor();
  await waitPixels(viewerImage(), "full-size normalized viewing", 2048);
  assert.equal(await by("history-image-next").isVisible(), false);
  await by("history-image-zoom-in").click();
  assert.equal(await historyViewer().isVisible(), true);
  await page.screenshot({
    path: path.join(artifacts, "wide-history-preview.png"),
  });
  await page.keyboard.press("Escape");
  await historyViewer().waitFor({ state: "hidden" });
  assert(
    await firstThumb.evaluate((button) => button === document.activeElement),
  );
  assert(Math.abs((await scrollPosition()) - previousScroll) <= 1);
  assert.equal(
    observations.length,
    firstCount + 2,
    "history viewing and closing do not sample model: " +
      JSON.stringify(observations),
  );
  assert.equal(await readyImages().count(), 0);
  await firstThumb.click();
  await historyViewer().waitFor();
  await waitPixels(viewerImage(), "returned to exact selected image");
  const panel = await historyViewer().boundingBox();
  const stage = await by("history-image-stage").boundingBox();
  assert(panel && stage && panel.x > 5);
  const x = panel.x - 5;
  const y = panel.y + 65;
  await page.mouse.move(stage.x + stage.width - 3, stage.y + 70);
  await page.mouse.down();
  await page.mouse.move(x, y, { steps: 4 });
  await page.mouse.up();
  assert.equal(
    await historyViewer().isVisible(),
    true,
    "dragging from inside is not backdrop dismissal",
  );
  await page.mouse.click(x, y);
  await historyViewer().waitFor({ state: "hidden" });
  await firstThumb.click();
  await historyViewer().waitFor();
  await waitPixels(viewerImage(), "viewer is ready for explicit reuse");
  await by("history-image-reattach").click();
  await historyViewer().waitFor({ state: "hidden" });
  await until(
    async () => (await readyImages().count()) === 1,
    "explicit history reattach",
  );
  assert.equal(await input().inputValue(), "");
  assert(
    await input().evaluate((element) => document.activeElement === element),
  );
  const pureCount = observations.length + 1;
  await input().press("Enter");
  await endTurn(pureCount);
  assert.equal(observations.at(-1).images, 1);
  mark(
    "historical tiny image above bubble; exact single gallery, zoom/Esc, same focus/scroll, actual backdrop only, explicit reuse and image-only Enter",
  );
  await releaseSession(page);
  await app.close();
  app = undefined;
  await launch();
  await input().waitFor();
  assert.equal((await sendText("QA after cold reopen")).images, 0);
  assert((await by("history-image").count()) >= 2);
  const reopened = by("history-image").first();
  await reopened.scrollIntoViewIfNeeded();
  await waitPixels(thumbImage(reopened), "cold reopen actual thumbnail");
  assert.equal(await historyViewer().isVisible(), false);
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
  await settingsSection(page, "外观");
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
        canvas.width = color === "#245ea8" ? 32 : 400;
        canvas.height = color === "#245ea8" ? 32 : 1700;
        const context = canvas.getContext("2d");
        context.fillStyle = color;
        context.fillRect(0, 0, canvas.width, canvas.height);
        if (canvas.height > 32) {
          context.fillStyle = "#fff";
          context.fillRect(30, 95, canvas.width - 60, 22);
          context.fillRect(30, canvas.height - 95, canvas.width - 60, 22);
        }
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
  // At this point the same actual window is 680px and in dark mode.
  const latestPair = by("history-image-strip").last();
  const first = latestPair.getByTestId("history-image").first();
  const second = latestPair.getByTestId("history-image").last();
  await first.scrollIntoViewIfNeeded();
  await waitPixels(thumbImage(first), "narrow pair first thumbnail");
  await waitPixels(thumbImage(second), "narrow pair tall thumbnail");
  await page.screenshot({
    path: path.join(artifacts, "narrow-two-thumbnails.png"),
  });
  const countBeforeGallery = observations.length;
  await input().fill("QA main draft must survive preview");
  await first.scrollIntoViewIfNeeded();
  await first.focus();
  const narrowScroll = await scrollPosition();
  await first.press("Enter");
  await waitPixels(viewerImage(), "first image of pair", 32);
  assert.equal(await by("history-image-prev").isEnabled(), false);
  await by("history-image-next").click();
  await waitPixels(viewerImage(), "second image of pair", 400);
  assert.equal(await viewerImage().evaluate((img) => img.naturalHeight), 1700);
  const fit = await viewerImage().boundingBox();
  await by("history-image-zoom-in").click();
  const zoomed = await viewerImage().boundingBox();
  assert(zoomed.height > fit.height, { fit, zoomed });
  assert.equal(await by("history-image-next").isEnabled(), false);
  const tallStage = await by("history-image-stage").boundingBox();
  assert(tallStage);
  await page.mouse.move(
    tallStage.x + tallStage.width / 2,
    tallStage.y + tallStage.height / 2,
  );
  await page.mouse.wheel(0, 260);
  await until(
    async () => by("history-image-stage").evaluate((el) => el.scrollTop > 0),
    "tall image scroll remains usable",
  );
  await page.mouse.click(
    tallStage.x + tallStage.width - 2,
    tallStage.y + tallStage.height / 2,
  );
  assert.equal(
    await historyViewer().isVisible(),
    true,
    "image viewport edge is not backdrop",
  );

  await page.screenshot({
    path: path.join(artifacts, "narrow-gallery-tall.png"),
  });
  await page.keyboard.press("ArrowLeft");
  await waitPixels(
    viewerImage(),
    "keyboard previous does not cross message group",
    32,
  );
  await page.keyboard.press("Escape");
  await historyViewer().waitFor({ state: "hidden" });
  assert(await first.evaluate((button) => button === document.activeElement));
  assert(Math.abs((await scrollPosition()) - narrowScroll) <= 1);
  assert.equal(
    await input().inputValue(),
    "QA main draft must survive preview",
  );
  assert.equal(await readyImages().count(), 0);
  assert.equal(observations.length, countBeforeGallery);
  mark(
    "narrow two-image scoped gallery: fit, zoom/scroll, bounded arrows, Esc and exact unchanged draft/focus/scroll",
  );

  // Simulate loss of just one owned blob, not a malformed conversation or user file.
  const bottom = (await imageRecords()).at(-1).image_attachments[1];
  const roots = path.join(f.home, ".clew", "threads");
  let selected = null;
  for (const shard of await readdir(roots, { withFileTypes: true })) {
    if (!shard.isDirectory()) continue;
    for (const entry of await readdir(path.join(roots, shard.name), {
      withFileTypes: true,
    })) {
      if (!entry.isDirectory() || !entry.name.endsWith(".images")) continue;
      if (
        (await readdir(path.join(roots, shard.name, entry.name))).includes(
          bottom.id,
        )
      )
        selected = path.join(roots, shard.name, entry.name, bottom.id);
    }
  }
  assert(selected);
  const held = selected + ".qa-held";
  await releaseSession(page);
  await app.close();
  app = undefined;
  await rename(selected, held);
  try {
    await launch();
    await input().waitFor();
    const reopenedPair = by("history-image-strip").last();
    const existing = reopenedPair.getByTestId("history-image").first();
    const missing = reopenedPair.getByTestId("history-image").last();
    await missing.scrollIntoViewIfNeeded();
    await waitPixels(
      thumbImage(existing),
      "other thumbnail visible even if a blob is missing",
    );
    await missing.click();
    await historyViewer().waitFor();
    await historyViewer()
      .getByText(/不可用|无法查看|unavailable/i)
      .waitFor();
    assert.equal(await viewerImage().count(), 0);
    assert.equal(await by("history-image-reattach").isEnabled(), false);
    assert.equal(observations.length, countBeforeGallery);
    await page.screenshot({
      path: path.join(artifacts, "missing-image-gallery.png"),
    });
    await by("history-image-close").click();
    await historyViewer().waitFor({ state: "hidden" });
    await reopenedPair.getByTestId("history-image").first().click();
    await waitPixels(
      viewerImage(),
      "missing peer does not break valid full image",
      32,
    );
    await by("history-image-close").click();
    await historyViewer().waitFor({ state: "hidden" });
    assert.equal(
      await input().inputValue(),
      "QA main draft must survive preview",
    );
    assert.equal(observations.length, countBeforeGallery);
  } finally {
    await rename(held, selected);
  }
  mark(
    "cold reopen with one missing blob retains text/draft and unaffected image; all viewing and failures send zero model requests",
  );
}
try {
  await launch();
  await by("project-open").click();
  await input().waitFor();
  if (idleImagesOnly) {
    await runIdleImageCapabilityChecks();
  } else {
    if (!captureOnly) await runAttachmentChecks();
    if (!attachmentsOnly) await runCapture();
  }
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
  await writeFile(
    path.join(artifacts, "diagnostics.json"),
    JSON.stringify(
      { observations, captureStep, receivedFrames, errors },
      null,
      2,
    ),
  );
  if (app) {
    await app.close().catch(() => {});
  }
  guest.closeAllConnections?.();
  await new Promise((resolve) => guest.close(resolve));
  response.closeAllConnections?.();
  await new Promise((resolve) => response.close(resolve));
  if (
    (captureOnly || idleImagesOnly) &&
    option("--artifacts") &&
    path.relative(f.root, artifacts).startsWith(".." + path.sep)
  ) {
    await rm(f.root, { recursive: true, force: true });
  } else {
    // Keep original attachment diagnostics unless expressly running the focused, externally archived fixture.
    console.log("ISOLATED_FIXTURE", f.root);
  }
}
