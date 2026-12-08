import type { Body, ShellUI } from "../shared";
import {
  queueItems,
  recordInput,
  settleQueueSteer,
  type ComposerDraft,
} from "./composer-delivery";

type Terminal = { success: boolean; cancelled: boolean };

type DeliveryEffects = {
  read: () => ShellUI;
  update: (change: (state: ShellUI) => ShellUI) => void;
  persistReceipt: () => void;
  attachSteeredSkills: (connection: string, input: ComposerDraft) => void;
  recordImages: (connection: string, inputId: string) => void;
  holdQueueOnTerminal: (connection: string) => void;
};

/** One per window. Shares the durable draft snapshot and consumes only admitted frames. */
export function createDeliveryCoordinator(effects: DeliveryEffects) {
  const waiting = new Set<string>();
  const terminals = new Map<string, Terminal>();
  const manualStarts = new Map<string, string>();
  const forgetManualStart = (connection: string, inputId: string) => {
    if (manualStarts.get(inputId) === connection) manualStarts.delete(inputId);
  };
  return {
    isWaiting: (connection: string) => waiting.has(connection),
    beginAttempt(connection: string, manualInput?: string) {
      waiting.add(connection);
      if (manualInput) manualStarts.set(manualInput, connection);
    },
    finishAttempt(connection: string) {
      waiting.delete(connection);
      const terminal = terminals.get(connection);
      terminals.delete(connection);
      return terminal;
    },
    bufferTerminal(connection: string, success: boolean, cancelled: boolean) {
      if (!waiting.has(connection)) return false;
      terminals.set(connection, { success, cancelled });
      return true;
    },
    isManualStart: (item: { id: string; sessionId: string }) =>
      manualStarts.get(item.id) === item.sessionId,
    forgetManualStart,
    clearManualStarts(connection: string) {
      let cleared = false;
      for (const [inputId, owner] of manualStarts) {
        if (owner !== connection) continue;
        manualStarts.delete(inputId);
        cleared = true;
      }
      return cleared;
    },
    acceptDurableEvent(connection: string, event: Body) {
      if (event.type === "input_recorded" && event.input_id) {
        const inputId = event.input_id;
        const recorded = Object.values(effects.read().pendingInputs ?? {})
          .flat()
          .find((item) => item.sessionId === connection && item.id === inputId);
        if (recorded?.isSteer && recorded.skills?.length)
          effects.attachSteeredSkills(connection, recorded);
        forgetManualStart(connection, inputId);
        effects.recordImages(connection, inputId);
        effects.update((state) => recordInput(state, connection, inputId));
        effects.persistReceipt();
      }
      const matched = Object.entries(effects.read().queuedSteers ?? {}).find(
        ([, claim]) =>
          claim.connection === connection &&
          claim.thread === event.thread &&
          claim.session === event.session &&
          claim.turn === event.turn,
      );
      if (!matched) return;
      const [key, claim] = matched;
      if (event.type === "input_recorded" && event.input_id === claim.id) {
        const queued = queueItems(effects.read(), key).find(
          (item) => item.id === claim.id,
        );
        if (queued?.skills?.length)
          effects.attachSteeredSkills(connection, queued);
        effects.update((state) =>
          settleQueueSteer(state, key, claim, "recorded"),
        );
        effects.persistReceipt();
      } else if (
        ["turn_completed", "turn_cancelled", "turn_failed"].includes(event.type)
      ) {
        // This terminal is ordered after all receipts in its durable scope.
        // Keep the original row; the claimed input is now known not recorded.
        effects.holdQueueOnTerminal(connection);
        effects.update((state) =>
          settleQueueSteer(state, key, claim, "not_recorded"),
        );
        effects.persistReceipt();
      }
    },
  };
}
