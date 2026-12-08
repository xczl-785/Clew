import assert from "node:assert/strict";
import test from "node:test";
import {
  createModelSetupHandlers,
  validateModelServiceDraft,
  validateModelKeyTarget,
  protectedKeyScope,
} from "../src/main/model-settings.ts";

const empty = {
  version: "v1",
  status: "empty",
  profiles: [],
  services: [],
  providers: [
    {
      backend: "openai_sdk",
      baseUrl: "https://api.openai.com/v1",
      protocols: ["responses"],
    },
    {
      backend: "custom",
      baseUrl: null,
      protocols: ["responses", "chat_completions"],
    },
  ],
  protectedStorage: true,
  canRestore: false,
  defaultProfile: null,
  permission: "ask",
};
const service = {
  id: "fixed",
  backend: "openai_sdk",
  baseUrl: "https://api.openai.com/v1",
  authKind: "protected",
  connected: true,
  visible: true,
  probeAvailable: true,
};
function fixture({ failSave = false, starting = empty } = {}) {
  let state = structuredClone(starting);
  const calls = [],
    completed = [],
    consumed = [],
    dialogs = [];
  const input = {
    mount: async (scope, fieldId, bounds) => ({ ready: true, hasValue: false }),
    position() {},
    clear() {},
    unmount() {},
    status() {
      return { ready: true, hasValue: true };
    },
    focus() {},
    consume: async (scope) => {
      consumed.push(scope);
      return "sk-fake-isolated-test-only";
    },
    complete: (scope, saved) => completed.push({ scope, saved }),
  };
  const handlers = createModelSetupHandlers({
    resolveRepo: (key) => {
      if (key !== undefined) throw Error("invalid_project");
      return undefined;
    },
    query: async (body) => {
      calls.push(structuredClone(body));
      if (body.op === "saveModelService") {
        if (failSave) throw Error("credential_storage");
        state = { ...state, version: "v2", services: [service] };
        return {
          ...state,
          savedServiceId: service.id,
          privateUnrecognized: "never-project",
        };
      }
      if (body.op === "modelServiceAction")
        return {
          ...state,
          services: [
            {
              ...service,
              catalogError:
                body.action === "refresh" ? "模型列表读取失败" : null,
            },
          ],
        };
      return state;
    },
    confirm: async (...value) => dialogs.push(value),
    requestProtectedSecret: async () => {
      throw Error("old modal must not run");
    },
    protectedSupported: true,
    protectedInput: () => input,
  });
  return { handlers, calls, completed, consumed, dialogs };
}

test("fixed provider save accepts a key-only service and returns genuine zero models", async () => {
  const f = fixture();
  const result = await f.handlers.saveModelService(undefined, "v1", {
    backend: "openai_sdk",
    auth: { kind: "protected" },
  });
  assert.equal(result.savedServiceId, "fixed");
  assert.equal(result.services[0].connected, true);
  assert.equal(result.profiles.length, 0);
  assert.equal(result.defaultProfile, null);
  assert.equal(result.privateUnrecognized, undefined);
  assert.deepEqual(
    f.calls.map((c) => c.op),
    ["modelSettings", "saveModelService"],
  );
  const save = f.calls[1];
  assert.equal(save.draft.model, undefined);
  assert.equal(save.draft.auth.secret, "sk-fake-isolated-test-only");
  assert.equal(JSON.stringify(result).includes("sk-fake"), false);
  assert.equal(f.completed[0].saved, true);
});

test("failed protected save does not claim stored credentials and preserves isolated input", async () => {
  const f = fixture({ failSave: true });
  await assert.rejects(
    f.handlers.saveModelService(undefined, "v1", {
      backend: "openai_sdk",
      auth: { kind: "protected" },
    }),
    /credential_storage/,
  );
  assert.equal(f.completed[0].saved, false);
  assert.equal((await f.handlers.modelSettings()).services.length, 0);
});

test("catalog failure/retry is independent of successful key save", async () => {
  const f = fixture();
  await f.handlers.saveModelService(undefined, "v1", {
    backend: "openai_sdk",
    auth: { kind: "protected" },
  });
  const error = await f.handlers.modelServiceAction(undefined, "v2", {
    serviceId: "fixed",
    action: "refresh",
  });
  assert.equal(error.services[0].connected, true);
  assert.ok(error.services[0].catalogError);
  assert.equal(
    (await f.handlers.modelSettings()).services[0].catalogError,
    error.services[0].catalogError,
  );
  await f.handlers.modelServiceAction(undefined, "v2", {
    serviceId: "fixed",
    action: "refresh",
  });
  assert.equal(
    f.consumed.length,
    1,
    "retry uses stored credential; never asks for Key again",
  );
  assert.equal(f.dialogs.length, 0);
  assert.equal(f.calls.filter((c) => c.op === "saveModelService").length, 1);
});

test("service IPC rejects environment creation, secret injection, confirmation and extra model fields", () => {
  for (const raw of [
    { backend: "openai_sdk", auth: { kind: "protected", secret: "forbidden" } },
    {
      backend: "openai_sdk",
      auth: { kind: "environment", variable: "OPENAI_API_KEY" },
    },
    { backend: "openai_sdk", auth: { kind: "protected" }, model: "invented" },
    { backend: "openai_sdk", auth: { kind: "protected" }, confirmShared: true },
  ])
    assert.throws(() => validateModelServiceDraft(raw), /invalid_model_setup/);
  assert.throws(
    () => validateModelKeyTarget({ backend: "openai_sdk", scope: "forged" }),
    /invalid_model_setup/,
  );
});

test("secret destination scope binds the validated version, project, service and endpoint", () => {
  const scope = protectedKeyScope(undefined, empty, { backend: "openai_sdk" });
  assert.notEqual(
    scope,
    protectedKeyScope("/fixture-project", empty, { backend: "openai_sdk" }),
  );
  assert.notEqual(
    scope,
    protectedKeyScope(
      undefined,
      { ...empty, version: "v2" },
      { backend: "openai_sdk" },
    ),
  );
  assert.throws(
    () =>
      protectedKeyScope(undefined, empty, {
        backend: "openai_sdk",
        serviceId: "forged",
      }),
    /invalid_model_setup/,
  );
  assert.throws(
    () =>
      protectedKeyScope(undefined, empty, {
        backend: "openai_sdk",
        baseUrl: "https://user:secret@example.test/v1",
      }),
    /probe_destination/,
  );
});

test("stale form and unavailable protected storage fail before secret consumption", async () => {
  const f = fixture();
  await assert.rejects(
    f.handlers.saveModelService(undefined, "stale", {
      backend: "openai_sdk",
      auth: { kind: "protected" },
    }),
    /version_conflict/,
  );
  assert.equal(f.consumed.length, 0);
  const unavailable = fixture({
    starting: { ...empty, protectedStorage: false },
  });
  await assert.rejects(
    unavailable.handlers.saveModelService(undefined, "v1", {
      backend: "openai_sdk",
      auth: { kind: "protected" },
    }),
    /protected_credential_unsupported/,
  );
  assert.equal(unavailable.consumed.length, 0);
});

test("existing environment service can be retained without exposing a new binding control", async () => {
  const starting = {
    ...empty,
    services: [{ ...service, authKind: "environment" }],
  };
  const f = fixture({ starting });
  await f.handlers.saveModelService(undefined, "v1", {
    serviceId: "fixed",
    auth: { kind: "keep" },
  });
  assert.equal(
    f.calls.find((c) => c.op === "saveModelService").draft.auth.kind,
    "keep",
  );
  assert.equal(f.consumed.length, 0);
});

test("cancelled or superseded asynchronous mounts cannot resurrect a private input", async () => {
  const pending = [],
    mounted = [];
  const handlers = createModelSetupHandlers({
    resolveRepo: () => undefined,
    query: () => new Promise((resolve) => pending.push(resolve)),
    confirm: async () => {},
    requestProtectedSecret: async () => {
      throw Error("unused");
    },
    protectedSupported: true,
    protectedInput: () => ({
      mount: async (_scope, id) => {
        mounted.push(id);
        return { ready: true, hasValue: false };
      },
      unmount() {},
    }),
  });
  const bounds = { x: 20, y: 20, width: 300, height: 39 };
  const cancelled = handlers.protectedKeyMount(
    undefined,
    "v1",
    { backend: "openai_sdk" },
    "cancelled",
    bounds,
  );
  handlers.protectedKeyUnmount("cancelled");
  pending.shift()(empty);
  await assert.rejects(cancelled, /credential_input_unavailable/);
  assert.deepEqual(mounted, []);
  const old = handlers.protectedKeyMount(
    undefined,
    "v1",
    { backend: "openai_sdk" },
    "old",
    bounds,
  );
  const current = handlers.protectedKeyMount(
    undefined,
    "v1",
    { backend: "openai_sdk" },
    "current",
    bounds,
  );
  handlers.protectedKeyUnmount("old");
  pending.shift()(empty);
  await assert.rejects(old, /credential_input_unavailable/);
  pending.shift()(empty);
  assert.equal((await current).ready, true);
  assert.deepEqual(mounted, ["current"]);
});

test("native Google drafts retain backend identity and standard ADC project/location", () => {
  const vertex = {
    backend: "google_vertex",
    serviceName: "Vertex test",
    auth: { kind: "google_adc" },
    vertex: { project: "fixture-project", location: "global" },
  };
  assert.deepEqual(validateModelServiceDraft(vertex), vertex);
  for (const raw of [
    { ...vertex, vertex: { ...vertex.vertex, credentialFile: "/secret" } },
    { ...vertex, vertex: { project: "", location: "global" } },
    { ...vertex, auth: { kind: "google_adc", token: "secret" } },
  ])
    assert.throws(() => validateModelServiceDraft(raw), /invalid_model_setup/);
});

test("Google setup projection strips secrets and keeps only typed Google metadata", async () => {
  const { checkedSetup } = await import("../src/main/model-settings.ts");
  const result = checkedSetup({
    ...empty,
    providers: [
      {
        backend: "google_vertex",
        authKind: "google_adc",
        catalogAvailable: false,
        protocols: ["gemini_generate_content"],
      },
    ],
    services: [
      {
        ...service,
        authKind: "google_adc",
        vertex: { project: "fixture", location: "global", token: "no" },
        modelSuggestions: [
          {
            id: "documented-model",
            label: "Official",
            sourceUrl: "https://example.invalid/docs",
            secret: "no",
          },
        ],
        catalogAvailable: false,
      },
    ],
  });
  assert.deepEqual(result.services[0].vertex, {
    project: "fixture",
    location: "global",
  });
  assert.equal(result.services[0].modelSuggestions[0].secret, undefined);
  assert.equal(result.providers[0].authKind, "google_adc");
  assert.equal(result.services[0].catalogAvailable, false);
});

test("Vertex service rejects refresh and protected key prompting; disconnect names local ADC boundary", async () => {
  const vertex = {
    ...service,
    id: "vertex-connection",
    backend: "google_vertex",
    baseUrl: "https://aiplatform.googleapis.com/v1/",
    authKind: "google_adc",
    catalogAvailable: false,
  };
  const starting = {
    ...empty,
    services: [vertex],
    providers: [
      ...empty.providers,
      { backend: "google_vertex", baseUrl: vertex.baseUrl },
    ],
  };
  const f = fixture({ starting });
  await assert.rejects(
    f.handlers.modelServiceAction(undefined, "v1", {
      serviceId: vertex.id,
      action: "refresh",
    }),
    /invalid_model_setup/,
  );
  assert.throws(
    () => protectedKeyScope(undefined, starting, { serviceId: vertex.id }),
    /invalid_model_setup/,
  );
  assert.deepEqual(f.dialogs, []);
  assert.equal(
    f.calls.some((c) => c.op === "modelServiceAction"),
    false,
  );
  await f.handlers.modelServiceAction(undefined, "v1", {
    serviceId: vertex.id,
    action: "disconnect",
  });
  assert.match(f.dialogs[0][1], /不会删除或修改本机 Google ADC/);
  assert.equal(
    f.calls.find((c) => c.op === "modelServiceAction").serviceId,
    vertex.id,
  );
});
