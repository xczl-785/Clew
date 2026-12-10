import assert from "node:assert/strict";
import test from "node:test";
import {
  checkedSetup,
  createModelSetupHandlers,
  protectedKeyScope,
  validateModelSetupDraft,
} from "../src/main/model-settings.ts";

const official = {
  backend: "anthropic_sdk",
  baseUrl: "https://api.anthropic.com/v1/",
  protocols: ["anthropic_messages"],
};
const relay = { backend: "custom", baseUrl: "https://relay.invalid/v1" };
const setup = {
  version: "rev",
  status: "configured",
  protectedStorage: true,
  providers: [official, relay],
  profiles: [],
  services: [{ ...official, id: "official", authKind: "protected" }],
};
const draft = {
  serviceId: "official",
  model: "claude-fixture",
  auth: { kind: "keep" },
  protocol: "anthropic_messages",
};

test("Anthropic protocol survives IPC validation and safe settings readback", () => {
  assert.deepEqual(validateModelSetupDraft(draft), draft);
  const custom = {
    ...draft,
    serviceId: "custom",
    imageInput: "auto",
    toolImageInput: true,
  };
  assert.deepEqual(validateModelSetupDraft(custom), custom);
  const clean = checkedSetup({
    ...setup,
    profiles: [{ ...custom, id: "p", secret: "fixture-must-not-leak" }],
  });
  assert.equal(clean.profiles[0].protocol, "anthropic_messages");
  assert.equal(clean.profiles[0].toolImageInput, true);
  assert.equal(clean.services[0].backend, "anthropic_sdk");
  assert.deepEqual(clean.providers[0].protocols, ["anthropic_messages"]);
  assert.ok(!JSON.stringify(clean).includes("fixture-must-not-leak"));
});

test("the official protected-key entry and saved SDK key cannot be retargeted to a relay", async () => {
  assert.equal(
    JSON.parse(
      protectedKeyScope(undefined, setup, { backend: "anthropic_sdk" }),
    )[4],
    "https://api.anthropic.com/v1",
  );
  assert.throws(
    () =>
      protectedKeyScope(undefined, setup, {
        backend: "anthropic_sdk",
        baseUrl: relay.baseUrl,
      }),
    /credential_scope_changed/,
  );
  assert.throws(
    () =>
      protectedKeyScope(undefined, setup, {
        serviceId: "official",
        backend: "custom",
        baseUrl: relay.baseUrl,
      }),
    /credential_scope_changed/,
  );
  const operations = [];
  const handlers = createModelSetupHandlers({
    resolveRepo: () => undefined,
    query: async (body) => {
      operations.push(body.op);
      return setup;
    },
    confirm: async () =>
      assert.fail("must not confirm on an invalid key target"),
    requestProtectedSecret: async () =>
      assert.fail("must not consume credentials"),
    protectedSupported: true,
  });
  await assert.rejects(
    handlers.saveModelSetup(undefined, setup.version, {
      ...draft,
      baseUrl: relay.baseUrl,
    }),
    /credential_scope_changed/,
  );
  assert.deepEqual(operations, ["modelSettings"]);
});
