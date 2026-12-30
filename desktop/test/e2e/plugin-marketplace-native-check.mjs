// Actual Electron + production Rust; all inputs, project and preferences are isolated.
import assert from "node:assert/strict";
import { cp, mkdir, readFile, symlink, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { _electron } from "playwright-core";
import { newFixture } from "./fixture.mjs";
import { observeConfirmations } from "./confirmation.mjs";

const args = process.argv;
const out = args[2];
const binary = process.env.CLEW_QA_BIN;
assert.equal(process.platform, "darwin");
assert(path.isAbsolute(out ?? "") && path.isAbsolute(binary ?? ""));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const desktop = fileURLToPath(new URL("../..", import.meta.url));
const require = createRequire(import.meta.url);
await mkdir(out, { recursive: true });
const f = await newFixture();
let app;
try {
  const staged = path.join(f.root, "desktop");
  const bin = path.join(staged, "resources", "bin");
  await mkdir(bin, { recursive: true });
  for (const file of ["package.json", "dist", "assets"])
    await cp(path.join(desktop, file), path.join(staged, file), {
      recursive: true,
    });
  await symlink(
    path.join(desktop, "node_modules"),
    path.join(staged, "node_modules"),
  );
  const trace = path.join(f.root, "queries.jsonl");
  await writeFile(
    path.join(bin, "clew"),
    `#!${process.execPath}
const {spawnSync}=require("node:child_process");
const {readFileSync,appendFileSync}=require("node:fs");
let input;
if(process.argv[2]==="desktop-data" && process.argv.length===3){
  input=readFileSync(0);
  const row=JSON.parse(input);
  appendFileSync(${JSON.stringify(trace)},JSON.stringify({op:row.op})+String.fromCharCode(10));
}
const r=spawnSync(${JSON.stringify(binary)},process.argv.slice(2),{
  input,stdio:[input===undefined?"inherit":"pipe","inherit","inherit"]
});
process.exit(r.status??1);
`,
    { mode: 0o755 },
  );
  const catalog = path.join(f.root, "local-market");
  const plugin = path.join(catalog, "plugins", "example-notes");
  await mkdir(path.join(catalog, ".claude-plugin"), { recursive: true });
  await mkdir(plugin, { recursive: true });
  const catalogFile = path.join(catalog, ".claude-plugin", "marketplace.json");
  const writeCatalog = (name) =>
    writeFile(
      catalogFile,
      JSON.stringify({
        name: "fixture-market",
        owner: { name: "Fixture" },
        plugins: [
          {
            name: "example-notes",
            source: "./plugins/example-notes",
            description: name,
          },
        ],
      }),
    );
  await writeCatalog("Browse synthetic notes.");
  await writeFile(
    path.join(plugin, "plugin.json"),
    JSON.stringify({
      $schema: "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
      name: "example-notes",
      version: "1.0.0",
    }),
  );
  const marker = path.join(f.repo, "stdio-started");
  const started = () =>
    readFile(marker, "utf8").then(
      () => true,
      () => false,
    );
  await writeFile(
    path.join(plugin, "mcp.json"),
    JSON.stringify({
      $schema: "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json",
      mcpServers: {
        local_notes: {
          type: "stdio",
          command: "node",
          args: ["${CLEW_PLUGIN_ROOT}/notes.cjs"],
        },
      },
    }),
  );
  await writeFile(
    path.join(plugin, "notes.cjs"),
    `
const fs=require("node:fs");
const readline=require("node:readline");
fs.writeFileSync("stdio-started", "approved");
const lines=readline.createInterface({input:process.stdin});
lines.on("line", (line)=>{
  const q=JSON.parse(line);
  if(q.id===undefined) return;
  const result=q.method==="initialize"
    ? {protocolVersion:q.params.protocolVersion, capabilities:{tools:{}}, serverInfo:{name:"local-notes",version:"1.0.0"}}
    : {tools:[{name:"read_note", description:"Read a fixture note.",inputSchema:{type:"object",properties:{}},annotations:{readOnlyHint:true}}]};
  process.stdout.write(JSON.stringify({jsonrpc:"2.0",id:q.id,result})+String.fromCharCode(10));
});
`,
  );
  const skill = path.join(plugin, "skills", "example-notes");
  await mkdir(skill, { recursive: true });
  await writeFile(
    path.join(skill, "SKILL.md"),
    "---\nname: example-notes\ndescription: Read example notes.\n---\n\nRead only provided notes.\n",
  );
  const calls = async () =>
    (await readFile(trace, "utf8").catch(() => ""))
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line).op);
  app = await _electron.launch({
    executablePath: require("electron"),
    args: [
      staged,
      "--user-data-dir=" + f.userData,
      "--disable-renderer-backgrounding",
      "--disable-background-networking",
    ],
    cwd: staged,
    env: f.env,
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(14000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await app.evaluate(
    ({ BrowserWindow, dialog }, folders) => {
      let project = true;
      dialog.showOpenDialog = async () => ({
        canceled: false,
        filePaths: [
          project ? ((project = false), folders.repo) : folders.catalog,
        ],
      });
      BrowserWindow.getAllWindows()[0].setContentSize(1220, 900);
    },
    { repo: f.repo, catalog },
  );
  let launchConfirms = 0;
  const confirms = await observeConfirmations(app, {
    accept: ({ message }) =>
      message === "安装此外部插件？" ||
      (message === "在项目受管环境中启动插件的本地 MCP 服务？" &&
        ++launchConfirms > 1),
  });
  const by = (id) => page.getByTestId(id);
  await by("project-open").click();
  await page
    .getByText(path.basename(f.repo), { exact: true })
    .first()
    .waitFor();
  assert(!(await calls()).some((op) => op.startsWith("pluginsCatalog")));
  await page
    .getByRole("navigation", { name: "项目与会话" })
    .getByRole("button", { name: "设置", exact: true })
    .click();
  await by("settings-page").locator("#cba-settings-tab-mcp").click();
  assert(!(await calls()).some((op) => op.startsWith("pluginsCatalog")));
  const market = async () => {
    await by("plugin-manage-menu").click();
    await by("plugin-workflow-marketplace").click();
  };
  await market();
  const area = by("plugin-marketplace");
  await area.getByRole("combobox", { name: "市场来源" }).click();
  await page.getByRole("option", { name: "本地目录", exact: true }).click();
  await area.getByRole("button", { name: "选择市场目录" }).click();
  await area.getByText("example-notes", { exact: true }).waitFor();
  const search = area.getByRole("searchbox", { name: "搜索市场插件" });
  await search.fill("non-matching");
  await area.getByText("没有匹配的市场插件。", { exact: true }).waitFor();
  await search.clear();
  await writeCatalog("Refreshed synthetic notes.");
  await area.getByRole("button", { name: "刷新来源" }).click();
  await area.getByText("Refreshed synthetic notes.", { exact: true }).waitFor();
  await page.screenshot({ path: path.join(out, "01-marketplace.png") });
  await area.getByRole("button", { name: "预览安装 example-notes" }).click();
  await by("external-install-preview").waitFor();
  assert(!(await calls()).includes("pluginsExternalInstall"));
  assert.equal(confirms.records().length, 0);
  await page.screenshot({ path: path.join(out, "02-preview.png") });
  await by("extension-settings")
    .getByRole("button", { name: "确认并安装", exact: true })
    .click();
  await by("external-plugin-detail").waitFor();
  await page.screenshot({ path: path.join(out, "03-installed.png") });
  assert.equal(confirms.records().length, 1);
  assert.equal(await started(), false, "install must not execute bundled code");
  const probe = by("external-tools-local_notes").getByRole("button", {
    name: "检查可用工具",
    exact: true,
  });
  await probe.click();
  await probe.waitFor();
  await page.waitForFunction(
    () =>
      ![...document.querySelectorAll("button")].some(
        (button) =>
          button.textContent.trim() === "检查可用工具" && button.disabled,
      ),
  );
  assert.equal(
    await started(),
    false,
    "native launch cancellation must not execute code",
  );
  await probe.click();
  await page.waitForFunction(() =>
    document.body.innerText.includes("read_note"),
  );
  assert.equal(await readFile(marker, "utf8"), "approved");
  assert.equal(launchConfirms, 2);
  const accepted = confirms.records().at(-1);
  assert(
    accepted.detail.includes("notes.cjs") &&
      accepted.detail.includes("plugins/external"),
    accepted.detail,
  );
  assert(!accepted.detail.includes("${CLEW_PLUGIN_ROOT}"));
  await page.screenshot({ path: path.join(out, "03-approved-node-stdio.png") });
  await by("extension-settings")
    .getByRole("button", { name: "返回插件", exact: true })
    .click();
  await market();
  await area.getByRole("button", { name: "移除来源" }).click();
  await area
    .getByRole("button", { name: "移除来源" })
    .waitFor({ state: "hidden" });
  await area.getByRole("button", { name: "返回插件", exact: true }).click();
  await by("plugin-more-example-notes").waitFor();
  assert.deepEqual(errors, []);
  await writeFile(
    path.join(out, "confirmations.json"),
    JSON.stringify(confirms.records(), null, 2) + "\n",
  );
  await writeFile(
    path.join(out, "receipt.txt"),
    (await calls()).join("\n") + "\n",
  );
  console.log(
    "Mac native marketplace add/search/refresh → preview/confirmation/install → remove source: PASS",
  );
} finally {
  await app?.close();
  await f.clean();
}
