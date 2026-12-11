import {
  cp,
  lstat,
  mkdir,
  readFile,
  realpath,
  rm,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const experiments = path.join(desktop, "preview/experiments");
const [action, name] = process.argv.slice(2);
if (
  !["create", "discard"].includes(action) ||
  !/^[a-z0-9][a-z0-9-]{0,63}$/.test(name || "")
)
  throw Error(
    "Usage: npm run preview:experiment -- create|discard <lowercase-name>",
  );
const target = path.join(experiments, name);
if (action === "create") {
  await mkdir(experiments, { recursive: true });
  // mkdir without recursive refuses to overwrite an existing experiment.
  await mkdir(target);
  await cp(path.join(desktop, "src"), path.join(target, "src"), {
    recursive: true,
  });
  await mkdir(path.join(target, "preview"));
  for (const file of [
    "host.ts",
    "surface-bridge.ts",
    "index.html",
    "page.html",
    "fixtures",
  ])
    await cp(
      path.join(desktop, "preview", file),
      path.join(target, "preview", file),
      { recursive: true },
    );
  let commit = "unknown";
  try {
    commit = execFileSync("git", ["rev-parse", "HEAD"], {
      cwd: desktop,
      encoding: "utf8",
    }).trim();
  } catch {
    /* Also usable from a source archive. */
  }
  await writeFile(
    path.join(target, "experiment.json"),
    JSON.stringify(
      {
        kind: "clew-ui-experiment",
        name,
        createdAt: new Date().toISOString(),
        sourceCommit: commit,
        source: "working tree snapshot (includes local edits)",
      },
      null,
      2,
    ) + "\n",
  );
  await writeFile(
    path.join(target, "tsconfig.json"),
    JSON.stringify(
      {
        extends: "../../../tsconfig.json",
        include: ["src", "preview/**/*.ts"],
      },
      null,
      2,
    ) + "\n",
  );
  await writeFile(
    path.join(target, "README.md"),
    `# 需求实验：${name}\n\n本目录是创建时界面与示例环境的独立副本，不随正式源码更新。\n\n修改本目录 src/ 和 preview/，运行：\n\n\`npm run preview -- --experiment ${name}\`\n\n构建：\`npm run preview:build -- --experiment ${name}\`\n\n类型检查：\`npx tsc --noEmit -p preview/experiments/${name}/tsconfig.json\`\n\n命令均在 desktop 运行，默认端口 4177。正式落地可选择复用必要代码；基线按正式结果重建与核对，实验稿不直接覆盖基线。需求结束后可用 \`npm run preview:experiment -- discard ${name}\` 删除本稿。若还需保留设计证据，先把有用结论归入对应需求文档。\n`,
  );
  console.log(
    `Created independent UI experiment: ${target}\nnpm run preview -- --experiment ${name}`,
  );
} else {
  // A destructive operation is limited to an explicitly named, marked snapshot.
  const resolvedRoot = await realpath(experiments);
  const resolvedTarget = await realpath(target);
  if (
    (await lstat(target)).isSymbolicLink() ||
    path.dirname(resolvedTarget) !== resolvedRoot
  )
    throw Error("Refusing to remove a path outside the experiment directory");
  const metadata = JSON.parse(
    await readFile(path.join(target, "experiment.json"), "utf8"),
  );
  if (metadata.kind !== "clew-ui-experiment" || metadata.name !== name)
    throw Error("Refusing to remove an unmarked directory");
  await rm(resolvedTarget, { recursive: true });
  console.log(`Discarded UI experiment: ${name}`);
}
