// Isolated renderer coverage. The bridge uses fake settings and no model or URLs
// are requested; actual credentials and save/probe rules are native acceptance.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
const chrome = process.env.CHROME_BIN;
assert(chrome, "Set CHROME_BIN to an isolated-use Chrome executable");
const browser = await chromium.launch({
  executablePath: chrome,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
let page;
try {
  page = await browser.newPage({ viewport: { width: 1330, height: 870 } });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    const project = { id: "fixture", path: "/fixture", name: "项目夹具" };
    const backup = {
      id: "recovered",
      model: "recovered-model",
      service: "vendor",
      displayName: "恢复样本",
      contextWindowTokens: 16000,
      maxOutputTokens: 512,
      protocol: "responses",
      credentialStatus: "not_required",
    };
    const providers = [
      {
        backend: "custom",
        label: "自定义兼容服务",
        baseUrl: "",
        protocols: ["chat_completions", "responses"],
      },
      {
        backend: "openai_sdk",
        label: "OpenAI API",
        baseUrl: "https://example.fixture/v1",
        protocols: ["responses"],
      },
    ];
    let visible = false,
      protect = false,
      invalid = false,
      cancel = false,
      stale = false;
    let receiver,
      seq = 0,
      version = 1,
      defaultProfile = null,
      profiles = [],
      services = [];
    const calls = {
      get: [],
      save: [],
      probe: [],
      restore: [],
      open: [],
      sent: [],
    };
    const snap = () => ({
      version: String(version),
      protectedStorage: protect,
      canRestore: invalid,
      status: invalid ? "invalid" : profiles.length ? "configured" : "empty",
      diagnostic: profiles.length ? "configured" : "no_visible_profile",
      profiles,
      services,
      providers,
      defaultProfile,
      permission: "ask",
    });
    const binding = (draft, s) =>
      draft.auth.kind === "keep" ? s?.authKind : draft.auth.kind;
    const emit = (id, type, data) =>
      receiver?.({
        id,
        frame: {
          kind: "event",
          seq: ++seq,
          event: {
            type,
            session: "writer",
            thread: "first-conversation",
            turn: 1,
            ...data,
          },
        },
      });
    const same = (v) => {
      if (v !== String(version)) throw Error("version_conflict");
    };
    window.setupFixture = {
      calls,
      setProtect() {
        protect = true;
      },
      breakConfiguration() {
        invalid = true;
        version++;
      },
      cancel() {
        cancel = true;
      },
      advance() {
        stale = true;
        version++;
        profiles = profiles.map((p, i) =>
          i === 0 ? { ...p, displayName: "从终端修改的别名" } : p,
        );
      },
    };
    window.clew = {
      projects: async () => (visible ? [project] : []),
      chooseProject: async () => {
        visible = true;
        return project;
      },
      threads: async () => ({ threads: [], nextOffset: null }),
      catalogRevision: async (pid) => ({
        catalog: "1".repeat(64),
        project: pid ? "2".repeat(64) : null,
      }),
      archiveState: async () => "active",
      readUI: async () => ({ drafts: {}, theme: "light" }),
      saveUI: async () => {},
      onBeforeClose: () => () => {},
      onFrame: (callback) => {
        receiver = callback;
        return () => {};
      },
      settings: async () => snap(),
      modelSettings: async (pid) => {
        calls.get.push(pid);
        return snap();
      },
      saveModelSetup: async (pid, v, draft) => {
        calls.save.push({ pid, v, draft });
        if (cancel) {
          cancel = false;
          throw Error("confirmation_cancelled");
        }
        if (stale) {
          stale = false;
          throw Error("version_conflict");
        }
        same(v);
        for (const k of ["baseUrl", "displayName", "serviceName"]) {
          if (Object.hasOwn(draft, k) && draft[k] === "")
            throw Error("invalid_model_setup");
        }
        const serviceId = draft.serviceId ?? "service-" + (services.length + 1);
        const profileId = draft.profileId ?? "profile-" + (profiles.length + 1);
        const service = services.find((row) => row.id === serviceId);
        const kind = binding(draft, service);
        const credentialStatus =
          kind === "none"
            ? "not_required"
            : kind === "protected"
              ? "protected_configured"
              : "unverified";
        const next = {
          id: serviceId,
          backend: draft.backend,
          displayName: draft.serviceName ?? service?.displayName ?? null,
          baseUrl:
            draft.baseUrl ??
            service?.baseUrl ??
            providers.find((p) => p.backend === draft.backend)?.baseUrl,
          visible: true,
          authKind: kind,
          probeAvailable: true,
          credentialStatus,
          reasoningDialect: null,
          reasoningLevels: [],
        };
        services = [...services.filter((r) => r.id !== serviceId), next];
        profiles = [
          ...profiles.filter((row) => row.id !== profileId),
          {
            id: profileId,
            service: serviceId,
            model: draft.model,
            displayName:
              draft.displayName ??
              profiles.find((r) => r.id === profileId)?.displayName,
            protocol: draft.protocol,
            credentialStatus,
            contextWindowTokens: 16000,
            maxOutputTokens: 1024,
          },
        ];
        if (draft.makeDefault || !defaultProfile) defaultProfile = profileId;
        version++;
        return { ...snap(), savedProfileId: profileId };
      },
      setProfile: async (pid, profile, v) => {
        same(v);
        defaultProfile = profile;
        version++;
        return snap();
      },
      probeModel: async (pid, profileId, v) => {
        calls.probe.push({ pid, profileId, v });
        same(v);
        return { status: "passed", profileId };
      },
      restoreModelConfig: async (pid, v) => {
        calls.restore.push({ pid, v });
        same(v);
        invalid = false;
        profiles = [backup];
        services = [
          {
            id: "vendor",
            backend: "custom",
            displayName: "已恢复",
            baseUrl: "https://example.fixture",
            visible: true,
            authKind: "none",
            probeAvailable: true,
            credentialStatus: "not_required",
            reasoningLevels: [],
          },
        ];
        defaultProfile = backup.id;
        version++;
        return snap();
      },
      openSession: async (pid, tid, profile) => {
        calls.open.push({ pid, tid, profile });
        if (!defaultProfile) throw Error("model_unavailable");
        return { id: "fixture-process", projectId: pid, threadId: tid };
      },
      send: async (id, value) => {
        calls.sent.push(value);
        emit(id, "turn_started", {});
        emit(id, "input_recorded", { content: value });
        emit(id, "assistant_committed", { content: "成功发送夹具回复" });
        emit(id, "turn_result", { outcome: "completed" });
      },
      fileCandidates: async () => ({ status: "ready", items: [] }),
      childAgents: async () => ({ items: [], truncated: false }),
      reviewFiles: async () => ({
        kind: "not-repo",
        files: [],
        truncated: false,
      }),
    };
  });
  const by = (id) => page.getByTestId(id);
  const stats = () => page.evaluate(() => window.setupFixture.calls);
  const change = (method) =>
    page.evaluate((method) => window.setupFixture[method](), method);
  const route = by("settings-page");
  const management = by("model-management");
  const form = by("model-setup-form");
  const divider = () =>
    management.getByRole("group", { name: "模型与服务分类", exact: true });
  const section = (name) =>
    divider().getByRole("button", { name, exact: true });
  const showSegment = async (name) => {
    await section(name).click();
    assert.equal(await section(name).getAttribute("aria-pressed"), "true");
    assert.equal(
      await section(name === "服务" ? "模型" : "服务").getAttribute(
        "aria-pressed",
      ),
      "false",
    );
  };
  const dismiss = () => page.keyboard.press("Escape");
  const openSettings = async () => {
    await page.keyboard.press("Control+,");
    await route.waitFor();
    await management.waitFor();
  };
  const configure = async ({ backend = "custom", id, address, auth }) => {
    await showSegment("服务");
    if (backend === "custom") {
      await by("model-management-add").click();
      await page
        .getByRole("dialog", { name: "添加自定义服务", exact: true })
        .waitFor();
    } else {
      await management
        .locator(
          '[data-testid="model-provider-row"][data-backend="' + backend + '"]',
        )
        .getByRole("button", { name: "连接", exact: true })
        .click();
    }
    await form.waitFor();
    if (address) await by("model-setup-endpoint").fill(address);
    if (auth) await by("model-setup-auth").selectOption(auth);
    await by("model-setup-model-id").fill(id);
  };
  await page.goto(
    new URL("../../dist/renderer/index.html", import.meta.url).href,
  );
  await by("global-model-setup").click();
  await route.waitFor();
  await management.waitFor();
  assert.equal(
    await page.getByRole("dialog", { name: "设置", exact: true }).count(),
    0,
  );
  assert.equal(
    (await stats()).get[0],
    undefined,
    "No fabricated repository for global setting",
  );
  await section("模型").waitFor();
  assert.equal(await section("模型").getAttribute("aria-pressed"), "true");
  await showSegment("服务");
  await by("model-management-add").click();
  await page
    .getByRole("dialog", { name: "添加自定义服务", exact: true })
    .waitFor();
  await dismiss();
  await form.waitFor({ state: "hidden" });
  assert.equal(
    await route.isVisible(),
    true,
    "Escape dismisses only the local form",
  );
  assert.deepEqual((await stats()).open, []);
  assert.deepEqual((await stats()).save, []);
  await dismiss();
  await management.waitFor({ state: "hidden" });
  await page
    .getByRole("button", { name: "打开文件夹", exact: true })
    .last()
    .click();
  await by("welcome-model-setup").waitFor();
  const input = by("composer-input");
  await input.fill("这个草稿在配置完成前不发送");
  await by("send").click();
  await configure({
    id: "first-fixture",
    address: "http://127.0.0.1:29119/v1",
  });
  assert.equal(
    await by("model-setup-auth").locator('option[value="protected"]').count(),
    0,
  );
  assert.equal(await management.locator('input[type="password"]').count(), 0);
  assert.equal(await by("model-setup-make-default").isChecked(), true);
  const dialog = page.getByRole("dialog", {
    name: "添加自定义服务",
    exact: true,
  });
  const assertDialogLayout = async () => {
    const bounds = await dialog.boundingBox();
    const child = await by("model-setup-service-name").boundingBox();
    const title = await dialog
      .getByRole("heading", { name: "添加自定义服务" })
      .boundingBox();
    assert(bounds && child && title);
    assert(
      Math.abs(title.x - child.x) <= 2,
      "Actual first field aligns with the heading",
    );
    assert(
      child.x >= bounds.x + 8 &&
        child.x + child.width <= bounds.x + bounds.width - 8,
    );
    assert(
      child.y >= bounds.y + 8,
      "Form keeps breathing room in its own dialog",
    );
    assert(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1));
  };
  await assertDialogLayout();
  await by("model-setup-endpoint").fill(
    "https://user:synthetic@example.fixture/v1?x=synthetic",
  );
  await by("model-setup-save").click();
  await form.getByText(/不要在地址里写账号/).waitFor();
  assert.equal((await stats()).save.length, 0);
  await by("model-setup-endpoint").fill("http://127.0.0.1:29119/v1");
  await by("model-setup-protocol").selectOption("responses");
  await by("model-setup-reasoning").locator("summary").click();
  await by("model-setup-effort-low").check();
  await by("model-setup-effort-high").check();
  await by("model-setup-save").click();
  assert.deepEqual((await stats()).save[0].draft.reasoningLevels, [
    "low",
    "high",
  ]);
  await form.waitFor({ state: "hidden" });
  await showSegment("模型");
  await by("model-setup-row").waitFor();
  assert.equal(
    await management.locator(".model-visibility-effort").count(),
    0,
  );
  assert.equal(
    await management.getByText("思考选项", { exact: false }).count(),
    0,
  );
  let seen = await stats();
  assert.equal(seen.save[0].pid, "fixture");
  assert.equal(seen.save[0].draft.baseUrl, "http://127.0.0.1:29119/v1");
  assert.deepEqual(seen.save[0].draft.auth, { kind: "none" });
  assert.equal(seen.save[0].draft.serviceName, undefined);
  assert.equal(seen.save[0].draft.displayName, undefined);
  assert.equal(seen.save[0].draft.makeDefault, true);
  assert.equal(seen.open.length, 0);
  assert.equal(seen.sent.length, 0);
  assert.equal(seen.probe.length, 0);
  await dismiss();
  await management.waitFor({ state: "hidden" });
  assert.equal(await input.inputValue(), "这个草稿在配置完成前不发送");
  await by("welcome-model-setup").waitFor({ state: "hidden" });
  await by("send").click();
  await page.getByText("成功发送夹具回复", { exact: true }).waitFor();
  assert.deepEqual((await stats()).sent, ["这个草稿在配置完成前不发送"]);
  await openSettings();
  await by("model-setup-row").waitFor();
  await by("model-setup-row")
    .getByRole("button", { name: "编辑", exact: true })
    .click();
  await form.waitFor();
  await by("model-setup-model-id").fill("renamed-model-id");
  await change("advance");
  await by("model-setup-save").click();
  await management
    .getByRole("alert")
    .getByText(/另一个客户端更新/)
    .waitFor();
  assert.equal(
    await by("model-setup-model-id").inputValue(),
    "renamed-model-id",
  );
  await management
    .getByRole("button", { name: "读取最新配置并保留修改" })
    .click();
  await page.waitForFunction(
    () =>
      document.querySelector("[data-testid=model-setup-display-name]").value ===
      "从终端修改的别名",
  );
  assert.equal(
    await by("model-setup-model-id").inputValue(),
    "renamed-model-id",
  );
  await by("model-setup-save").click();
  await form.waitFor({ state: "hidden" });
  await by("model-setup-row")
    .getByRole("button", { name: "测试", exact: true })
    .click();
  await management.getByText(/这次测试已收到有效回复/).waitFor();
  assert.equal((await stats()).probe.length, 1);
  await change("setProtect");
  await dismiss();
  await route.waitFor({ state: "hidden" });
  await openSettings();
  await configure({
    backend: "openai_sdk",
    id: "sdk-fixture",
    auth: "protected",
  });
  assert.equal(await management.locator('input[type="password"]').count(), 0);
  await change("cancel");
  await by("model-setup-save").click();
  await management.getByText(/已取消/).waitFor();
  assert.equal(await by("model-setup-model-id").inputValue(), "sdk-fixture");
  await by("model-setup-save").click();
  await form.waitFor({ state: "hidden" });
  seen = await stats();
  assert.deepEqual(seen.save.at(-1).draft.auth, { kind: "protected" });
  assert.equal(
    seen.save.at(-1).draft.baseUrl,
    undefined,
    "SDK uses trusted default, not an empty value",
  );
  await showSegment("模型");
  assert.equal(await by("model-setup-row").count(), 2);
  const search = management.getByRole("searchbox", { name: "搜索模型" });
  await search.fill("sdk-fixture");
  assert.equal(await by("model-setup-row").count(), 1);
  await by("model-setup-row").getByText("sdk-fixture").waitFor();
  await search.fill("");
  assert.equal(await by("model-setup-row").count(), 2);
  await page.setViewportSize({ width: 680, height: 510 });
  await page.evaluate(() => {
    document.documentElement.dataset.theme = "dark";
  });
  assert(
    await management.evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
  );
  await showSegment("服务");
  assert.equal(await by("model-service-row").count(), 2);
  await change("breakConfiguration");
  await dismiss();
  await route.waitFor({ state: "hidden" });
  await openSettings();
  await by("model-setup-restore").click();
  await management.getByText(/已恢复最近一份有效配置/).waitFor();
  assert.equal((await stats()).restore.length, 1);
  assert.deepEqual(errors, []);
  console.log(
    "model-management: direct full-page global and project paths, segments/search, local custom dialog, inline SDK action, preserved draft, first send, late version, protected marker/no renderer secret, native cancel contract, probe and restore pass",
  );
} catch (e) {
  if (page)
    console.error(
      (
        await page
          .locator("body")
          .innerText()
          .catch(() => "")
      ).slice(-3800),
    );
  throw e;
} finally {
  await browser.close();
}
