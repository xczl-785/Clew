import { readFile, readdir } from "node:fs/promises";
import path from "node:path";
import postcss from "postcss";
import tailwindcss from "@tailwindcss/postcss";

// One CSS compiler for the packaged app and the source-sharing preview.
// Only the foundation entry is compiled; third-party styles keep their own cascade.
export function rendererStyles() {
  return {
    name: "clew-tailwind-foundation",
    setup(build) {
      build.onLoad(
        { filter: /[/\\]styles[/\\]index\.css$/ },
        async ({ path: from }) => {
          const renderer = path.dirname(path.dirname(from));
          const result = await postcss([
            tailwindcss({ optimize: false }),
          ]).process(await readFile(from, "utf8"), { from, map: false });
          const watchFiles = new Set([from]);
          const watchDirs = new Set();
          async function watchSource(dir) {
            watchDirs.add(dir);
            for (const entry of await readdir(dir, { withFileTypes: true })) {
              const file = path.join(dir, entry.name);
              if (entry.isDirectory()) await watchSource(file);
              else if (/\.(css|tsx?|html)$/.test(file)) watchFiles.add(file);
            }
          }
          await watchSource(renderer);
          for (const message of result.messages)
            if (message.type === "dependency") watchFiles.add(message.file);
          return {
            contents: result.css,
            loader: "css",
            resolveDir: path.dirname(from),
            watchFiles: [...watchFiles],
            watchDirs: [...watchDirs],
          };
        },
      );
    },
  };
}
