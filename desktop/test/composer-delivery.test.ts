import test from "node:test";
import assert from "node:assert/strict";
import {
  withQueue,
  queueItems,
  reserveInput,
  recordInput,
  recoverDelivery,
  recoverAfterRestart,
  cancelledSteer,
  armAnnotationQueue,
} from "../src/renderer/composer-delivery";
import {
  localCommand,
  commandCandidates,
} from "../src/renderer/local-commands";
import { checkedUI } from "../src/main/store";
import {
  encodeBrowserAnnotations,
  decodeBrowserAnnotations,
} from "../src/renderer/browser-annotation-delivery";

const annotatedText = (prefix = "") =>
  encodeBrowserAnnotations(
    [
      {
        number: 1,
        note: "adjust this button",
        anchor: {
          tag: "button",
          classes: [],
          selector: "#action",
          rect: { x: 0, y: 0, width: 40, height: 20 },
          text: "Action",
          styles: {
            display: "block",
            fontSize: "14px",
            color: "black",
            padding: "0",
          },
        },
      },
    ],
    prefix,
  );

test("text-only annotation recovery preserves exact ordinary queue units and later typing", () => {
  const text = annotatedText("ordinary prefix");
  let state = reserveInput(
    { drafts: { a: "later typing", b: "other view" } },
    "a",
    { id: "annotated", sessionId: "s", text },
    false,
  );
  state = reserveInput(
    state,
    "a",
    { id: "plain", sessionId: "s", text: "separate failed input" },
    false,
  );
  const recovered = recoverDelivery(state, "s", "a");
  assert.equal(recovered.drafts.a, "separate failed input\nlater typing");
  assert.equal(recovered.drafts.b, "other view");
  assert.equal(recovered.pendingInputs?.a, undefined);
  assert.deepEqual(queueItems(recovered, "a"), [
    {
      id: "annotated",
      text,
      kind: "text",
      images: undefined,
      skills: [],
    },
  ]);
  assert.equal(
    decodeBrowserAnnotations(queueItems(recovered, "a")[0].text)?.text,
    "ordinary prefix",
  );
  assert.equal(queueItems(recovered, "a")[0].kind, "text");
  assert.deepEqual(recoverDelivery(recovered, "s", "a"), recovered);
});

test("queue recovery retains a lane containing explicit annotations without merging its messages", () => {
  const text = annotatedText();
  const state = withQueue({ drafts: { a: "later typing" } }, "a", [
    { id: "before", text: "before", kind: "text" },
    { id: "note", text, kind: "text" },
    { id: "after", text: "after", kind: "text" },
  ]);
  const recoveredQueue = recoverDelivery(state, null, "a");
  assert.deepEqual(queueItems(recoveredQueue, "a"), queueItems(state, "a"));
  assert.deepEqual(recoveredQueue.drafts, state.drafts);
  const restarted = recoverAfterRestart(
    reserveInput(
      { drafts: { a: "later typing" } },
      "a",
      { id: "note", sessionId: "gone", text },
      false,
    ),
  );
  assert.equal(restarted.drafts.a, "later typing");
  assert.equal(queueItems(restarted, "a")[0].text, text);
  assert.equal(queueItems(restarted, "a")[0].kind, "text");
  assert.deepEqual(recoverAfterRestart(restarted), restarted);
});

test("bounded annotation recovery leaves pending data intact and only rescues requested identity", () => {
  const text = annotatedText();
  const full = withQueue(
    { drafts: { a: "later typing" } },
    "a",
    Array.from({ length: 32 }, (_, index) => ({
      id: "q" + index,
      text: "queue " + index,
      kind: "text" as const,
    })),
  );
  const pending = reserveInput(
    full,
    "a",
    { id: "note", sessionId: "s", text },
    false,
  );
  const recovered = recoverDelivery(pending, "s");
  assert.equal(recovered.pendingInputs?.a?.[0].text, text);
  assert.equal(recovered.drafts.a, "later typing");
  assert.equal(queueItems(recovered, "a").length, 32);
  let mixed = reserveInput(
    { drafts: {} },
    "a",
    { id: "one", sessionId: "s", text },
    false,
  );
  mixed = reserveInput(mixed, "a", { id: "two", sessionId: "s", text }, false);
  const one = recoverDelivery(mixed, "s", undefined, "one");
  assert.equal(one.pendingInputs?.a?.[0].id, "two");
  assert.equal(queueItems(one, "a")[0].id, "one");
});

test("annotation Steer salvage keeps one input reversible and refuses to join independent messages", () => {
  const text = annotatedText();
  const state = reserveInput({ drafts: {} }, "a", {
    id: "one",
    sessionId: "s",
    text,
    isSteer: true,
  });
  assert.equal(cancelledSteer(state, "s", "retry")?.input.text, text);
  const multiple = reserveInput(state, "a", {
    id: "two",
    sessionId: "s",
    text: "other instruction",
    isSteer: true,
  });
  assert.equal(cancelledSteer(multiple, "s", "retry"), undefined);
  const recovered = recoverDelivery(multiple, "s");
  assert.equal(queueItems(recovered, "a")[0].text, text);
  assert.equal(recovered.drafts.a, "other instruction");
  const malformed = text.replace('version="1"', 'version="2"');
  assert.equal(
    recoverDelivery(
      reserveInput({ drafts: {} }, "a", {
        id: "bad",
        sessionId: "s",
        text: malformed,
      }),
      "s",
    ).drafts.a,
    malformed,
  );
});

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
test("annotation queue handoff and known rejection never touch the ordinary left draft", () => {
  const original = { drafts: { a: "unsent left text" } };
  const row = {
    id: "annotation-1",
    text: "detached annotation",
    kind: "annotation" as const,
  };
  let state = checkedUI(withQueue(original, "a", [row]));
  assert.equal(state.drafts.a, original.drafts.a);
  assert.equal(queueItems(state, "a")[0].kind, "annotation");
  state = reserveInput(
    withQueue(state, "a", []),
    "a",
    {
      id: row.id,
      sessionId: "session",
      text: row.text,
      annotation: true,
    },
    false,
  );
  state = checkedUI(state);
  assert.equal(state.pendingInputs?.a?.[0].annotation, true);
  const ambiguous = recoverAfterRestart(state);
  assert.equal(ambiguous.pendingInputs?.a?.[0].id, row.id);
  assert.equal(queueItems(ambiguous, "a").length, 0);
  assert.equal(ambiguous.drafts.a, original.drafts.a);
  const knownRefusal = recoverDelivery(state, "session", "a");
  assert.equal(knownRefusal.drafts.a, original.drafts.a);
  assert.equal(queueItems(knownRefusal, "a")[0].kind, "annotation");
  assert.equal(queueItems(knownRefusal, "a")[0].id, row.id);
  const recorded = recordInput(state, "session", row.id);
  assert.equal(recorded.pendingInputs?.a, undefined);
  assert.equal(recorded.drafts.a, original.drafts.a);
});

test("annotation send does not re-arm unrelated paused queue messages", () => {
  assert(armAnnotationQueue(false, false, true, "new", "new"));
  assert(armAnnotationQueue(true, true, false, "old", "new"));
  assert(!armAnnotationQueue(false, false, false, "old", "new"));
  assert(!armAnnotationQueue(false, true, true, "new", "new"));
  assert(!armAnnotationQueue(false, false, true, "another", "new"));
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

test("image queue and pending recovery retain one input identity and never silently turn into text", () => {
  const images = [
    {
      id: "a".repeat(64),
      mime: "image/png",
      width: 1,
      height: 1,
      byte_len: 10,
    },
  ];
  const original = { drafts: {} };
  const queued = withQueue(original, "p:t", [
    { id: "q", text: "", kind: "text", images },
  ]);
  assert.deepEqual(queueItems(queued, "p:t")[0].images, images);
  const pending = reserveInput(queued, "p:t", {
    id: "s",
    sessionId: "connection",
    text: "look",
    isSteer: true,
    images,
  });
  assert.equal(cancelledSteer(pending, "connection", "retry"), undefined);
  const recovered = recoverDelivery(pending, "connection", "p:t");
  assert.deepEqual(
    queueItems(recovered, "p:t").map((q) => q.id),
    ["s", "q"],
  );
  assert.deepEqual(queueItems(recovered, "p:t")[0].images, images);
  assert.equal(recovered.drafts["p:t"], undefined);
});

test("ordinary image Steer cancellation rescues only complete prepared payload once", () => {
  const images = [
    {
      id: "b".repeat(64),
      mime: "image/png",
      width: 1,
      height: 1,
      byte_len: 10,
    },
  ];
  const state = reserveInput({ drafts: { k: "" } }, "k", {
    id: "image",
    sessionId: "s",
    text: "",
    images,
    isSteer: true,
  });
  assert.equal(
    cancelledSteer(state, "s", "new", () => false),
    undefined,
  );
  const rescued = cancelledSteer(state, "s", "new", () => true)!;
  assert.equal(rescued.input.id, "image");
  assert.deepEqual(rescued.input.images, images);
  assert.equal(rescued.input.text, "");
  assert.equal(
    cancelledSteer(rescued.state, "s", "again", () => true),
    undefined,
  );
  assert.equal(
    cancelledSteer(recordInput(state, "s", "image"), "s", "again", () => true),
    undefined,
  );
  const checked = checkedUI(
    withQueue({ drafts: {} }, "p:t", [
      { id: "q", kind: "text", text: "", images },
    ]),
  );
  assert.deepEqual(checked.queuedImages?.["p:t"], [images]);
  assert.throws(
    () =>
      checkedUI({
        ...checked,
        queuedImages: { "p:t": [[{ ...images[0], key: "expired" }]] },
      }),
    /invalid_input_images/,
  );
});
