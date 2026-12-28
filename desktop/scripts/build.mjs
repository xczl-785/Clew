import { build } from "esbuild";
import { rendererStyles } from "./renderer-styles.mjs";
import {
  chmod,
  mkdir,
  readFile,
  stat,
  writeFile,
  readdir,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
process.chdir(fileURLToPath(new URL("..", import.meta.url)));
await mkdir("dist/renderer", { recursive: true });
if (process.platform === "darwin") {
  // node-pty 1.1.0's npm tarball strips the macOS helper's executable bit.
  // Repair the installed, version-locked helper before dev or ASAR packaging.
  for (const dir of [
    "prebuilds/darwin-arm64",
    "prebuilds/darwin-x64",
    "build/Release",
  ]) {
    const helper = path.join("node_modules/node-pty", dir, "spawn-helper");
    const info = await stat(helper).catch((e) => {
      if (e.code !== "ENOENT") throw e;
    });
    if (info?.isFile() && !(info.mode & 0o100))
      await chmod(helper, info.mode | 0o111);
  }
}
const nodeBase = {
  bundle: true,
  platform: "node",
  format: "cjs",
  external: ["electron", "node-pty"],
  target: "node22",
  logLevel: "info",
};
const [, , web] = await Promise.all([
  build({
    ...nodeBase,
    entryPoints: ["src/main/index.ts"],
    outfile: "dist/main.cjs",
  }),
  build({
    ...nodeBase,
    entryPoints: ["src/preload.ts"],
    outfile: "dist/preload.cjs",
  }),
  build({
    entryPoints: ["src/renderer/index.tsx"],
    outfile: "dist/renderer/index.js",
    bundle: true,
    metafile: true,
    plugins: [rendererStyles()],
    minify: true,
    platform: "browser",
    jsx: "automatic",
    target: "chrome134",
    define: {
      "process.env.NODE_ENV": '"production"',
      __CLEW_UI_KIT__: "false",
    },
    logLevel: "info",
  }),
  build({
    ...nodeBase,
    entryPoints: ["src/credential-preload.ts"],
    outfile: "dist/credential-preload.cjs",
  }),
  build({
    ...nodeBase,
    entryPoints: ["src/browser-annotation-preload.ts"],
    outfile: "dist/browser-annotation-preload.cjs",
  }),
  build({
    ...nodeBase,
    entryPoints: ["src/confirmation-preload.ts"],
    outfile: "dist/confirmation-preload.cjs",
  }),
]);
await writeFile(
  "dist/renderer/credential.html",
  await readFile("src/renderer/credential.html"),
);
await writeFile(
  "dist/renderer/confirmation.html",
  await readFile("src/renderer/confirmation.html"),
);
await writeFile(
  "dist/renderer/browser-annotation-editor.html",
  await readFile("src/renderer/browser-annotation-editor.html"),
);
const html = await readFile("src/renderer/index.html", "utf8");
if (!/<head[\s>]/i.test(html))
  throw new Error("renderer requires an HTML head");
// Collect attribution for the packages actually embedded in the browser output.
// NPM "devDependencies" are build inputs here; their shipped code is still licensed.
const roots = new Set([
  "node_modules/node-pty",
  "node_modules/node-addon-api",
  "node_modules/tailwindcss",
]);
for (const file of Object.keys(web.metafile.inputs)) {
  const rel = file.split(path.sep).join("/"),
    i = rel.lastIndexOf("node_modules/");
  if (i < 0) continue;
  const suffix = rel.slice(i + 13).split("/"),
    s = suffix[0]?.startsWith("@") ? suffix.slice(0, 2) : suffix.slice(0, 1);
  if (s.length && s[0])
    roots.add(rel.slice(0, i) + "node_modules/" + s.join("/"));
}
const notices = [];
for (const root of [...roots].sort()) {
  const pkg = JSON.parse(
    await readFile(path.join(root, "package.json"), "utf8"),
  );
  const names = (await readdir(root))
    .filter((n) => /^(licen[sc]e|copying|notice)([._-].*)?$/i.test(n))
    .sort();
  if (!names.length)
    throw Error("No license file for shipped dependency: " + pkg.name);
  for (const n of names)
    notices.push(
      "=== " +
        pkg.name +
        " " +
        pkg.version +
        " (" +
        n +
        ") ===\n" +
        (await readFile(path.join(root, n), "utf8")),
    );
}
notices.push(
  "=== models.dev (bundled multi-provider model reference) ===\n" +
    (await readFile("../third_party/models-dev/LICENSE", "utf8")),
);
notices.push(
  "=== Google Cloud authentication (Rust sidecar) ===\n" +
    (await readFile("../licenses/google-cloud-auth/LICENSES.txt", "utf8")),
);
await writeFile("dist/THIRD-PARTY-NOTICES.txt", notices.join("\n\n"));
await writeFile("dist/renderer/index.html", html);
