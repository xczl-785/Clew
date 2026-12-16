import test from "node:test";
import assert from "node:assert/strict";
import {
  toastNotice,
  dismissToastNotice,
  scheduleToastDismissal,
} from "../../src/renderer/toast-notice.ts";
test("same text is a new notification; stale expiry and close cannot clear its replacement", () => {
  const first = toastNotice("saved"),
    second = toastNotice("saved");
  assert.notEqual(first.id, second.id);
  assert.equal(dismissToastNotice(second, first.id), second);
  assert.equal(dismissToastNotice(second, second.id), null);
});
test("transient timeout is five seconds; cleanup cancels previous timer; errors can stay", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let current = toastNotice("saved");
  const dismiss = (id) => {
    current = dismissToastNotice(current, id);
  };
  const cleanup = scheduleToastDismissal(current, dismiss);
  t.mock.timers.tick(3000);
  current = toastNotice("saved");
  cleanup();
  scheduleToastDismissal(current, dismiss);
  t.mock.timers.tick(2000);
  assert(current);
  t.mock.timers.tick(2999);
  assert(current);
  t.mock.timers.tick(1);
  assert.equal(current, null);
  current = toastNotice("recovery requires attention", "persistent");
  scheduleToastDismissal(current, dismiss);
  t.mock.timers.tick(100000);
  assert(current);
  assert.equal(current.lifetime, "persistent");
});
