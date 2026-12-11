import { context } from "esbuild";
import { createServer } from "node:http";
import { readFile, mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const root = fileURLToPath(
  new URL("../prototypes/browser-annotations/", import.meta.url),
);
await mkdir(path.join(root, "build"), { recursive: true });
const ctx = await context({
  absWorkingDir: root,
  entryPoints: ["index.tsx"],
  outfile: "build/index.js",
  bundle: true,
  jsx: "automatic",
  platform: "browser",
  target: "chrome134",
  sourcemap: true,
  logLevel: "info",
});
await ctx.rebuild();
if (process.argv.includes("--build")) {
  await ctx.dispose();
} else {
  await ctx.watch();
  const port = Number(process.env.CLEW_PROTOTYPE_PORT || 4175);
  createServer(async (req, res) => {
    const pathname = new URL(req.url || "/", "http://localhost").pathname;
    const file = pathname === "/" ? "index.html" : pathname.slice(1);
    if (
      ![
        "index.html",
        "build/index.js",
        "build/index.css",
        "build/index.js.map",
        "build/index.css.map",
      ].includes(file) &&
      !/^assets\/(heading|counter|nickname|submit|details|card|webpage)\.png$/.test(
        file,
      )
    ) {
      res.writeHead(404).end();
      return;
    }
    try {
      const data = await readFile(path.join(root, file));
      res.setHeader(
        "Content-Type",
        file.endsWith(".png")
          ? "image/png"
          : file.endsWith(".css")
            ? "text/css"
            : file.endsWith(".js")
              ? "text/javascript"
              : file.endsWith(".map")
                ? "application/json"
                : "text/html; charset=utf-8",
      );
      res.setHeader("Cache-Control", "no-store");
      res.end(data);
    } catch {
      res.writeHead(404).end();
    }
  }).listen(port, "127.0.0.1", () =>
    console.log(`Clew annotation prototype: http://localhost:${port}`),
  );
}
