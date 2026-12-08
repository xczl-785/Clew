// Real Electron + Rust with the marked, loopback-only Responses QA sidecar.
// Use prepare-user-images-fixture.py on an isolated copy of matching sources.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import {
  cp,
  mkdir,
  readdir,
  readFile,
  rename,
  symlink,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";

const fixtureBin = process.argv[2];
assert(path.isAbsolute(fixtureBin ?? ""), "explicit marked QA binary required");
assert(
  path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""),
  "isolated QA root required",
);
assert.equal(
  execFileSync(fixtureBin, ["--qa-image-fixture-identity"], {
    encoding: "utf8",
    timeout: 10000,
  }).trim(),
  "cba-image-loopback-test-only",
);
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const artifacts = process.env.CBA_QA_ARTIFACTS;
if (artifacts) await mkdir(artifacts, { recursive: true });
const f = await newFixture();
const observations = [],
  errors = [];
let app, page;
const provider = createServer(async (req, res) => {
  try {
    assert.equal(req.socket.remoteAddress, "127.0.0.1");
    assert.equal(req.method, "POST");
    assert.equal(req.url, "/v1/responses");
    assert.equal(req.headers.authorization, "Bearer edit-only-test-secret");
    let body = "";
    for await (const chunk of req) {
      body += chunk;
      assert(body.length < 4 * 1024 * 1024);
    }
    const request = JSON.parse(body);
    assert.equal(request.model, "gpt-5.4");
    const user = request.input
      .filter((item) => item.role === "user")
      .flatMap((item) => (Array.isArray(item.content) ? item.content : []));
    const images = user
      .filter((item) => item.type === "input_image")
      .map((item) => item.image_url);
    const text = user
      .filter((item) => item.type === "input_text")
      .map((item) => item.text)
      .join("\n");
    const title = /Name this code research conversation/.test(
      JSON.stringify(request),
    );
    const answer = title
      ? "Image edit fixture"
      : `Image edit answer ${observations.length + 1}`;
    if (!title) observations.push({ images, text });
    const id = "response-" + (observations.length + (title ? "-title" : ""));
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    res.end(
      "data: " +
        JSON.stringify({
          type: "response.completed",
          response: {
            id,
            status: "completed",
            model: "gpt-5.4",
            output: [
              {
                id: "message-" + id,
                type: "message",
                role: "assistant",
                status: "completed",
                content: [
                  { type: "output_text", text: answer, annotations: [] },
                ],
              },
            ],
            usage: { input_tokens: 12, output_tokens: 4, total_tokens: 16 },
          },
        }) +
        "\n\n",
    );
  } catch (error) {
    errors.push(error.message);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  }
});
try {
  await new Promise((resolve) => provider.listen(0, "127.0.0.1", resolve));
  const shell = path.join(f.root, "edit-image-desktop");
  await mkdir(path.join(shell, "resources", "bin"), { recursive: true });
  await cp(path.join(desktop, "dist"), path.join(shell, "dist"), {
    recursive: true,
  });
  await symlink(path.join(desktop, "assets"), path.join(shell, "assets"));
  await symlink(
    path.join(desktop, "node_modules"),
    path.join(shell, "node_modules"),
  );
  await symlink(
    fixtureBin,
    path.join(shell, "resources", "bin", "codebase-agent"),
  );
  await writeFile(
    path.join(shell, "package.json"),
    JSON.stringify({ name: "edit-image-qa", main: "dist/main.cjs" }),
  );
  const config = {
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
  await writeFile(
    path.join(f.home, ".cba", "config.json"),
    JSON.stringify(config),
  );
  const launch = async () => {
    app = await _electron.launch({
      args: [shell, "--user-data-dir=" + f.userData],
      cwd: f.repo,
      env: {
        ...f.env,
        CBA_QA_OPENAI_KEY: "edit-only-test-secret",
        CBA_IMAGES_QA_LOOPBACK_BASE: `http://127.0.0.1:${provider.address().port}/v1/`,
      },
    });
    page = await app.firstWindow();
    page.setDefaultTimeout(18000);
    await app.evaluate(({ app, BrowserWindow }, profile) => {
      if (app.getPath("userData") !== profile) throw Error("fixture only");
      BrowserWindow.getAllWindows()[0].setContentSize(1110, 800);
    }, f.userData);
  };
  const picker = async (files) => {
    await app.evaluate(({ dialog }, files) => {
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: files,
      });
    }, files);
  };
  const by = (id) => page.getByTestId(id);
  const composer = () => by("composer-input");
  const pasteReady = async (which, count) => {
    const strips = page.getByTestId(which).locator("img");
    await strips.nth(count - 1).waitFor();
    assert.equal(await strips.count(), count);
  };
  await launch();
  await picker([f.repo]);
  await by("project-open").click();
  const colors = ["#c20", "#279", "#ae3", "#f0a"];
  const urls = await page.evaluate(
    (colors) =>
      colors.map((color, index) => {
        const canvas = document.createElement("canvas");
        canvas.width = 64 + index;
        canvas.height = 48;
        const ctx = canvas.getContext("2d");
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        return canvas.toDataURL("image/png");
      }),
    colors,
  );
  const files = urls.map((_, index) =>
    path.join(f.root, `sample-${index}.png`),
  );
  for (const [index, url] of urls.entries())
    await writeFile(files[index], Buffer.from(url.split(",")[1], "base64"));

  await picker(files.slice(0, 2));
  await by("composer-add").click();
  await by("composer-images-pick").click();
  await pasteReady("composer-images", 2);
  await composer().fill("Original text to replace with only pictures");
  await by("send").click();
  await page.getByText("Image edit answer 1", { exact: true }).waitFor();
  await by("stop").waitFor({ state: "detached" });
  assert.equal(observations[0].images.length, 2);

  await normalDraft();
  async function normalDraft() {
    await picker([files[2]]);
    await by("composer-add").click();
    await by("composer-images-pick").click();
    await pasteReady("composer-images", 1);
    await composer().fill("This normal draft must stay separate");
  }
  await by("edit-sent-message").click();
  await by("sent-message-edit-input").waitFor();
  await by("sent-message-edit")
    .locator(".sent-edit-original img")
    .nth(1)
    .waitFor();
  await page.getByRole("button", { name: "移除原图片 1" }).click();
  await picker([files[3]]);
  await by("sent-message-edit")
    .getByRole("button", { name: "添加图片" })
    .click();
  await pasteReady("sent-edit-images", 1);
  await by("sent-message-edit-input").fill("");
  const normalPreview = await by("composer-images")
    .locator("img")
    .getAttribute("src");
  const editPreview = await by("sent-edit-images")
    .locator("img")
    .getAttribute("src");
  assert.notEqual(normalPreview, editPreview);
  if (artifacts)
    await page.screenshot({
      path: path.join(artifacts, "edit-image-retain-add.png"),
    });
  await page.getByRole("button", { name: "修改并重新发送" }).click();
  const sourceRow = page
    .locator(".thread-row")
    .filter({ hasText: "Original text to replace" });
  await by("new-thread").click();
  await sourceRow.click();
  await page.getByText("Image edit answer 2", { exact: true }).waitFor();
  await by("stop").waitFor({ state: "detached" });
  assert.equal(observations.length, 2);
  assert.deepEqual(observations[1].images, [
    observations[0].images[1],
    editPreview,
  ]);
  assert(!observations[1].text.includes("Original text to replace"));
  assert.equal(
    await composer().inputValue(),
    "This normal draft must stay separate",
  );
  assert.equal(
    await by("composer-images").locator("img").getAttribute("src"),
    normalPreview,
  );

  const threads = path.join(f.home, ".cba", "threads");
  const names = await readdir(threads, { recursive: true });
  const journal = names.find((name) => name.endsWith(".jsonl"));
  assert(journal);
  const rows = (await readFile(path.join(threads, journal), "utf8"))
    .trim()
    .split("\n")
    .map(JSON.parse);
  const original = rows.find(
    (row) => row.event === "image_user_message_submitted",
  );
  const replacement = rows.find((row) => row.event === "input_replacement");
  assert.equal(original.image_attachments.length, 2);
  assert.equal(replacement.image_attachments.length, 2);
  assert.equal(replacement.content, "");
  assert.equal(
    replacement.image_attachments[0].id,
    original.image_attachments[1].id,
  );
  const removed = original.image_attachments[0].id;
  const unavailable = replacement.image_attachments[1].id;
  const blob = (id) =>
    path.join(
      threads,
      names.find(
        (name) => path.basename(name) === id && name.includes(".images"),
      ),
    );
  assert(
    (await readFile(blob(removed))).length > 0,
    "historic original blob is still preserved",
  );
  await app.close();
  app = undefined;
  const missing = blob(unavailable);
  await rename(missing, missing + ".qa-held");
  await launch();
  await page.getByText("Image edit answer 2", { exact: true }).waitFor();
  await by("edit-sent-message").click();
  await by("sent-message-edit-input").waitFor();
  assert.equal(await by("sent-message-edit-input").inputValue(), "");
  await by("sent-message-edit")
    .getByText(/有原图片已不可读取/)
    .waitFor();
  assert(
    await page.getByRole("button", { name: "修改并重新发送" }).isDisabled(),
  );
  assert.equal(observations.length, 2);
  await page.getByRole("button", { name: "取消编辑" }).click();
  assert.deepEqual(errors, []);
  console.log(
    JSON.stringify({
      passed: true,
      scenario:
        "retain-remove-add-pure-image-edit,isolated-composer,missing-blob",
    }),
  );
} finally {
  await app?.close();
  provider.closeAllConnections?.();
  await new Promise((resolve) => provider.close(resolve));
  await f.clean();
}
