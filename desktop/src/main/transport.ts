import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { Buffer } from "node:buffer";
import type { PublicFrame, WorkingModel } from "../shared.ts";
import { liveNotice } from "./live-notice.ts";

import { FRAME_LIMIT } from "./transport-limits.ts";
export { FRAME_LIMIT } from "./transport-limits.ts";
type Obj = Record<string, unknown>;
const object = (v: unknown): v is Obj =>
  !!v && typeof v === "object" && !Array.isArray(v);
const workingModel = (raw: unknown): WorkingModel | undefined => {
  if (
    !object(raw) ||
    typeof raw.profile !== "string" ||
    typeof raw.model !== "string" ||
    typeof raw.name !== "string" ||
    !object(raw.reasoning)
  )
    return;
  const mode = raw.reasoning.mode,
    effort = raw.reasoning.effort;
  if (mode !== "off" && mode !== "enabled" && mode !== "service_default")
    return;
  if (
    effort !== undefined &&
    (mode !== "enabled" || typeof effort !== "string")
  )
    return;
  return {
    profile: raw.profile,
    model: raw.model,
    name: raw.name,
    ...(raw.userImages === true ? { userImages: true as const } : {}),
    ...(raw.userImagesPending === true && raw.userImages !== true
      ? { userImagesPending: true as const }
      : {}),
    reasoning: { mode, ...(effort ? { effort } : {}) },
  };
};
export function code(s: unknown, fallback: string): string {
  return typeof s === "string" && /^[a-z][a-z_0-9]{0,90}$/.test(s)
    ? s
    : fallback;
}
// Private process status shared with Rust's application entry. It is not a
// protocol frame and never comes from a human diagnostic or renderer input.
const DESKTOP_STARTUP_STATUS_ENV = "CLEW_DESKTOP_STARTUP_STATUS";
const DESKTOP_RESUME_WRITER_ACTIVE = 45;
export function startupFailure(
  exitCode: number | null,
  hasStdout: boolean,
  resume: boolean,
) {
  return resume && !hasStdout && exitCode === DESKTOP_RESUME_WRITER_ACTIVE
    ? "thread_already_active"
    : "sidecar_disconnected";
}
// Byte framing uses slices, not a string decoder per pipe chunk. A split UTF-8 scalar is one frame.
export class Decoder {
  private parts: Buffer[] = [];
  private n = 0;
  write(chunk: Buffer, emit: (frame: unknown) => void) {
    let start = 0;
    while (start < chunk.length) {
      const end = chunk.indexOf(10, start),
        stop = end < 0 ? chunk.length : end;
      const part = chunk.subarray(start, stop);
      this.n += part.length;
      if (this.n > FRAME_LIMIT) throw Error("frame_too_large");
      if (part.length) this.parts.push(part);
      if (end < 0) return;
      const bytes =
        this.parts.length === 1
          ? this.parts[0]
          : Buffer.concat(this.parts, this.n);
      this.parts = [];
      this.n = 0;
      emit(JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes)));
      start = end + 1;
    }
  }
  eof() {
    if (this.n) throw Error("truncated_frame");
  }
}
type Pending = {
  resolve: (v: unknown) => void;
  reject: (e: Error) => void;
  timer: NodeJS.Timeout;
};
export class Peer {
  readonly child: ChildProcessWithoutNullStreams;
  private next = 0;
  private seq = 0;
  private pending = new Map<number, Pending>();
  // At most one fork receipt may remain unknown. It cannot consume the Stop lane.
  private pendingFork: number | undefined;
  private pendingEdit: number | undefined;
  private ended = false;
  private deliberate = false;
  readonly done: Promise<void>;
  private finished!: () => void;
  constructor(
    file: string,
    args: string[],
    cwd: string,
    private notice: (frame: PublicFrame) => void,
  ) {
    this.done = new Promise<void>((r) => {
      this.finished = r;
    });
    const appServer = args[0] === "app-server" && args[1] === "--stdio";
    const resume = appServer && args[2] === "--resume" && Boolean(args[3]);
    this.child = spawn(file, args, {
      cwd,
      env: appServer
        ? {
            ...process.env,
            [DESKTOP_STARTUP_STATUS_ENV]: "1",
            CLEW_DESKTOP_PEER_HOST: "1",
          }
        : undefined,
      stdio: "pipe",
      windowsHide: true,
      shell: false,
    });
    const decoder = new Decoder();
    let hasStdout = false;
    this.child.stdout.on("data", (b: Buffer) => {
      hasStdout = true;
      try {
        decoder.write(b, (f) => this.frame(f));
      } catch {
        this.fail("invalid_sidecar_frame");
      }
    });
    this.child.stdout.on("end", () => {
      try {
        decoder.eof();
      } catch {
        this.fail("truncated_frame");
      }
    });
    this.child.stderr.resume(); // Drain diagnostics; they are not a state input.
    this.child.on("error", () => this.fail("sidecar_unavailable"));
    this.child.stdin.on("error", () => this.fail("sidecar_input_closed"));
    this.child.on("close", (exitCode) => {
      this.terminate(startupFailure(exitCode, hasStdout, resume));
      this.finished();
    });
  }
  private frame(f: unknown) {
    if (!object(f)) throw Error();
    if (f.kind === "response") {
      if (!Number.isSafeInteger(f.id) || !object(f.result)) throw Error();
      const p = this.pending.get(f.id as number);
      if (!p) throw Error();
      this.pending.delete(f.id as number);
      if (this.pendingFork === f.id) this.pendingFork = undefined;
      if (this.pendingEdit === f.id) this.pendingEdit = undefined;
      clearTimeout(p.timer);
      if (Object.hasOwn(f.result, "Ok")) p.resolve(f.result.Ok);
      else if (Object.hasOwn(f.result, "Err"))
        p.reject(Error(code(f.result.Err, "sidecar_request_failed")));
      else {
        p.reject(Error("invalid_response"));
        throw Error();
      }
      return;
    }
    const notice = liveNotice(f);
    if (!notice) throw Error("invalid_notice");
    if (
      notice.kind === "event" &&
      notice.seq !== 0 &&
      notice.seq !== ++this.seq
    )
      throw Error("out_of_sequence");
    this.notice(notice);
  }
  private terminate(why: string) {
    if (this.ended) return;
    this.ended = true;
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(Error(why));
    }
    this.pending.clear();
    this.pendingFork = undefined;
    this.pendingEdit = undefined;
    if (!this.deliberate) this.notice({ kind: "disconnected", reason: why });
  }
  private fail(why: string) {
    this.terminate(why);
    this.child.kill();
  }
  async ask(command: Obj, deadline = 20000): Promise<unknown> {
    return this.request(command, deadline);
  }
  /** A slow fork must not kill the source task. Keep one bounded late receipt. */
  async askFork(command: Obj, deadline = 20000): Promise<unknown> {
    if (this.pendingFork !== undefined) throw Error("fork_request_in_progress");
    return this.request(command, deadline, "fork");
  }
  async askEdit(command: Obj, deadline = 20000): Promise<unknown> {
    if (this.pendingEdit !== undefined) throw Error("edit_pending_turn");
    return this.request(command, deadline, "edit");
  }
  private async request(
    command: Obj,
    deadline: number,
    soft?: "fork" | "edit",
  ): Promise<unknown> {
    if (this.ended) throw Error("session_released");
    if (this.pending.size >= 20) throw Error("requests_in_flight");
    const id = ++this.next,
      line = JSON.stringify({ id, command });
    if (Buffer.byteLength(line) > FRAME_LIMIT) throw Error("input_too_large");
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (soft) reject(Error(soft + "_result_unknown"));
        else this.fail("sidecar_timeout");
      }, deadline);
      timer.unref();
      this.pending.set(id, { resolve, reject, timer });
      if (soft === "fork") this.pendingFork = id;
      if (soft === "edit") this.pendingEdit = id;
      this.child.stdin.write(line + "\n", (err) => {
        if (err) this.fail("sidecar_input_closed");
      });
    });
  }
  async hello(): Promise<{
    repo: string;
    thread: string | null;
    restored: null;
    committedBytes?: number;
    workingModel?: WorkingModel;
    desktopDisplay?: true;
    desktopBrowserControl?: true;
    conversationFork?: true;
    editSentInput?: true;
  }> {
    const h = await this.ask({ method: "hello_identity", version: 1 });
    if (
      !object(h) ||
      h.version !== 1 ||
      typeof h.repo !== "string" ||
      (h.thread !== null && typeof h.thread !== "string") ||
      h.restored !== null
    ) {
      this.fail("incompatible_sidecar");
      throw Error("incompatible_sidecar");
    }
    const selected = workingModel(h.workingModel);
    return {
      repo: h.repo as string,
      thread: h.thread as string | null,
      restored: null,
      ...(typeof h.committed_bytes === "number" &&
      Number.isSafeInteger(h.committed_bytes) &&
      h.committed_bytes > 0
        ? { committedBytes: h.committed_bytes }
        : {}),
      ...(h.desktopDisplay === true ? { desktopDisplay: true as const } : {}),
      ...(h.desktopBrowserControl === true
        ? { desktopBrowserControl: true as const }
        : {}),
      ...(h.conversationFork === true
        ? { conversationFork: true as const }
        : {}),
      ...(h.editSentInput === true ? { editSentInput: true as const } : {}),
      ...(selected ? { workingModel: selected } : {}),
    };
  }
  async close() {
    this.deliberate = true;
    if (!this.ended) {
      try {
        await this.ask({ method: "close" }, 5000);
      } finally {
        this.child.stdin.end();
      }
    }
    if (this.child.exitCode === null && !this.child.signalCode) {
      const term = setTimeout(() => this.child.kill(), 1500);
      const hard = setTimeout(() => this.child.kill("SIGKILL"), 3500);
      try {
        await this.done;
      } finally {
        clearTimeout(term);
        clearTimeout(hard);
      }
    } else await this.done;
  }
  // Called on handshake/protocol failure; never keep an orphaned exclusive writer.
  async dispose() {
    this.deliberate = true;
    this.child.stdin.destroy();
    this.child.kill();
    const t = setTimeout(() => this.child.kill("SIGKILL"), 1200);
    try {
      await this.done;
    } finally {
      clearTimeout(t);
    }
  }
}

// Bound short-lived catalog children. Opening many project drawers must not fan out
// an unrestricted number of OS processes; live session commands do not share this queue.
const dataWaiters: (() => void)[] = [];
let dataRunning = 0;
async function dataSlot(immediate: boolean) {
  if (dataRunning < 6) {
    dataRunning++;
    return;
  }
  if (immediate || dataWaiters.length >= 64) throw Error("data_queue_full");
  await new Promise<void>((r) => dataWaiters.push(r));
}
function releaseDataSlot() {
  const next = dataWaiters.shift();
  if (next) next();
  else dataRunning--;
}
export async function query(
  file: string,
  request: Obj,
  options: {
    timeoutMs?: number;
    immediate?: boolean;
    signal?: AbortSignal;
  } = {},
): Promise<unknown> {
  await dataSlot(options.immediate === true);
  try {
    options.signal?.throwIfAborted();
    return await runQuery(
      file,
      request,
      options.timeoutMs ?? 30_000,
      options.signal,
    );
  } finally {
    releaseDataSlot();
  }
}
function dataReply(parts: Buffer[], status: number | null): Obj {
  let obj: unknown;
  try {
    obj = JSON.parse(Buffer.concat(parts).toString("utf8"));
  } catch {
    throw Error("invalid_data_reply");
  }
  if (!object(obj)) throw Error("invalid_data_reply");
  if (status !== 0 || obj.error) {
    const reply = object(obj.error) ? obj.error : undefined;
    const failure = code(reply?.code, "data_query_failed");
    const limit = reply?.limitExceeded;
    if (
      failure === "plugin_package_too_large" &&
      object(limit) &&
      typeof limit.kind === "string" &&
      /^(file_bytes|bundle_bytes|entries|scan_entries|response_bytes|skills)$/.test(
        limit.kind,
      ) &&
      typeof limit.actual === "string" &&
      /^\d{1,20}$/.test(limit.actual) &&
      typeof limit.limit === "string" &&
      /^\d{1,20}$/.test(limit.limit)
    )
      throw Error(`${failure}:${limit.kind}:${limit.actual}:${limit.limit}`);
    throw Error(failure);
  }
  return obj;
}

function runQuery(
  file: string,
  request: Obj,
  timeoutMs: number,
  signal?: AbortSignal,
): Promise<unknown> {
  const stdin = Buffer.from(JSON.stringify(request) + "\n", "utf8");
  const memory = request.op === "projectMemory";
  const requestLimit = memory ? 6 * 1024 * 1024 + 65_536 : 65_536;
  const responseLimit = memory ? 8 * 1024 * 1024 : FRAME_LIMIT;
  if (stdin.length > requestLimit) {
    stdin.fill(0);
    return Promise.reject(Error("invalid_data_query"));
  }
  return new Promise((resolve, reject) => {
    const child = spawn(file, ["desktop-data"], {
        stdio: "pipe",
        windowsHide: true,
        shell: false,
      }),
      parts: Buffer[] = [];
    let bytes = 0,
      settled = false;
    const abort = () => {
      child.kill();
    };
    const settle = (f: () => void) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        signal?.removeEventListener("abort", abort);
        f();
      }
    };
    const timer = setTimeout(() => {
      child.kill();
      settle(() => reject(Error("data_query_timeout")));
    }, timeoutMs);
    timer.unref();
    child.stdout.on("data", (b: Buffer) => {
      bytes += b.length;
      if (bytes > responseLimit) {
        child.kill();
        settle(() => reject(Error("data_page_too_large")));
      } else parts.push(b);
    });
    child.stderr.resume();
    child.on("error", () => settle(() => reject(Error("sidecar_unavailable"))));
    child.stdin.on("error", () => {});
    child.on("close", (status) =>
      settle(() => {
        try {
          signal?.throwIfAborted();
          resolve(dataReply(parts, status));
        } catch (e) {
          reject(e);
        }
      }),
    );
    signal?.addEventListener("abort", abort, { once: true });
    // Short lived private pipe only, never argv, env, ShellUI, or diagnostics.
    // Node/structured-clone may make transient copies; do not promise wiping
    // their internal memory. Clear the buffer we do own after use.
    child.stdin.end(stdin, () => stdin.fill(0));
  });
}

// Unlike ordinary desktop-data, a probe may own a restricted process group.
// The private pipe is also its control fence: EOF requests cooperative cleanup.
// An app-side deadline bounds the visible wait, never signals or kills the
// probe owner. Keep its separate close fence until the actual sidecar exits.
export type McpProbeFlight = {
  result: Promise<unknown>;
  closed: Promise<void>;
  cancel: () => void;
};

export function startMcpProbe(
  file: string,
  request: { repo?: string; version: string; id: string },
): McpProbeFlight {
  const { repo, version, id } = request;
  const input = Buffer.from(
    JSON.stringify({ op: "mcpCheck", repo, version, id }) + "\n",
  );
  if (input.length > 65_536) throw Error("invalid_data_query");
  const child = spawn(file, ["desktop-data", "--mcp-probe"], {
    stdio: "pipe",
    windowsHide: true,
    shell: false,
  });
  let stopping = false;
  const cancel = () => {
    if (stopping) return;
    stopping = true;
    child.stdin.end();
  };
  const closed = new Promise<void>((resolve) =>
    child.once("close", () => resolve()),
  );
  const result = new Promise<unknown>((resolve, reject) => {
    const parts: Buffer[] = [];
    let bytes = 0,
      settled = false;
    const settle = (complete: () => void) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      complete();
    };
    // Rust owns 12s discovery + 2s real reclamation. Allow those budgets
    // before declaring our transport unavailable and requesting EOF cleanup.
    const timer = setTimeout(() => {
      cancel();
      settle(() => reject(Error("mcp_probe_timeout")));
    }, 18_000);
    timer.unref();
    child.stdout.on("data", (b: Buffer) => {
      if (settled) return;
      bytes += b.length;
      if (bytes > 128 * 1024) {
        cancel();
        settle(() => reject(Error("data_page_too_large")));
      } else parts.push(b);
    });
    child.stderr.resume();
    child.once("error", () => {
      cancel();
      settle(() => reject(Error("sidecar_unavailable")));
    });
    child.stdin.on("error", () => {
      // A successful sidecar can close its input before Node receives exit.
      // Let the actual close/result fence classify the failure, if any.
    });
    child.once("exit", () => child.stdin.destroy());
    child.once("close", (status) =>
      settle(() => {
        try {
          resolve(dataReply(parts, status));
        } catch (error) {
          reject(error);
        }
      }),
    );
    // Do not end stdin here; ordinary close, reload and controlled timeout use EOF.
    child.stdin.write(input, () => input.fill(0));
  });
  return { result, closed, cancel };
}

// Authorization differs from a probe only in its private browser handoff.
// The public renderer never receives these frames or a transport handle.
export type McpBrowserHandoff = string | { githubUserCode: string };
export function startMcpLogin(
  file: string,
  request: {
    version: string;
    id: string;
    pluginId?: string;
    google?: import("../shared.ts").GoogleClientInput;
  },
  open: (handoff: McpBrowserHandoff) => Promise<void>,
): McpProbeFlight {
  const { version, id, pluginId } = request;
  const github = pluginId === "github" && id === "clew_github";
  const input = Buffer.from(
    JSON.stringify({
      op: "mcpLogin",
      ...(request.google ? { google: request.google } : {}),
      version,
      id,
      ...(pluginId === undefined ? {} : { pluginId }),
    }) + "\n",
  );
  if (input.length > 65_536) throw Error("invalid_data_query");
  const child = spawn(file, ["desktop-data", "--mcp-login"], {
    stdio: "pipe",
    windowsHide: true,
    shell: false,
  });
  let stopping = false;
  const cancel = () => {
    if (stopping) return;
    stopping = true;
    child.stdin.end();
  };
  const closed = new Promise<void>((resolve) =>
    child.once("close", () => resolve()),
  );
  const result = new Promise<unknown>((resolve, reject) => {
    const decoder = new Decoder();
    let bytes = 0,
      settled = false,
      final: Obj | undefined;
    let browser: Promise<void> | undefined;
    const fail = (reason: string) => {
      if (settled) return;
      settled = true;
      cancel();
      clearTimeout(timer);
      reject(Error(reason));
    };
    // GitHub's device verification window lasts up to 15 minutes.
    const timer = setTimeout(
      () => fail("oauth_timeout"),
      github ? 950_000 : pluginId === "google-workspace" ? 620_000 : 170_000,
    );
    timer.unref();
    child.stdout.on("data", (chunk: Buffer) => {
      if (settled) return;
      bytes += chunk.length;
      if (bytes > 128 * 1024) return fail("invalid_data_reply");
      try {
        decoder.write(chunk, (frame) => {
          if (!object(frame) || final) throw Error();
          if (frame.kind === (github ? "githubDevice" : "authorize")) {
            if (browser || Object.keys(frame).length !== 2) throw Error();
            if (github) {
              if (
                typeof frame.userCode !== "string" ||
                !/^[A-Z0-9]{4}-[A-Z0-9]{4}$/.test(frame.userCode)
              )
                throw Error();
              browser = open({ githubUserCode: frame.userCode });
            } else {
              if (typeof frame.url !== "string") throw Error();
              browser = open(frame.url);
            }
            void browser.catch((error) =>
              fail(
                code(
                  error instanceof Error ? error.message : null,
                  "oauth_unavailable",
                ),
              ),
            );
          } else {
            if (Object.hasOwn(frame, "kind")) throw Error();
            final = frame;
          }
        });
      } catch {
        fail("invalid_data_reply");
      }
    });
    child.stderr.resume();
    child.once("error", () => fail("sidecar_unavailable"));
    child.stdin.on("error", () => {});
    child.once("exit", () => child.stdin.destroy());
    child.once("close", (status) => {
      if (settled) return;
      try {
        decoder.eof();
        if (!final) throw Error("invalid_data_reply");
        if (status && final.error && object(final.error))
          throw Error(code(final.error.code, "data_query_failed"));
        if (status !== 0 || final.error || !browser)
          throw Error("invalid_data_reply");
        const snapshot = final;
        void browser.then(
          () => {
            if (!settled) {
              settled = true;
              clearTimeout(timer);
              resolve(snapshot);
            }
          },
          () => {},
        );
      } catch (error) {
        fail(
          code(
            error instanceof Error ? error.message : null,
            "invalid_data_reply",
          ),
        );
      }
    });
    // Closing this private pipe (UI cancel, main navigation or quit) tells
    // Rust to cancel, invalidate the pending ticket, and drop its callback.
    child.stdin.write(input, () => input.fill(0));
  });
  return { result, closed, cancel };
}
