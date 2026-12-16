import test from "node:test";
import assert from "node:assert/strict";
import { approvalContext, scopePathDisplay } from "../../src/renderer/approval.ts";

test("approval display localizes only authored prefixes and retains exact payload", () => {
  const t = (_zh, en, _hant) => en;
  const command = "echo 未跟踪";
  const view = approvalContext(
    {
      tool: "run_command",
      arguments: { command },
      scope: { network: true, readwrite: ["/tmp/原始路径"] },
    },
    t,
  );
  assert.equal(view.target, "Command: " + command);
  assert.deepEqual(view.rights, [
    "Network access requested",
    "Read/write access requested for 1 path",
  ]);
  const patch = approvalContext(
    {
      tool: "apply_patch",
      arguments: {
        patch: "*** Update File: 原始路径\n*** Update File: 文档.md",
      },
    },
    t,
  );
  assert.equal(patch.target, "Change 原始路径, plus 1 other target");
  assert.equal(
    scopePathDisplay("/tmp/原始路径", "[Escaped] "),
    "/tmp/原始路径",
  );
  assert.equal(
    scopePathDisplay("/tmp/a\nb", "[Escaped] "),
    "[Escaped] /tmp/a\\u000ab",
  );
});
