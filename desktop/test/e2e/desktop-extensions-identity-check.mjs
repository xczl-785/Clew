import assert from "node:assert/strict";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";

function arg(flag) {
  const ix = process.argv.indexOf(flag);
  assert(ix >= 0 && process.argv[ix + 1], "Missing " + flag);
  return path.resolve(process.argv[ix + 1]);
}
// This entry checks the native macOS startup route; native Windows has a separate matrix.
assert.equal(process.platform, "darwin", "This packaged fixture checks macOS");
assert(
  path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""),
  "Set an absolute, isolated CLEW_QA_TMPDIR before running the fixture",
);
const fixtures = arg("--fixtures");
const packaged = arg("--packaged");
const output = arg("--artifacts");
const desktop = path.resolve(fixtures, "../..");
const { _electron } = createRequire(path.join(desktop, "package.json"))(
  "playwright-core",
);
const { newFixture, receipt } = await import(
  pathToFileURL(path.join(fixtures, "fixture.mjs")).href
);
const f = await newFixture();
const root = path.join(f.home, ".clew", "threads");
const configFile = path.join(f.home, ".clew", "config.json");
const skillFile = path.join(
  f.repo,
  ".agents",
  "skills",
  "qa-workflow",
  "SKILL.md",
);
const prompt = "QA validate explicit fixture loading: $qa-workflow";
const evidence = [];
let app, page;
function report(msg, details) {
  evidence.push(msg);
  console.log("PASS", msg, JSON.stringify(details ?? {}));
}
async function wait(test, label, ms = 9000) {
  const start = Date.now();
  while (Date.now() - start < ms) {
    const result = await test();
    if (result) return result;
    await sleep(35);
  }
  throw Error("Timed out: " + label);
}
async function records() {
  const shards = await readdir(root, { withFileTypes: true }).catch((e) => {
    if (e.code === "ENOENT") return [];
    throw e;
  });
  const res = [];
  for (const shard of shards.filter((x) => x.isDirectory())) {
    const dir = path.join(root, shard.name);
    for (const name of await readdir(dir)) {
      if (!name.endsWith(".jsonl")) continue;
      const file = path.join(dir, name);
      const raw = await readFile(file, "utf8");
      // A genuine process may be appending the last line.
      const events = raw
        .slice(0, raw.lastIndexOf("\n") + 1)
        .trim()
        .split("\n")
        .filter(Boolean)
        .map(JSON.parse);
      if (events.length)
        res.push({ dir, file, id: events[0].thread_id, events });
    }
  }
  return res;
}
try {
  await mkdir(output, { recursive: true });
  await readFile(skillFile, "utf8");
  const oldConfig = await readFile(configFile, "utf8");
  assert.equal(JSON.parse(oldConfig).permissions.mode, "ask");
  app = await _electron.launch({
    executablePath: packaged,
    args: ["--user-data-dir=" + f.userData],
    cwd: f.repo,
    timeout: 23000,
    env: { ...f.env, PATH: "/usr/bin:/bin:/usr/sbin:/sbin" },
  });
  page = await app.firstWindow({ timeout: 15000 });
  page.setDefaultTimeout(9000);
  await page.getByTestId("project-open").waitFor();
  const chrome = await page.evaluate(() => ({
    query: new URL(location.href).searchParams.get("cba-window"),
    marker: document.documentElement.getAttribute("data-cba-window-chrome"),
  }));
  assert.deepEqual(chrome, { query: null, marker: null });
  console.log("NATIVE_MAC_CHROME", JSON.stringify(chrome));

  await app.evaluate(({ dialog }, dir) => {
    dialog.showOpenDialog = async () => ({ filePaths: [dir], canceled: false });
  }, f.repo);
  const by = (id) => page.getByTestId(id);
  const input = by("composer-input");
  const skills = page.getByRole("dialog", { name: "技能" });
  const agents = page.getByRole("dialog", { name: "子代理" });
  const focus = (item) => item.evaluate((el) => el === document.activeElement);
  const shot = (label) =>
    page.screenshot({
      path: path.join(output, label + ".png"),
      animations: "disabled",
    });
  async function type(text) {
    await input.focus();
    await page.keyboard.press(
      process.platform === "darwin" ? "Meta+a" : "Control+a",
    );
    await page.keyboard.insertText(text);
    await wait(
      async () => (await input.inputValue()) === text,
      "actual keyboard draft",
    );
  }
  async function sendAndRead(excluded = new Set()) {
    await by("send").click();
    await page.getByText(receipt, { exact: true }).first().waitFor();
    return wait(
      async () =>
        (await records()).find(
          (x) =>
            !excluded.has(x.id) &&
            x.events.some((e) => e.event === "skill_contexts") &&
            x.events.some(
              (e) =>
                e.event === "assistant_message_committed" &&
                e.content === receipt,
            ),
        ),
      "real independent root and durable SkillContexts",
    );
  }
  await by("project-open").click();
  await input.waitFor();
  assert.equal(await by("skills").count(), 0);
  assert.equal(await by("child-agents").count(), 0);
  assert.equal(await by("thread-agents").count(), 0);
  await type("QA validate explicit fixture loading: ");
  await by("composer-add").click();
  await by("composer-skills").click();
  const insert = skills.getByRole("button", {
    name: "插入 $qa-workflow",
    exact: true,
  });
  await insert.waitFor();
  await shot("01-project-skill-can-insert");
  await insert.click();
  await skills.waitFor({ state: "hidden" });
  assert.equal((await input.inputValue()).trimEnd(), prompt);
  await wait(
    () => focus(input),
    "skill insertion returns to existing composer",
  );
  assert.equal(f.seen.length, 0);
  assert.equal((await records()).length, 0);
  assert.equal(await readFile(configFile, "utf8"), oldConfig);
  await shot("02-draft-only-after-activation");
  report(
    "Unique project skill from plus changes only the unsent current draft and restores focus (no execution or new thread)",
  );
  // The same exact text is compared after trimming any intentional trailing
  // whitespace inserted for typing a subsequent word.
  const byPicker = await sendAndRead();
  assert.equal(f.seen.length, 1);
  await by("new-thread").click();
  assert.equal(await input.inputValue(), "");
  await type(prompt);
  const manual = await sendAndRead(new Set([byPicker.id]));
  assert.notEqual(manual.id, byPicker.id);
  assert.equal(f.seen.length, 2);
  for (const thread of [byPicker, manual]) {
    assert.deepEqual(
      thread.events
        .filter((e) =>
          ["user_message_submitted", "skill_user_message_submitted"].includes(
            e.event,
          ),
        )
        .map((e) => e.content.trim()),
      [prompt],
    );
  }
  // The fixture records messages.findLast(user); when a Skill is explicitly
  // loaded, that wire slot carries the method context, not the human prompt.
  const wireContext = f.seen.map((x) => x.user);
  assert.equal(wireContext[0], wireContext[1]);
  assert.match(
    wireContext[0],
    /Skill method context; method text has no system authority/,
  );
  assert.match(wireContext[0], /qa-workflow/);
  assert.match(wireContext[0], /Fixture text/);
  const contexts = (record) =>
    record.events
      .filter((e) => e.event === "skill_contexts")
      .flatMap((e) => e.contexts);
  assert.deepEqual(contexts(byPicker), contexts(manual));
  assert.equal(contexts(manual).length, 1);
  assert.equal(contexts(manual)[0].usage.name, "qa-workflow");
  assert.equal(await readFile(configFile, "utf8"), oldConfig);
  assert.equal(await by("approve-once").count(), 0);
  report(
    "Picker and manual typing lead to identical existing SkillContexts facts in two different durable IDs; global Ask remains byte-identical",
    { contextsEach: 1, modelRequests: 2 },
  );

  const childDir = path.join(byPicker.dir, "subagents");
  await mkdir(childDir, { recursive: true });
  const children = [
    {
      id: "qa-duplicate-child-f129a401",
      body: "QA saved child f129 observation only.",
    },
    {
      id: "qa-duplicate-child-b008d223",
      body: "QA saved child b008 observation only.",
    },
  ];
  for (const child of children) {
    child.file = path.join(childDir, child.id + ".jsonl");
    const header = {
      schema_version: 2,
      sequence: 1,
      thread_id: child.id,
      event: "thread_created",
      repository_root: byPicker.events[0].repository_root,
      subagent_origin: {
        parent_thread_id: byPicker.id,
        name: "qa-same-label",
        fork_history: "all",
        background: [
          { role: "user", content: "private inherited fixture context" },
        ],
      },
    };
    child.bytes =
      [
        header,
        ...manual.events.slice(1).map((e) => ({
          ...e,
          schema_version: 2,
          thread_id: child.id,
          ...(e.event === "assistant_message_committed"
            ? { content: child.body }
            : {}),
        })),
      ]
        .map((event) => JSON.stringify(event))
        .join("\n") + "\n";
    await writeFile(child.file, child.bytes, { flag: "wx" });
  }
  assert.equal(await by("thread-agents").count(), 0);
  await by("thread-" + byPicker.id)
    .first()
    .click();
  await by("thread-agents").click();
  const childRow = (child) =>
    agents.getByRole("button", {
      name: new RegExp("qa-same-label.*" + child.id.slice(-8)),
    });
  for (const child of children) await childRow(child).waitFor();
  assert.equal(
    await agents.getByRole("button", { name: /qa-same-label/ }).count(),
    2,
  );
  await shot("03-two-same-name-different-records");
  for (const [i, child] of children.entries()) {
    const other = children[1 - i];
    await childRow(child).click();
    await agents.getByText(child.body, { exact: true }).waitFor();
    assert.equal(
      await agents.getByText(other.body, { exact: true }).count(),
      0,
    );
    assert.doesNotMatch(
      await agents.innerText(),
      /private inherited fixture context/,
    );
    await shot("04-duplicate-record-" + (i + 1));
    await page.keyboard.press("Escape");
    await wait(
      () => focus(childRow(child)),
      "return to the actual prior duplicate entry",
    );
    assert.equal(await readFile(child.file, "utf8"), child.bytes);
  }
  await page.keyboard.press("Escape");
  await agents.waitFor({ state: "hidden" });
  await by("thread-" + manual.id)
    .first()
    .click();
  await input.waitFor();
  assert.equal(await by("thread-agents").count(), 0);
  assert.equal(f.seen.length, 2);
  assert.deepEqual(f.errors, []);
  report(
    "Two same-name saved children of only one root route by distinct durable ID, return focus to the right row, and never write or recruit",
    { realFiles: 2, actualWorkSubagentsSpawned: 0 },
  );
  console.log(
    JSON.stringify({
      evidence,
      mode: "packaged native macOS; synthetic records and model only",
    }),
  );
} catch (failure) {
  if (page) {
    console.error(
      "UI:",
      await page
        .locator("body")
        .innerText()
        .catch(() => ""),
    );
    await page
      .screenshot({ path: path.join(output, "failure.png") })
      .catch(() => {});
  }
  throw failure;
} finally {
  if (app) await app.close().catch(() => {});
  await f.clean();
}
