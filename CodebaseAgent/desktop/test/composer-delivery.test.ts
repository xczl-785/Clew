import test from "node:test";
import assert from "node:assert/strict";
import {
  reserveInput,
  recordInput,
  recoverDelivery,
  recoverAfterRestart,
  cancelledSteer,
} from "../src/renderer/composer-delivery";
import {
  localCommand,
  commandCandidates,
} from "../src/renderer/local-commands";
import { checkedUI } from "../src/main/store";

test("send ACK is not durable: terminal restores exact steer and later typing in originating draft", () => {
  let s = reserveInput({ drafts: { a: "  follow\nup  ", b: "other" } }, "a", {
    id: "one",
    sessionId: "s",
    text: "  follow\nup  ",
  });
  assert.equal(s.drafts.a, undefined);
  s = { ...s, drafts: { ...s.drafts, a: "typed later" } };
  s = recoverDelivery(s, "s");
  assert.equal(s.drafts.a, "  follow\nup  \ntyped later");
  assert.equal(s.drafts.b, "other");
  assert.deepEqual(recoverDelivery(s, "s"), s);
});
test("input_recorded before command reply commits by ID and session, never by identical text", () => {
  let s = reserveInput({ drafts: { a: "same" } }, "a", {
    id: "one",
    sessionId: "s",
    text: "same",
  });
  s = reserveInput({ ...s, drafts: { a: "same" } }, "a", {
    id: "two",
    sessionId: "s",
    text: "same",
  });
  assert.deepEqual(recordInput(s, "other", "one"), s);
  s = recordInput(s, "s", "one");
  s = recoverDelivery(s, "s");
  assert.equal(s.drafts.a, "same");
  assert.equal(s.pendingInputs?.a, undefined);
});
test("cancel restores pending + queued inputs in order then later draft, preserving skill offsets", () => {
  const skill = { id: "a".repeat(64), name: "review", start: 0, end: 7 };
  let s = reserveInput(
    {
      drafts: { a: "$review" },
      draftSkills: { a: [skill] },
      queuedDrafts: { a: ["second", "/compact", "third"] },
      queuedKinds: { a: ["text", "compact", "text"] },
    },
    "a",
    { id: "one", sessionId: "s", text: "$review", skills: [skill] },
  );
  s = { ...s, drafts: { a: "last" } };
  s = recoverDelivery(s, "s", "a");
  assert.equal(s.drafts.a, "$review\nsecond\nthird\nlast");
  assert.deepEqual(s.draftSkills?.a, [skill]);
  assert.deepEqual(s.queuedDrafts?.a, ["/compact"]);
  assert.equal(checkedUI(s).drafts.a, s.drafts.a);
});
test("unreconciled restart restores to drafts only, never arms or implicitly resends", () => {
  const saved = checkedUI(
    reserveInput({ drafts: { a: "unconfirmed" } }, "a", {
      id: "one",
      sessionId: "gone",
      text: "unconfirmed",
    }),
  );
  const recovered = recoverAfterRestart(saved);
  assert.equal(recovered.drafts.a, "unconfirmed");
  assert.equal(recovered.pendingInputs?.a, undefined);
  assert.deepEqual(recoverAfterRestart(recovered), recovered);
});
test("slash lexical rules match TUI, aliases and unknown are local while spaces/multiline/path stay raw", () => {
  assert.deepEqual(localCommand("/model"), {
    kind: "command",
    name: "/models",
  });
  assert.deepEqual(localCommand("/clear"), { kind: "command", name: "/new" });
  assert.deepEqual(localCommand("/wat"), { kind: "unknown", token: "/wat" });
  for (const text of [" /usage", "/usage\n", "/tmp/file", "hello /compact"])
    assert.equal(localCommand(text).kind, "text");
  assert.deepEqual(localCommand("/compact extra"), {
    kind: "unknown",
    token: "/compact",
  });
  assert.equal(commandCandidates("/mo")[0]?.name, "/models");
});

test("cancelled ordinary Steers salvage once, excluding recorded, rejected/start and queue", () => {
  let s = reserveInput(
    { drafts: { a: "one" }, queuedDrafts: { a: ["queued"] } },
    "a",
    { id: "one", sessionId: "s", text: "one", isSteer: true },
  );
  s = reserveInput({ ...s, drafts: { a: "two" } }, "a", {
    id: "two",
    sessionId: "s",
    text: "two",
    isSteer: true,
  });
  s = recordInput(s, "s", "one");
  const recovered = cancelledSteer(s, "s", "new")!;
  assert.equal(recovered.input.id, "two");
  assert.equal(recovered.input.text, "two");
  assert.equal(cancelledSteer(recovered.state, "s", "again"), undefined);
  assert.deepEqual(recovered.state.queuedDrafts?.a, ["queued"]);
  const separate = recoverDelivery(recovered.state, null, "a");
  assert.equal(separate.drafts.a, "queued");
  assert.equal(separate.pendingInputs?.a?.[0].text, "two");
  assert.equal(separate.queuedDrafts?.a, undefined);
});

test("bounded recovery leaves overflow text and skill identities recoverable, never truncates", () => {
  let s = reserveInput(
    {
      drafts: { a: "x".repeat(200000) },
      queuedDrafts: { a: ["y".repeat(200000)] },
    },
    "a",
    { id: "long", sessionId: "s", text: "x".repeat(200000) },
  );
  s = recoverDelivery(s, "s", "a");
  assert.equal(s.drafts.a, "x".repeat(200000));
  assert.deepEqual(s.queuedDrafts?.a, ["y".repeat(200000)]);
  checkedUI(s);
  s = recoverDelivery({ ...s, drafts: {} }, "s", "a");
  assert.equal(s.drafts.a, "y".repeat(200000));
  assert.equal(s.queuedDrafts?.a, undefined);
  checkedUI(s);
});

test("queued delivery never consumes identical later typing; recovery preserves all Skill ranges", () => {
  const reserved = reserveInput(
    { drafts: { a: "same" } },
    "a",
    { id: "queued", sessionId: "s", text: "same" },
    false,
  );
  assert.equal(reserved.drafts.a, "same");
  assert.equal(recoverDelivery(reserved, "s").drafts.a, "same\nsame");
  const text = Array(40).fill("$review").join(" ");
  const skills = Array.from({ length: 40 }, (_, i) => ({
    id: "a".repeat(64),
    name: "review",
    start: i * 8,
    end: i * 8 + 7,
  }));
  const s = reserveInput(
    {
      drafts: { a: text },
      queuedDrafts: { a: [text] },
      queuedSkills: { a: [skills] },
    },
    "a",
    { id: "skills", sessionId: "s", text, skills },
  );
  const restored = recoverDelivery(s, "s", "a");
  assert.equal(restored.draftSkills?.a?.length, 40);
  assert.equal(restored.queuedSkills?.a?.[0].length, 40);
  checkedUI(restored);
});
