// Run from desktop; CLEW_QA_TMPDIR is mandatory. Optional public HTTPS is opt-in.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
const desktop = fileURLToPath(new URL("../..", import.meta.url));
assert(path.isAbsolute(process.env.CLEW_QA_TMPDIR ?? ""));
const slot = await mkdtemp(
  path.join(process.env.CLEW_QA_TMPDIR, "browser-audit-"),
);
try {
  const entry = path.join(slot, "main.cjs");
  const key = path.join(slot, "fixture-key.pem"),
    cert = path.join(slot, "fixture-cert.pem");
  execFileSync(
    "openssl",
    [
      "req",
      "-x509",
      "-newkey",
      "rsa:2048",
      "-nodes",
      "-keyout",
      key,
      "-out",
      cert,
      "-days",
      "1",
      "-subj",
      "/CN=localhost",
    ],
    { stdio: "ignore" },
  );
  await build({
    entryPoints: [
      path.join(desktop, "test/fixtures/browser-boundary-audit.ts"),
    ],
    bundle: true,
    platform: "node",
    format: "cjs",
    external: ["electron"],
    outfile: entry,
  });
  const userData = path.join(slot, "profile");
  const child = spawn(
    createRequire(import.meta.url)("electron"),
    [
      entry,
      "--user-data-dir=" + userData,
      "--host-resolver-rules=" +
        [
          "MAP preview-private.invalid 127.0.0.1",
          process.env.CLEW_QA_PUBLIC_DNS_RULES,
        ]
          .filter(Boolean)
          .join(","),
    ],
    {
      env: {
        PATH: process.env.PATH,
        ...(process.env.SystemRoot
          ? { SystemRoot: process.env.SystemRoot }
          : {}),
        HOME: slot,
        USERPROFILE: slot,
        TMPDIR: slot,
        CLEW_QA_NATIVE_USER_DATA: userData,
        CLEW_QA_TLS_KEY: key,
        CLEW_QA_TLS_CERT: cert,
        CLEW_BROWSER_TEST_PUBLIC: process.env.CLEW_BROWSER_TEST_PUBLIC ?? "0",
      },
      stdio: "inherit",
    },
  );
  console.log("ISOLATED_ELECTRON_PID " + child.pid);
  console.log(
    "PUBLIC_DNS_CONDITION " +
      (process.env.CLEW_QA_PUBLIC_DNS_RULES
        ? "isolated explicit public DNS mapping"
        : "system default"),
  );
  const timer = setTimeout(() => child.kill(), 90000);
  try {
    assert.equal(
      await new Promise((resolve, reject) => {
        child.once("error", reject);
        child.once("exit", resolve);
      }),
      0,
    );
  } finally {
    clearTimeout(timer);
  }
} finally {
  await rm(slot, { recursive: true, force: true });
}
