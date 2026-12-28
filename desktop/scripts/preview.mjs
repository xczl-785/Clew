import { context } from "esbuild";
import { rendererStyles } from "./renderer-styles.mjs";
import { createServer } from "node:http";
import { mkdir, readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const args = process.argv.slice(2);
const option = (name) => {
  const at = args.indexOf(name);
  return at >= 0
    ? args[at + 1]
    : args.find((arg) => arg.startsWith(name + "="))?.slice(name.length + 1);
};
const experiment = option("--experiment");
if (
  (args.includes("--experiment") && !experiment) ||
  (experiment !== undefined && !/^[a-z0-9][a-z0-9-]{0,63}$/.test(experiment))
)
  throw Error("Experiment name: use 1–64 lowercase letters, digits or hyphens");
const sourceRoot = experiment
  ? path.join(desktop, "preview/experiments", experiment)
  : desktop;
if (experiment) {
  const metadata = JSON.parse(
    await readFile(path.join(sourceRoot, "experiment.json"), "utf8"),
  );
  if (metadata.kind !== "clew-ui-experiment" || metadata.name !== experiment)
    throw Error("Invalid experiment snapshot");
}
const preview = path.join(sourceRoot, "preview");
const source = (file) => path.join(sourceRoot, file);
const port = Number(
  option("--port") ||
    process.env.CLEW_PREVIEW_PORT ||
    (experiment ? 4177 : 4176),
);
const host = option("--host") || "127.0.0.1";
if (!Number.isInteger(port) || port < 1 || port > 65535)
  throw Error("Invalid preview port");
if (!["127.0.0.1", "localhost"].includes(host))
  throw Error("The fixture preview binds to loopback only");
await mkdir(path.join(preview, "build"), { recursive: true });
const base = {
  absWorkingDir: desktop,
  bundle: true,
  platform: "browser",
  format: "iife",
  target: "chrome134",
  jsx: "automatic",
  sourcemap: true,
  logLevel: "info",
};
const builds = await Promise.all([
  context({
    ...base,
    entryPoints: [source("src/renderer/index.tsx")],
    plugins: [rendererStyles()],
    define: { __CLEW_UI_KIT__: "true" },
    outfile: path.join(preview, "build/app.js"),
  }),
  context({
    ...base,
    entryPoints: [source("preview/host.ts")],
    outfile: path.join(preview, "build/host.js"),
  }),
  context({
    ...base,
    entryPoints: [source("src/browser-annotation-preload.ts")],
    outfile: path.join(preview, "build/surface.js"),
    plugins: [
      {
        name: "preview-only-electron-surface",
        setup(build) {
          build.onResolve({ filter: /^electron$/ }, () => ({
            path: path.join(preview, "surface-bridge.ts"),
          }));
        },
      },
    ],
  }),
]);
try {
  await Promise.all(builds.map((build) => build.rebuild()));
  if (args.includes("--build")) {
    await Promise.all(builds.map((build) => build.dispose()));
  } else {
    await Promise.all(builds.map((build) => build.watch()));
    const appCsp =
      "default-src 'none'; script-src 'self'; style-src 'self'; style-src-elem 'self' 'unsafe-inline'; style-src-attr 'unsafe-inline'; font-src 'self'; img-src 'self' data: blob:; connect-src 'self'; frame-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'";
    const surfaceCsp =
      "default-src 'none'; script-src 'self'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'";
    const csp = (html, value) => {
      const pattern =
        /(http-equiv="Content-Security-Policy"\s+content=")[^"]*(")/i;
      if (!pattern.test(html))
        throw Error("Preview expected an explicit source CSP");
      return html.replace(
        pattern,
        (_all, before, after) => before + value + after,
      );
    };
    const staticFiles = new Map([
      ["/", [path.join(preview, "index.html"), "text/html; charset=utf-8"]],
      ["/page/", [path.join(preview, "page.html"), "text/html; charset=utf-8"]],
      [
        "/fixtures/page.png",
        [path.join(preview, "fixtures/page.png"), "image/png"],
      ],
      ...[
        "app.js",
        "app.css",
        "host.js",
        "host.css",
        "surface.js",
        "surface.css",
        "app.js.map",
        "app.css.map",
        "host.js.map",
        "host.css.map",
        "surface.js.map",
        "surface.css.map",
      ].map((file) => [
        "/build/" + file,
        [
          path.join(preview, "build", file),
          file.endsWith(".css")
            ? "text/css"
            : file.endsWith(".map")
              ? "application/json"
              : "text/javascript",
        ],
      ]),
    ]);
    const server = createServer(async (req, res) => {
      const url = new URL(req.url || "/", "http://localhost");
      res.setHeader("Cache-Control", "no-store");
      res.setHeader("X-Content-Type-Options", "nosniff");
      if (url.pathname === "/favicon.ico") {
        res.writeHead(204).end();
        return;
      }
      try {
        if (url.pathname === "/app/" || url.pathname === "/app") {
          const html = csp(
            await readFile(source("src/renderer/index.html"), "utf8"),
            appCsp,
          )
            .replace('href="./index.css"', 'href="/build/app.css"')
            .replace(
              '<script src="./index.js" defer></script>',
              '<script src="/build/host.js" defer></script>\n    <script src="/build/app.js" defer></script>',
            );
          res.setHeader("Content-Type", "text/html; charset=utf-8");
          res.end(html);
          return;
        }
        if (url.pathname === "/surface/" || url.pathname === "/surface") {
          const html = csp(
            await readFile(
              source("src/renderer/browser-annotation-editor.html"),
              "utf8",
            ),
            surfaceCsp,
          ).replace(
            "</head>",
            '<script src="/build/surface.js" defer></script>\n</head>',
          );
          res.setHeader("Content-Type", "text/html; charset=utf-8");
          res.end(html);
          return;
        }
        const file = staticFiles.get(url.pathname);
        if (!file) {
          res.writeHead(404).end("Not found");
          return;
        }
        res.setHeader("Content-Type", file[1]);
        const content = await readFile(file[0]);
        res.end(
          url.pathname === "/"
            ? content
                .toString()
                .replace(
                  "共源预览",
                  experiment ? `需求实验：${experiment}` : "预览基线",
                )
                .replace(
                  "真实界面组件 · 仅示例数据 · 不连接真实宿主",
                  experiment
                    ? "独立副本 · 用完退出 · 不覆盖基线"
                    : "正式界面基线 · 新需求请复制实验 · 仅示例数据",
                )
            : content,
        );
      } catch (error) {
        if (error?.code === "ENOENT")
          res.writeHead(404).end("Preview asset not generated");
        else {
          console.error(error);
          res.writeHead(500).end("Preview source could not be prepared");
        }
      }
    });
    server.on("error", async (error) => {
      console.error(error);
      await Promise.all(builds.map((build) => build.dispose()));
      process.exitCode = 1;
    });
    server.listen(port, "127.0.0.1", () =>
      console.log(
        `Clew ${experiment ? `experiment ${experiment}` : "baseline"}: http://localhost:${port}\nEditable source: ${sourceRoot}`,
      ),
    );
    const close = async () => {
      server.close();
      await Promise.all(builds.map((build) => build.dispose()));
    };
    process.once("SIGINT", close);
    process.once("SIGTERM", close);
  }
} catch (error) {
  await Promise.all(builds.map((build) => build.dispose()));
  throw error;
}
