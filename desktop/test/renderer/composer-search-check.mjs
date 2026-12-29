// Headless Chromium checks for the real composer candidate components.
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { chromium } from "playwright-core";
import { rendererStyles } from "../../scripts/renderer-styles.mjs";

const executablePath = process.env.CHROME_BIN;
assert(executablePath, "Set CHROME_BIN to an isolated-use Chrome/Chromium");
const { outputFiles } = await build({
  stdin: {
    resolveDir: fileURLToPath(new URL("../../src/renderer/", import.meta.url)),
    loader: "tsx",
    contents: `
      import React, { useRef, useState } from "react";
      import "./styles/index.css";
      import { createRoot } from "react-dom/client";
      import { InlineSkills } from "./InlineSkills";
      import { InlineReferences } from "./Extensions";
      const items = ["One", "Two"].map((origin) => ({
        id: "fixture-skill-" + origin,
        name: "review-code",
        displayName: "Review Code",
        source: "project",
        origin,
        enabled: true,
      }));
      window.searchFixture = { picks: [], queries: [], loaded: 0 };
      const paths = async (_project, query) => {
        window.searchFixture.queries.push(query);
        return {
          status: "ready",
          items: query === "MiX" ? [{ path: "src/MixedCase.ts", isDirectory: false }] : [],
        };
      };
      window.clew = {
        skills: async () => {
          window.searchFixture.loaded++;
          return { items, complete: true, diagnosticCount: 0 };
        },
        fileCandidates: paths,
        projectFileCandidates: paths,
      };
      function Composer() {
        const inputRef = useRef(null);
        const [draft, setDraft] = useState("");
        return <form style={{position: "fixed", top: 400, left: 20, width: 500}}>
          <textarea ref={inputRef} value={draft} onChange={(event) => setDraft(event.target.value)} />
          <InlineSkills projectId="fixture" inputRef={inputRef} draft={draft} bindings={[]}
            onPick={(token, skill) => {
              window.searchFixture.picks.push(skill);
              setDraft(current => current.slice(0, token.start) + "$" + skill.name + " " + current.slice(token.end));
            }}
          />
          <InlineReferences projectId="fixture" inputRef={inputRef} draft={draft} onChange={setDraft} />
        </form>;
      }
      createRoot(document.getElementById("root")).render(<Composer />);
    `,
  },
  outdir: "out",
  write: false,
  bundle: true,
  jsx: "automatic",
  plugins: [rendererStyles()],
});

const browser = await chromium.launch({
  executablePath,
  headless: true,
  args: [
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
  ],
});
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(5000);
  page.on("pageerror", (error) => console.error(error));
  await page.setContent('<div id="root"></div>');
  await page.addStyleTag({
    content: outputFiles.find((file) => file.path.endsWith(".css")).text,
  });
  await page.addScriptTag({
    content: outputFiles.find((file) => file.path.endsWith(".js")).text,
  });
  const input = page.locator("textarea");
  const skills = page.getByTestId("inline-skills");
  const options = skills.getByRole("option");
  const rows = async (draft) => {
    await input.fill(draft);
    await options.nth(1).waitFor();
    return options.allTextContents();
  };
  const lower = await rows("$rc");
  assert.deepEqual(await rows("$rC"), lower);
  assert.deepEqual(await rows("$RC"), lower);
  assert.deepEqual(await rows("$REV"), lower);
  await input.press("ArrowDown");
  await input.press("Enter");
  assert.equal(await input.inputValue(), "$review-code ");
  assert.deepEqual(await page.evaluate(() => window.searchFixture.picks), [
    { id: "fixture-skill-Two", name: "review-code" },
  ]);
  const loads = await page.evaluate(() => window.searchFixture.loaded);
  await input.fill("$HOME");
  await page.waitForFunction(
    (previous) => window.searchFixture.loaded > previous,
    loads,
  );
  assert.equal(await skills.count(), 0);
  assert.equal(
    await input.evaluate((element) =>
      element.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "ArrowDown",
          cancelable: true,
          bubbles: true,
        }),
      ),
    ),
    true,
  );
  await input.fill("@MiX");
  await page.getByRole("option", { name: "src/MixedCase.ts" }).waitFor();
  await input.press("Tab");
  assert.equal(await input.inputValue(), "src/MixedCase.ts ");
  assert(
    (await page.evaluate(() => window.searchFixture.queries)).includes("MiX"),
  );
  console.log(
    "PASS: mixed/uppercase Skill queries, exact duplicate ID, unmatched uppercase, and original file path",
  );
} finally {
  await browser.close();
}
