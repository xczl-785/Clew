import assert from "node:assert/strict";

/** Drive the same buttons and focus behavior used in the packaged app. */
export async function observeConfirmations(
  app,
  { accept = () => false, legacy = false } = {},
) {
  const seen = [];
  if (legacy) {
    // The frozen comparison build predates the Clew window.
    await app.evaluate(({ dialog }) => {
      globalThis.qaLegacyConfirmations = [];
      dialog.showMessageBox = async (_owner, options) => {
        globalThis.qaLegacyConfirmations.push(options);
        return { response: options.cancelId };
      };
    });
    return {
      records: () =>
        app.evaluate(() => globalThis.qaLegacyConfirmations.slice()),
    };
  }

  let failure;
  app.on("window", async (window) => {
    try {
      // A native BrowserWindow may be announced while still on about:blank.
      // Observe the actual confirmation page, not that initial document.
      const isConfirmation = await window
        .waitForURL("**/confirmation.html", {
          waitUntil: "domcontentloaded",
          timeout: 5000,
        })
        .then(
          () => true,
          () => false,
        );
      if (!isConfirmation) return;
      const title = window.locator("#confirmation-title");
      const cancel = window.locator("#confirmation-cancel");
      const proceed = window.locator("#confirmation-accept");
      await window.waitForFunction(() => {
        const button = document.querySelector("#confirmation-cancel");
        return document.activeElement === button;
      });
      const message = await title.innerText();
      const record = {
        message,
        title: message,
        detail: await window.locator("#confirmation-detail").textContent(),
        buttons: [await cancel.innerText(), await proceed.innerText()],
        cancelId: 0,
        defaultId: 0,
      };
      assert.ok(message && record.buttons.every(Boolean));
      await (accept(record) ? proceed : cancel).click().catch((error) => {
        // The answer can destroy the window before Playwright returns.
        if (!window.isClosed()) throw error;
      });
      seen.push(record);
    } catch (error) {
      failure = error;
    }
  });
  return {
    records() {
      if (failure) throw failure;
      return seen.slice();
    },
  };
}
