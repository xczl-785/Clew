import assert from "node:assert/strict";
import { test } from "node:test";
import { serviceCondition } from "../src/renderer/model-service-condition.ts";

test("account refresh uncertainty is not evidence that credentials are missing", () => {
  const account = {
    authKind: "account",
    backend: "siwc",
    probeAvailable: false,
  };
  const group = (credentialStatus) =>
    serviceCondition({ ...account, credentialStatus }).group;
  assert.equal(group("siwc_ready"), "available");
  for (const status of [
    "siwc_signed_out",
    "siwc_needs_login",
    "siwc_identity_only",
  ])
    assert.equal(group(status), "attention");
  for (const status of [
    "siwc_refresh_uncertain",
    "siwc_unavailable",
    "siwc_unsupported",
  ])
    assert.equal(group(status), "attention");
});

test("normal configured bindings do not imply a failed or pending remote verification", () => {
  const saved = {
    authKind: "environment",
    backend: "openai_sdk",
    connected: true,
    probeAvailable: true,
  };
  assert.equal(
    serviceCondition({ ...saved, credentialStatus: "env_missing" }).group,
    "attention",
  );
  assert.equal(
    serviceCondition({ ...saved, credentialStatus: "unverified" }).group,
    "available",
  );
  assert.equal(
    serviceCondition({
      ...saved,
      authKind: "protected",
      credentialStatus: "protected_configured",
    }).group,
    "available",
  );
  const noAuth = {
    ...saved,
    authKind: "none",
    credentialStatus: "not_required",
  };
  assert.equal(serviceCondition(noAuth).group, "attention");
  assert.equal(
    serviceCondition({ ...noAuth, backend: "custom" }).group,
    "available",
  );
  assert.equal(
    serviceCondition({ ...noAuth, backend: "custom", connected: false }).group,
    "attention",
  );
});

test("normal protected and environment bindings have no remote-verification badge", () => {
  for (const [authKind, credentialStatus] of [
    ["protected", "protected_configured"],
    ["environment", "unverified"],
  ]) {
    assert.deepEqual(
      serviceCondition({
        authKind,
        credentialStatus,
        backend: "openai_sdk",
        connected: true,
        probeAvailable: true,
      }),
      { group: "available" },
    );
  }
});

test("locally configured environment keys use the same status with or without a probe", () => {
  for (const backend of ["openai_sdk", "gemini_developer", "google_vertex"]) {
    const service = {
      backend,
      authKind: "environment",
      credentialStatus: "unverified",
      connected: true,
      probeAvailable: backend === "openai_sdk",
    };
    assert.deepEqual(serviceCondition(service), { group: "available" });
    assert.equal(
      serviceCondition({ ...service, connected: false }).group,
      "attention",
    );
    assert.equal(
      serviceCondition({
        ...service,
        connected: false,
        credentialStatus: "env_missing",
      }).label,
      "当前进程缺少环境变量凭据",
    );
  }
});
