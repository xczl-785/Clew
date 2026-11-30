import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
// Reuse exactly the CLI's native helper layout, licenses and fail-closed resolver.
// The staging root is private to this checkout. Never install into ~/.cargo or mutate PATH.
const desktop = fileURLToPath(new URL("..", import.meta.url)),
  cwd = path.dirname(desktop),
  dest = path.join(desktop, "resources"),
  release = process.argv.includes("--release");
const windows = process.platform === "win32";
const args = windows
  ? [
      "-NoProfile",
      "-NonInteractive",
      "-File",
      path.join(cwd, "scripts", "dev-install.ps1"),
      "-InstallRoot",
      dest,
      "-NoPathUpdate",
      ...(release ? ["-Release"] : []),
    ]
  : [
      path.join(cwd, "scripts", "dev-install.sh"),
      "--install-root",
      dest,
      ...(release ? ["--release"] : []),
    ];
const result = spawnSync(windows ? "powershell.exe" : "bash", args, {
  cwd,
  stdio: "inherit",
  windowsHide: true,
});
if (result.error) console.error(result.error.message);
process.exit(result.status ?? 1);
