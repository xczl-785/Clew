import assert from "node:assert/strict";
import test from "node:test";
import { skillTokenAt } from "../src/renderer/skill-completion.ts";

test("bare dollar opens skill candidates and a middle cursor replaces the full UTF-16 token", () => {
  assert.deepEqual(skillTokenAt("$", 1), { start: 0, end: 1, query: "" });
  const text = "🧪 试试 $重构流程，然后继续";
  const start = text.indexOf("$");
  assert.deepEqual(skillTokenAt(text, start + 3), {
    start,
    end: start + 5,
    query: "重构",
  });
});

test("example syntax, file search tokens and bound skill mentions remain inert", () => {
  for (const text of [
    "$100",
    "${HOME}",
    "$(pwd)",
    "路径 @目录$skill",
    "\\$skill",
    "here `$skill",
    "例如「$skill",
    "> $skill",
    "    $skill",
    "~~~sh\n$skill",
  ]) {
    assert.equal(skillTokenAt(text, text.length), undefined, text);
  }
  assert.equal(
    skillTokenAt("use $skill", 10, [{ start: 4, end: 10 }]),
    undefined,
  );
});

test("uppercase Skill searches retain the original query and use the full token range", () => {
  const text = "Please use $REV-CODE.";
  const start = text.indexOf("$");
  assert.deepEqual(skillTokenAt(text, start + 4), {
    start,
    end: text.length - 1,
    query: "REV",
  });
});
