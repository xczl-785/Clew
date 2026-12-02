import { test } from "node:test";
import assert from "node:assert/strict";
import { applySkillPolicy } from "../src/main/skill-policy.ts";
test("durable skill policy failure never tries session adoption", async () => {
  let adopted = 0;
  await assert.rejects(
    applySkillPolicy(
      async () => {
        throw Error("version_conflict");
      },
      async () => {
        adopted++;
      },
    ),
    /version_conflict/,
  );
  assert.equal(adopted, 0);
});
test("saved readback survives failed session adoption; no false rollback", async () => {
  const calls = [];
  const result = await applySkillPolicy(
    async () => {
      calls.push("save");
      return { version: "v2", items: [{ enabled: false }] };
    },
    async () => {
      calls.push("adopt");
      throw Error("peer_closed");
    },
  );
  assert.deepEqual(calls, ["save", "adopt"]);
  assert.equal(result.version, "v2");
  assert.equal(result.items[0].enabled, false);
  assert.equal(result.sessionUpdate, "unavailable");
});
test("successful session adoption is explicit; no session is not refreshed", async () => {
  assert.deepEqual(await applySkillPolicy(async () => ({ version: "v2" })), {
    version: "v2",
  });
  assert.equal(
    (
      await applySkillPolicy(
        async () => ({ version: "v2" }),
        async () => {},
      )
    ).sessionUpdate,
    "applied",
  );
});
