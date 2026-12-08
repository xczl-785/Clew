import assert from "node:assert/strict";
import test from "node:test";
import {
  createModelSetupHandlers,
  protectedKeyScope,
} from "../src/main/model-settings.ts";

function fixture(existing = false, cancelled = false, authKind = "protected") {
  const row = {
    id: "vertex-key-exact",
    backend: "google_vertex",
    displayName: "Vertex Key",
    baseUrl: "https://aiplatform.googleapis.com/v1/",
    authKind,
    ...(authKind === "google_adc"
      ? { vertex: { project: "fixture-project", location: "global" } }
      : {}),
    credentialStatus: "protected_configured",
    connected: true,
    visible: true,
    probeAvailable: false,
    catalogAvailable: false,
  };
  let state = {
    version: "v1",
    status: existing ? "configured" : "empty",
    profiles: [],
    services: existing ? [row] : [],
    providers: [
      {
        backend: "google_vertex",
        baseUrl: row.baseUrl,
        protocols: ["gemini_generate_content"],
        authKind: "google_adc",
        catalogAvailable: false,
      },
    ],
    protectedStorage: true,
    canRestore: false,
    defaultProfile: null,
    permission: "ask",
  };
  const calls = [],
    consumed = [],
    confirmations = [];
  const handlers = createModelSetupHandlers({
    resolveRepo: () => undefined,
    query: async (body) => {
      calls.push(structuredClone(body));
      if (body.op === "saveModelService") {
        state = {
          ...state,
          version: "v2",
          status: "configured",
          services: [row],
        };
        return { ...state, savedServiceId: row.id };
      }
      if (body.op === "modelServiceAction") {
        state = { ...state, version: "v2", services: [] };
      }
      return state;
    },
    confirm: async (...args) => {
      confirmations.push(args);
      if (cancelled) throw Error("confirmation_cancelled");
    },
    requestProtectedSecret: async () => {
      throw Error("legacy prompt must not run");
    },
    protectedSupported: true,
    protectedInput: () => ({
      consume: async (scope) => {
        consumed.push(scope);
        return "synthetic-key-only";
      },
      complete() {},
    }),
  });
  return { handlers, calls, consumed, confirmations };
}

test("Vertex Key bridge uses protected credential on fixed host, no project, catalog, probe or default", async () => {
  const f = fixture();
  const result = await f.handlers.saveModelService(undefined, "v1", {
    backend: "google_vertex",
    auth: { kind: "protected" },
  });
  assert.deepEqual(
    f.calls.map((c) => c.op),
    ["modelSettings", "saveModelService"],
  );
  const draft = f.calls[1].draft;
  assert.equal(draft.backend, "google_vertex");
  assert.deepEqual(draft.auth, {
    kind: "protected",
    secret: "synthetic-key-only",
  });
  assert.equal(draft.vertex, undefined);
  assert.equal(draft.makeDefault, undefined);
  assert.equal(
    JSON.parse(f.consumed[0])[4],
    "https://aiplatform.googleapis.com/v1",
  );
  assert.equal(result.services[0].catalogAvailable, false);
  assert.equal(result.services[0].authKind, "protected");
  assert.equal(JSON.stringify(result).includes("synthetic-key-only"), false);
});

for (const kind of ["keep", "protected"])
  test(`Vertex Key ${kind} targets only saved service and does not convert to ADC`, async () => {
    const f = fixture(true);
    await f.handlers.saveModelService(undefined, "v1", {
      serviceId: "vertex-key-exact",
      auth: { kind },
    });
    const d = f.calls.find((c) => c.op === "saveModelService").draft;
    assert.equal(d.serviceId, "vertex-key-exact");
    assert.equal(d.vertex, undefined);
    assert.equal(d.auth.kind, kind);
    assert.equal(f.consumed.length, kind === "protected" ? 1 : 0);
  });

test("Vertex Key save commits directly without a redundant confirmation dialog", async () => {
  const f = fixture(false, true);
  const result = await f.handlers.saveModelService(undefined, "v1", {
    backend: "google_vertex",
    auth: { kind: "protected" },
  });
  assert.equal(f.confirmations.length, 0);
  assert.deepEqual(
    f.calls.map((c) => c.op),
    ["modelSettings", "saveModelService"],
  );
  assert.equal(f.consumed.length, 1);
  assert.equal(result.services[0].authKind, "protected");
});

test("Vertex Key disconnect uses existing exact service confirmation and does not touch ADC", async () => {
  const f = fixture(true);
  await f.handlers.modelServiceAction(undefined, "v1", {
    serviceId: "vertex-key-exact",
    action: "disconnect",
  });
  assert.equal(f.calls.at(-1).serviceId, "vertex-key-exact");
  assert.equal(f.calls.at(-1).action, "disconnect");
  assert.match(f.confirmations[0][1], /不清理系统密钥或环境变量/);
  assert.equal(f.consumed.length, 0);
});

test("Vertex ADC main handler can save project/region without consuming protected input", async () => {
  const f = fixture(true, false, "google_adc");
  const result = await f.handlers.saveModelService(undefined, "v1", {
    serviceId: "vertex-key-exact",
    auth: { kind: "google_adc" },
    vertex: { project: "fixture-project", location: "global" },
  });
  assert.equal(result.services[0].authKind, "google_adc");
  assert.equal(f.consumed.length, 0);
  assert.deepEqual(
    f.calls.map((c) => c.op),
    ["modelSettings", "saveModelService"],
  );
});

for (const draft of [
  {
    backend: "google_vertex",
    baseUrl: "https://wrong.invalid/v1",
    auth: { kind: "protected" },
  },
  {
    serviceId: "vertex-key-exact",
    backend: "custom",
    baseUrl: "https://wrong.invalid/v1",
    auth: { kind: "protected" },
  },
  {
    serviceId: "vertex-key-exact",
    auth: { kind: "google_adc" },
    vertex: { project: "fixture-project", location: "global" },
  },
  {
    backend: "google_vertex",
    auth: { kind: "protected" },
    vertex: { project: "fixture-project", location: "global" },
  },
])
  test(
    "Vertex bridge rejects destination/mode mixture before confirmation or credential consumption: " +
      JSON.stringify(draft),
    async () => {
      const f = fixture(true);
      await assert.rejects(
        f.handlers.saveModelService(undefined, "v1", draft),
        /credential_scope_changed|invalid_model_setup/,
      );
      assert.equal(f.consumed.length, 0);
      assert.equal(f.confirmations.length, 0);
      assert.deepEqual(
        f.calls.map((c) => c.op),
        ["modelSettings"],
      );
    },
  );

test("saved ADC cannot consume a Key by forged service edit", async () => {
  const f = fixture(true, false, "google_adc");
  await assert.rejects(
    f.handlers.saveModelService(undefined, "v1", {
      serviceId: "vertex-key-exact",
      auth: { kind: "protected" },
    }),
    /invalid_model_setup/,
  );
  assert.equal(f.consumed.length, 0);
  assert.equal(f.confirmations.length, 0);
});

for (const target of [
  { backend: "google_vertex" },
  { serviceId: "vertex-key-exact" },
])
  test(
    "Vertex draft probe rejects before confirmation/secret/sidecar: " +
      JSON.stringify(target),
    async () => {
      const f = fixture(true);
      await assert.rejects(
        f.handlers.probeModelSetup(undefined, "v1", {
          ...target,
          model: "fixture-model",
          protocol: "gemini_generate_content",
          auth: { kind: "protected" },
        }),
        /probe_destination/,
      );
      assert.equal(f.confirmations.length, 0);
      assert.equal(f.consumed.length, 0);
      assert.deepEqual(
        f.calls.map((c) => c.op),
        ["modelSettings"],
      );
    },
  );

test("another saved provider cannot be remapped into a Vertex protected scope", () => {
  const setup = {
    version: "v1",
    services: [
      {
        id: "other-service",
        backend: "custom",
        baseUrl: "https://other.invalid/v1",
        authKind: "protected",
      },
    ],
    providers: [
      {
        backend: "google_vertex",
        baseUrl: "https://aiplatform.googleapis.com/v1/",
      },
    ],
  };
  assert.throws(
    () =>
      protectedKeyScope(undefined, setup, {
        serviceId: "other-service",
        backend: "google_vertex",
      }),
    /credential_scope_changed/,
  );
});

for (const { label, backend, authKind, catalogSource, baseUrl } of [
  {
    label: "Vertex Key (models_dev)",
    backend: "google_vertex",
    authKind: "protected",
    catalogSource: "models_dev",
    baseUrl: "https://aiplatform.googleapis.com/v1/",
  },
  {
    label: "Vertex ADC (vertex_publisher)",
    backend: "google_vertex",
    authKind: "google_adc",
    catalogSource: "vertex_publisher",
    baseUrl: "https://aiplatform.googleapis.com/v1/",
  },
  {
    label: "GLM official (bundled_reference)",
    backend: "glm_sdk",
    authKind: "protected",
    catalogSource: "bundled_reference",
    baseUrl: "https://open.bigmodel.cn/api/paas/v4/",
  },
])
  test(`${label} refresh forwards directly to backend without probe_destination`, async () => {
    const calls = [];
    const confirmations = [];
    const service = {
      id: "svc-managed-catalog",
      backend,
      displayName: label,
      baseUrl,
      authKind,
      credentialStatus:
        authKind === "google_adc" ? "adc_configured" : "protected_configured",
      connected: true,
      visible: true,
      probeAvailable: false,
      catalogAvailable: true,
      catalogSource,
    };
    const state = {
      version: "v1",
      status: "configured",
      profiles: [],
      services: [service],
      providers: [],
      protectedStorage: true,
      canRestore: false,
      defaultProfile: null,
      permission: "ask",
    };
    const handlers = createModelSetupHandlers({
      resolveRepo: () => undefined,
      query: async (body) => {
        calls.push(structuredClone(body));
        return body.op === "modelServiceAction"
          ? { ...state, version: "v2" }
          : state;
      },
      confirm: async (...args) => confirmations.push(args),
      requestProtectedSecret: async () => {
        throw Error("refresh must not request secrets");
      },
      protectedSupported: true,
    });
    const updated = await handlers.modelServiceAction(undefined, "v1", {
      serviceId: service.id,
      action: "refresh",
    });
    assert.equal(updated.version, "v2");
    assert.equal(confirmations.length, 0);
    assert.deepEqual(
      calls.map((c) => c.op),
      ["modelSettings", "modelServiceAction"],
    );
    assert.equal(calls[1].action, "refresh");
    assert.equal(calls[1].serviceId, service.id);
  });

for (const catalogSource of ["endpoint", undefined])
  test(`endpoint refresh still rejects unsafe baseUrl with probe_destination (catalogSource=${String(catalogSource)})`, async () => {
    const calls = [];
    const service = {
      id: "svc-unsafe-endpoint",
      backend: "custom",
      displayName: "Unsafe",
      baseUrl: "https://api.example.com/v1?bad=1",
      authKind: "none",
      connected: true,
      visible: true,
      probeAvailable: false,
      catalogAvailable: true,
      ...(catalogSource ? { catalogSource } : {}),
    };
    const state = {
      version: "v1",
      status: "configured",
      profiles: [],
      services: [service],
      providers: [],
      protectedStorage: true,
      canRestore: false,
      defaultProfile: null,
      permission: "ask",
    };
    const handlers = createModelSetupHandlers({
      resolveRepo: () => undefined,
      query: async (body) => {
        calls.push(structuredClone(body));
        return state;
      },
      confirm: async () => {},
      requestProtectedSecret: async () => "",
      protectedSupported: true,
    });
    await assert.rejects(
      handlers.modelServiceAction(undefined, "v1", {
        serviceId: service.id,
        action: "refresh",
      }),
      /probe_destination/,
    );
    assert.deepEqual(
      calls.map((c) => c.op),
      ["modelSettings"],
    );
  });
