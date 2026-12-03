import { randomUUID } from "node:crypto";
import { constants } from "node:fs";
import { access } from "node:fs/promises";
import path from "node:path";
import { userInfo } from "node:os";
import type { IPty } from "node-pty";
import type { TerminalEvent } from "../shared";

const nativePlatform = process.platform;
const windows = nativePlatform === "win32";
const maxTerminals = 12;

async function localShell() {
  if (windows) {
    const root = process.env.SystemRoot;
    if (!root || !path.isAbsolute(root))
      throw Error("terminal_shell_unavailable");
    const file = path.join(
      root,
      "System32",
      "WindowsPowerShell",
      "v1.0",
      "powershell.exe",
    );
    await access(file);
    return { file, args: ["-NoLogo"], label: "PowerShell" };
  }
  const configured = process.env.SHELL || userInfo().shell || "/bin/sh";
  if (!path.isAbsolute(configured)) throw Error("terminal_shell_unavailable");
  await access(configured, constants.X_OK);
  return { file: configured, args: ["-l"], label: path.basename(configured) };
}

type TerminalOwner = {
  document: number;
  valid: () => boolean;
  deliver: (event: TerminalEvent) => void;
};

type Entry = {
  id: string;
  project: string;
  owner: TerminalOwner;
  process: IPty;
  ready: boolean;
  pending: string;
  produced: number;
  acknowledged: number;
  stopped?: { code: number; signal?: number };
  stoppedEventSent: boolean;
  completion: Promise<void>;
  disposing?: Promise<void>;
  subscriptions: Array<{ dispose(): void }>;
};

function wait(p: Promise<void>, ms: number) {
  return new Promise<boolean>((resolve) => {
    const timer = setTimeout(() => resolve(false), ms);
    void p.then(() => {
      clearTimeout(timer);
      resolve(true);
    });
  });
}

export class LocalTerminals {
  private readonly entries = new Map<string, Entry>();
  private opening = 0;

  hasRunning(project: string) {
    return [...this.entries.values()].some(
      (entry) => entry.project === project && !entry.stopped,
    );
  }

  async open(
    project: string,
    cwd: string,
    owner: TerminalOwner,
    release: () => void,
  ) {
    if (this.entries.size + this.opening >= maxTerminals)
      throw Error("terminal_limit_reached");
    this.opening++;
    try {
      const shell = await localShell();
      if (!owner.valid()) throw Error("terminal_owner_changed");
      // Resolve from the normal node_modules location inside the app, not by
      // requiring node-pty through a rewritten app.asar.unpacked path.
      const { spawn } = require("node-pty") as typeof import("node-pty");
      const child = spawn(shell.file, shell.args, {
        cwd,
        cols: 80,
        rows: 24,
        name: "xterm-256color",
        encoding: "utf8",
        ...(windows ? { useConpty: true, useConptyDll: false } : {}),
      });
      let finished!: () => void;
      const id = randomUUID();
      const entry: Entry = {
        id,
        project,
        owner,
        process: child,
        ready: false,
        pending: "",
        produced: 0,
        acknowledged: 0,
        stoppedEventSent: false,
        completion: new Promise((resolve) => {
          finished = resolve;
        }),
        subscriptions: [],
      };
      this.entries.set(id, entry);
      entry.subscriptions.push(
        child.onData((data) => {
          // Only one chunk is in flight over IPC; pause the native readable
          // stream until xterm has consumed it, even if the tab is hidden.
          child.pause();
          entry.pending += data;
          this.pump(entry);
        }),
        child.onExit(({ exitCode, signal }) => {
          entry.stopped = { code: exitCode, signal };
          release();
          finished();
          this.pump(entry);
        }),
      );
      return { id, shell: shell.label };
    } finally {
      this.opening--;
    }
  }

  private get(document: number, id: unknown) {
    if (typeof id !== "string" || !/^[0-9a-f-]{36}$/.test(id))
      throw Error("terminal_unavailable");
    const entry = this.entries.get(id);
    if (!entry || entry.owner.document !== document || !entry.owner.valid())
      throw Error("terminal_unavailable");
    return entry;
  }

  private pump(e: Entry) {
    if (!e.ready || !e.owner.valid() || e.acknowledged !== e.produced) return;
    if (e.pending) {
      const data = e.pending;
      e.pending = "";
      e.owner.deliver({ id: e.id, kind: "data", seq: ++e.produced, data });
    } else if (e.stopped && !e.stoppedEventSent) {
      e.stoppedEventSent = true;
      e.owner.deliver({ id: e.id, kind: "exit", ...e.stopped });
    } else if (!e.stopped) e.process.resume();
  }

  ready(document: number, id: unknown) {
    const e = this.get(document, id);
    if (e.ready) return;
    e.ready = true;
    this.pump(e);
  }

  consumed(document: number, id: unknown, seq: unknown) {
    const e = this.get(document, id);
    if (typeof seq !== "number" || seq !== e.produced || seq <= e.acknowledged)
      throw Error("invalid_terminal_receipt");
    e.acknowledged = seq;
    this.pump(e);
  }

  write(document: number, id: unknown, data: unknown) {
    const e = this.get(document, id);
    if (typeof data !== "string" || !data.length || data.length > 65536)
      throw Error("invalid_terminal_input");
    if (e.ready && !e.stopped && !e.disposing) e.process.write(data);
  }

  resize(document: number, id: unknown, cols: unknown, rows: unknown) {
    const e = this.get(document, id);
    if (
      typeof cols !== "number" ||
      !Number.isSafeInteger(cols) ||
      cols < 2 ||
      cols > 512 ||
      typeof rows !== "number" ||
      !Number.isSafeInteger(rows) ||
      rows < 1 ||
      rows > 256
    )
      throw Error("invalid_terminal_size");
    if (
      !e.stopped &&
      !e.disposing &&
      (e.process.cols !== cols || e.process.rows !== rows)
    )
      e.process.resize(cols, rows);
  }

  running(document: number, id: unknown) {
    return !this.get(document, id).stopped;
  }

  close(document: number, id: unknown) {
    return this.stop(this.get(document, id));
  }

  private stop(e: Entry): Promise<void> {
    if (e.disposing) return e.disposing;
    const done = async () => {
      if (!e.stopped) {
        // A Close is not Ctrl+C. Close the attached terminal/session, and wait
        // for the operating system to report exit before forgetting the tab.
        e.process.kill();
        if (!(await wait(e.completion, windows ? 2500 : 650))) {
          if (!windows && !e.stopped) e.process.kill("SIGKILL");
          if (!(await wait(e.completion, 1800)))
            throw Error("terminal_close_timeout");
        }
      }
      for (const sub of e.subscriptions) sub.dispose();
      this.entries.delete(e.id);
    };
    e.disposing = done().catch((error) => {
      e.disposing = undefined;
      throw error;
    });
    return e.disposing;
  }

  async drain(document?: number) {
    await Promise.allSettled(
      [...this.entries.values()]
        .filter(
          (entry) =>
            document === undefined || entry.owner.document === document,
        )
        .map((entry) => this.stop(entry)),
    );
  }

  removeProject(project: string) {
    for (const entry of this.entries.values())
      if (entry.project === project && entry.stopped) void this.stop(entry);
  }
}
