import type { ShellUI } from "../shared";

const DRAFT_DEBOUNCE_MS = 180;

/** The window's write ordering. Main still owns disk atomicity and close tokens. */
export function createShellUIPersistence(
  read: () => ShellUI,
  isLoaded: () => boolean,
  save: (state: ShellUI) => Promise<void>,
  reportSaveFailure: (error: unknown) => void,
) {
  let debounce: ReturnType<typeof setTimeout> | undefined;
  let tail = Promise.resolve();
  const queue = (report: (error: unknown) => void) => {
    const snapshot = read();
    const saved = tail.then(() => save(snapshot));
    tail = saved.catch(report);
    return saved;
  };
  return {
    scheduleDraftSave() {
      if (!isLoaded()) return;
      clearTimeout(debounce);
      debounce = setTimeout(
        () => void queue(reportSaveFailure),
        DRAFT_DEBOUNCE_MS,
      );
    },
    persistBeforeDelivery() {
      clearTimeout(debounce);
      return queue(() => {});
    },
    snapshotForClose() {
      return isLoaded() ? read() : null;
    },
    flushOnPageHide() {
      if (!debounce || !isLoaded()) return;
      clearTimeout(debounce);
      debounce = undefined;
      // The page may unload immediately. Forward the live snapshot directly;
      // do not substitute a queued save for main's existing close handshake.
      void save(read()).catch(() => {});
    },
  };
}
