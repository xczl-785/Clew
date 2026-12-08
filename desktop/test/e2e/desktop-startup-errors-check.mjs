// Matching Rust and a real Electron main/preload/renderer; no user state or external provider.
import assert from "node:assert/strict";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture, nextQuestion, receipt } from "./fixture.mjs";
import { deadline, peer } from "./sidecar-check.mjs";

assert(path.isAbsolute(process.env.CBA_QA_TMPDIR ?? ""));
// Deliberately put a harmless credential-like word in real error paths.
const staging = path.join(process.env.CBA_QA_TMPDIR, "api-key-diagnostic");
await mkdir(staging, { recursive: true });
process.env.CBA_QA_TMPDIR = staging;
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const bin = path.join(
  desktop,
  "resources/bin",
  process.platform === "win32" ? "codebase-agent.exe" : "codebase-agent",
);
const f = await newFixture();
const children = [];
let app;
const call = (page, method, ...args) =>
  page.evaluate(
    async ([method, args]) => {
      try {
        return { value: await window.cba[method](...args) };
      } catch (error) {
        return { error: error.message };
      }
    },
    [method, args],
  );

async function makeThread(input) {
  const child = peer(bin, ["app-server", "--stdio", "--repo", f.repo], f);
  children.push(child);
  await deadline(child.request("hello", { version: 1 }));
  await deadline(
    child.request("start", { input_id: input, text: nextQuestion }),
  );
  const started = await deadline(
    child.wait((f) => f.kind === "event" && f.event.type === "turn_started"),
  );
  await deadline(
    child.wait((f) => f.kind === "event" && f.event.type === "turn_result"),
  );
  return [started.event.thread, child];
}
async function release(child) {
  await deadline(child.request("close"));
  assert.equal((await deadline(child.exit)).code, 0);
}

try {
  const [held, holder] = await makeThread("held");
  const [broken, formerWriter] = await makeThread("broken");
  assert.notEqual(held, broken);
  await release(formerWriter);
  const data = path.join(f.home, ".cba"),
    threads = path.join(data, "threads");
  const [shard] = await readdir(threads);
  const brokenPermissions = path.join(
    threads,
    shard,
    broken + ".permissions.json",
  );
  const original = await readFile(brokenPermissions, "utf8");
  await writeFile(brokenPermissions, "{invalid synthetic permission metadata");

  const cfg = path.join(data, "config.json");
  const config = JSON.parse(await readFile(cfg, "utf8"));
  config.models.services["missing-env"] = {
    ...config.models.services.qa,
    auth: { type: "bearer_env", variable: "CBA_QA_ABSENT_FIXTURE_KEY" },
  };
  config.models.profiles["missing-env"] = {
    ...config.models.profiles.qa,
    service: "missing-env",
  };
  await writeFile(cfg, JSON.stringify(config));

  for (const locale of ["en", "zh-Hant", "zh-Hans"]) {
    await writeFile(
      path.join(data, "settings.json"),
      JSON.stringify({
        schema_version: 1,
        ui: { language: locale },
      }),
    );
    app = await _electron.launch({
      args: [desktop, "--user-data-dir=" + f.userData],
      cwd: f.repo,
      env: { ...f.env, CODEBASE_AGENT_LANG: locale },
    });
    const page = await app.firstWindow();
    await page.waitForFunction(
      async (repo) =>
        (await window.cba.projects()).some((p) => p.path === repo),
      f.repo,
    );
    const project = (await call(page, "projects")).value.find(
      (p) => p.path === f.repo,
    );
    assert(project);
    const requestsBefore = f.seen.length;
    assert.match(
      (await call(page, "openSession", project.id, held)).error,
      /thread_already_active/,
    );
    assert.match(
      (await call(page, "openSession", project.id, broken)).error,
      /sidecar_disconnected/,
    );
    assert.match(
      (await call(page, "openSession", project.id, undefined, "missing-env"))
        .error,
      /model_credentials_unavailable/,
    );
    assert.equal(
      f.seen.length,
      requestsBefore,
      "any startup error must not sample",
    );
    console.log(
      "PASS",
      locale,
      "real writer conflict, unrelated failure and existing missing-credential handling",
    );
    if (locale === "zh-Hans") {
      const thread = page.getByTestId("thread-" + held).first();
      if (!(await thread.isVisible()))
        await page.getByTestId("project-" + project.id).click();
      await thread.click();
      const composer = page.getByTestId("composer-input");
      const draft = "Keep this draft while the other process holds the writer.";
      await composer.fill(draft);
      await page.getByTestId("send").click();
      const conflict = page.getByTestId("writer-conflict");
      await conflict.waitFor();
      assert.equal(await composer.inputValue(), draft);
      await release(holder);
      await page.getByTestId("send").click();
      await conflict.waitFor({ state: "hidden" });
      await page.getByText(receipt, { exact: true }).waitFor();
      assert.equal(f.seen.filter((r) => r.user === draft).length, 1);
      const facts = (
        await readFile(path.join(threads, shard, held + ".jsonl"), "utf8")
      )
        .trim()
        .split("\n")
        .map(JSON.parse);
      assert.equal(
        facts.filter(
          (record) =>
            record.event === "user_message_submitted" &&
            record.content === draft,
        ).length,
        1,
      );
      assert.deepEqual(
        (await readdir(path.join(threads, shard)))
          .filter((entry) => entry.endsWith(".jsonl"))
          .sort(),
        [held + ".jsonl", broken + ".jsonl"].sort(),
      );
      console.log(
        "PASS",
        "real GUI composer keeps its draft and retries the same thread after release",
      );
    }
    await app.close();
    app = undefined;
  }

  await writeFile(brokenPermissions, original);
  assert.deepEqual(f.errors, []);
} finally {
  if (app) await app.close().catch(() => {});
  await Promise.allSettled(children.map((child) => child.dispose()));
  await f.clean();
}
