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
    assert.equal(group(status), "unverified");
});

test("a saved binding is not proof of a credential; valid no-auth Custom is available", () => {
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
    "unverified",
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
    "unverified",
  );
});
