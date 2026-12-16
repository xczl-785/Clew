import assert from "node:assert/strict";
import test from "node:test";
import {
  checkedModelEndpoint,
  createModelSetupHandlers,
  validateModelSetupDraft,
  validateModelServiceDraft,
} from "../src/main/model-settings.ts";

const service = {
  id: "s",
  backend: "custom",
  baseUrl: "https://trusted.example/v1",
  authKind: "environment",
  probeAvailable: true,
  visible: true,
};
const profile = { id: "p", service: "s" };
const state = {
  version: "v1",
  status: "configured",
  profiles: [profile],
  services: [service],
  providers: [{ backend: "custom", baseUrl: "" }],
  protectedStorage: true,
  canRestore: true,
};
const draft = {
  profileId: "p",
  serviceId: "s",
  model: "fixture",
  auth: { kind: "keep" },
  protocol: "chat_completions",
};
function fixture(overrides = {}) {
  const operations = [];
  const dialogs = [];
  let modalOpen = 0;
  const handlers = createModelSetupHandlers({
    resolveRepo: (id) =>
      id === undefined
        ? undefined
        : id === "project"
          ? "/synthetic/project"
          : (() => {
              throw Error("invalid_project");
            })(),
    query: async (body, options) => {
      operations.push([JSON.parse(JSON.stringify(body)), options]);
      if (body.op === "saveModelSetup")
        return {
          ...state,
          savedProfileId: "p",
          unrecognized: "SYNTHETIC-PRIVATE-KEY",
          services: [{ ...service, reference: "SYNTHETIC-PRIVATE-KEY" }],
        };
      if (body.op === "probeModel") return { status: "passed", profileId: "p" };
      return state;
    },
    confirm: async (message, detail) => {
      dialogs.push([message, detail]);
    },
    requestProtectedSecret: async () => {
      modalOpen++;
      return "SYNTHETIC-PRIVATE-KEY";
    },
    protectedSupported: true,
    ...overrides,
  });
  return { handlers, operations, dialogs, modals: () => modalOpen };
}

test("model setup draft validates every field; raw secrets, paths and confirmation are not renderer arguments", () => {
  assert.deepEqual(validateModelSetupDraft(draft), draft);
  for (const raw of [
    { ...draft, confirmShared: true },
    { ...draft, repo: "/foreign" },
    { ...draft, env: { key: "unsafe" } },
    { ...draft, auth: { kind: "protected", secret: "private" } },
    { ...draft, auth: { kind: "environment", variable: "bad\nname" } },
    {
      ...draft,
      auth: {
        kind: "environment",
        variable: "DRAFT_VAR",
        reference: "internal",
      },
    },
    { ...draft, model: "hello\u202e" },
    { ...draft, reasoningLevels: Array(33).fill("a") },
    { ...draft, contextWindowTokens: Number.MAX_SAFE_INTEGER + 1 },
  ]) {
    assert.throws(() => validateModelSetupDraft(raw), /invalid_model_setup/);
  }
  assert.deepEqual(
    validateModelSetupDraft({ ...draft, auth: { kind: "protected" } }).auth,
    { kind: "protected" },
  );
});

test("explicit Custom incremental tool option survives setup and service-only bridge validation", async () => {
  for (const additionalTools of [true, false, undefined]) {
    const fields = additionalTools === undefined ? {} : { additionalTools };
    assert.equal(
      validateModelSetupDraft({ ...draft, ...fields }).additionalTools,
      additionalTools,
    );
    assert.equal(
      validateModelServiceDraft({
        serviceId: "s",
        auth: { kind: "keep" },
        ...fields,
      }).additionalTools,
      additionalTools,
    );
  }
  assert.throws(
    () =>
      validateModelServiceDraft({
        serviceId: "s",
        auth: { kind: "keep" },
        additionalTools: "true",
      }),
    /invalid_model_setup/,
  );
  const f = fixture({
    query: async () => ({
      ...state,
      services: [{ ...service, additionalTools: true }],
    }),
  });
  assert.equal(
    (await f.handlers.modelSettings(undefined)).services[0].additionalTools,
    true,
  );
});

test("image input policies survive draft validation and the settings bridge", async () => {
  for (const imageInput of ["auto", "enabled", "disabled"]) {
    assert.equal(
      validateModelSetupDraft({ ...draft, imageInput }).imageInput,
      imageInput,
    );
    const f = fixture({
      query: async () => ({ ...state, profiles: [{ ...profile, imageInput }] }),
    });
    const result = await f.handlers.modelSettings(undefined);
    assert.equal(result.profiles[0].imageInput, imageInput);
    const saving = fixture();
    await saving.handlers.saveModelSetup(undefined, "v1", {
      ...draft,
      imageInput,
    });
    assert.equal(saving.operations.at(-1)[0].draft.imageInput, imageInput);
  }
  assert.equal(validateModelSetupDraft(draft).imageInput, undefined);
  for (const imageInput of ["on", "", true, 1, null]) {
    assert.throws(
      () => validateModelSetupDraft({ ...draft, imageInput }),
      /invalid_model_setup/,
    );
  }
});

test("connection destinations accept HTTPS and only two HTTP loopback literals", () => {
  assert.equal(
    checkedModelEndpoint("https://trusted.example:8043/v1").origin,
    "https://trusted.example:8043",
  );
  assert.equal(
    checkedModelEndpoint("http://127.0.0.1:9021/v1").hostname,
    "127.0.0.1",
  );
  assert.equal(checkedModelEndpoint("http://[::1]/v1").hostname, "[::1]");
  for (const url of [
    "http://remote.example/v1",
    "http://192.168.0.1:7021/v1",
    "http://localhost:4444/v1",
    "https://user:pass@trusted.example",
    "https://trusted.example/v1?secret=test",
    "https://trusted.example/v1#",
    "https://truste\nd.example",
    "file:///etc/hosts",
  ]) {
    assert.throws(() => checkedModelEndpoint(url), /probe_destination/);
  }
});

test("account disconnect confirms local detach and never exposes a remote revocation or token", async () => {
  const operations = [];
  const dialogs = [];
  const account = { ...service, backend: "chatgpt_siwc", authKind: "account" };
  const f = fixture({
    query: async (request) => {
      operations.push(request);
      return {
        ...state,
        services: request.op === "modelServiceAction" ? [] : [account],
        ...(request.op === "modelServiceAction"
          ? { accountRemoteRevoked: false, token: "SYNTHETIC-PRIVATE" }
          : {}),
      };
    },
    confirm: async (message, detail) => dialogs.push({ message, detail }),
  });
  await assert.rejects(
    f.handlers.modelServiceAction(undefined, "v1", {
      serviceId: "s",
      action: "refresh",
    }),
    /invalid_model_setup/,
  );
  assert.deepEqual(dialogs, []);
  const answer = await f.handlers.modelServiceAction(undefined, "v1", {
    serviceId: "s",
    action: "disconnect",
  });
  assert.equal(dialogs.length, 1);
  assert.equal(dialogs[0].message, "断开此接入？");
  assert.match(dialogs[0].detail, /不会撤销共享账号授权/);
  assert.deepEqual(operations.at(-1), {
    op: "modelServiceAction",
    repo: undefined,
    version: "v1",
    serviceId: "s",
    action: "disconnect",
  });
  assert.deepEqual(answer.services, []);
  assert.equal("accountRemoteRevoked" in answer, false);
  assert.equal("token" in answer, false);
});

test("no-project settings use fixed scope; a probe is bound to saved profile, version and confirmation", async () => {
  const f = fixture();
  assert.equal((await f.handlers.modelSettings()).version, "v1");
  assert.deepEqual(f.operations.at(-1)[0], { op: "modelSettings" });
  assert.throws(
    () => f.handlers.modelSettings("/arbitrary/path"),
    /invalid_project/,
  );
  assert.throws(
    () =>
      f.handlers.probeModel(undefined, "p", "v1", "https://foreign.example"),
    /invalid_model_setup/,
  );

  await assert.rejects(
    f.handlers.probeModel(undefined, "p", "stale"),
    /version_conflict/,
  );
  await assert.rejects(
    f.handlers.probeModel(undefined, "other", "v1"),
    /probe_profile/,
  );
  assert.equal(f.dialogs.length, 0);
  assert.deepEqual(await f.handlers.probeModel("project", "p", "v1"), {
    status: "passed",
    profileId: "p",
  });
  assert.match(f.dialogs[0][1], /^https:\/\/trusted\.example\n\/v1\n/);
  assert.deepEqual(f.operations.at(-1), [
    {
      op: "probeModel",
      repo: "/synthetic/project",
      profileId: "p",
      version: "v1",
    },
    { timeoutMs: 60_000, immediate: true },
  ]);
});

test("saving never probes and cannot retain credentials across an unconfirmed new scope", async () => {
  const f = fixture();
  await assert.rejects(
    f.handlers.saveModelSetup(undefined, "v1", {
      ...draft,
      baseUrl: "https://foreign.example/v1",
    }),
    /credential_scope_changed/,
  );
  assert.equal(f.dialogs.length, 0);
  await f.handlers.saveModelSetup(undefined, "v1", draft);
  assert.equal(f.dialogs.length, 0);
  assert.ok(f.operations.every(([op]) => op.op !== "probeModel"));
  assert.deepEqual(f.operations.at(-1)[0].draft.auth, { kind: "keep" });
  assert.equal(f.operations.at(-1)[0].draft.confirmShared, true);
});

test("only the dedicated prompt provides a protected credential and the view never receives it", async () => {
  const protectedDraft = { ...draft, auth: { kind: "protected" } };
  const missing = fixture({ protectedSupported: false });
  await assert.rejects(
    missing.handlers.saveModelSetup(undefined, "v1", protectedDraft),
    /protected_credential_unsupported/,
  );
  assert.equal(missing.modals(), 0);
  assert.equal(missing.dialogs.length, 0);

  const supported = fixture();
  const result = await supported.handlers.saveModelSetup(
    undefined,
    "v1",
    protectedDraft,
  );
  assert.equal(supported.modals(), 1);
  assert.equal(
    supported.operations.at(-1)[0].draft.auth.secret,
    "SYNTHETIC-PRIVATE-KEY",
  );
  assert.deepEqual(supported.operations.at(-1)[1], { immediate: true });
  assert.ok(!JSON.stringify(result).includes("SYNTHETIC-PRIVATE-KEY"));
  assert.deepEqual(protectedDraft.auth, { kind: "protected" });
});

test("cancelled confirmation never changes anything; model setup is not reentrant", async () => {
  let release;
  const answer = new Promise((_resolve, reject) => {
    release = reject;
  });
  const f = fixture({ confirm: async () => answer });
  const restore = f.handlers.restoreModelConfig(undefined, "v1");
  await assert.rejects(
    f.handlers.probeModel(undefined, "p", "v1"),
    /model_setup_busy/,
  );
  release(Error("confirmation_cancelled"));
  await assert.rejects(restore, /confirmation_cancelled/);
  assert.ok(f.operations.every(([op]) => op.op === "modelSettings"));
});

test("the host refuses a redacted saved model before prompting or starting a probe", async () => {
  const ops = [];
  const f = fixture({
    query: async (body) => {
      ops.push(body.op);
      return {
        ...state,
        services: [{ ...service, probeAvailable: false, baseUrl: "" }],
      };
    },
  });
  await assert.rejects(
    f.handlers.probeModel(undefined, "p", "v1"),
    /probe_destination/,
  );
  assert.equal(f.dialogs.length, 0);
  assert.deepEqual(ops, ["modelSettings"]);
});

test("automatic budget adoption uses the same versioned model action without probing", async () => {
  const f = fixture();
  await f.handlers.modelProfileAction("project", "v1", {
    profileId: "p",
    action: "automaticBudget",
  });
  assert.deepEqual(f.operations.at(-1)[0], {
    op: "useAutomaticBudget",
    repo: "/synthetic/project",
    version: "v1",
    profile: "p",
  });
  assert.equal(f.dialogs.length, 0);
  await assert.rejects(
    f.handlers.modelProfileAction("project", "stale", {
      profileId: "p",
      action: "automaticBudget",
    }),
    /version_conflict/,
  );
  assert.throws(
    () =>
      f.handlers.modelProfileAction("project", "v1", {
        profileId: "p",
        action: "automaticBudget",
        visible: true,
      }),
    /invalid_model_setup/,
  );
});
