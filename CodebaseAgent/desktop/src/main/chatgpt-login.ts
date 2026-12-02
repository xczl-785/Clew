import { spawn } from "node:child_process";
import { checkedSetup } from "./model-settings.ts";
import type { ModelSetup } from "../shared.ts";
export type AccountFlight = {
  result: Promise<unknown>;
  closed: Promise<void>;
  cancel(): void;
};
export function startChatgptLogin(
  file: string,
  request: Record<string, unknown>,
): AccountFlight {
  const child = spawn(file, ["desktop-data", "--chatgpt-login"], {
    stdio: "pipe",
    shell: false,
    windowsHide: true,
  });
  const input = Buffer.from(JSON.stringify(request) + "\n");
  let stopping = false;
  const cancel = () => {
    if (!stopping) {
      stopping = true;
      child.stdin.end();
    }
  };
  const closed = new Promise<void>((resolve) =>
    child.once("close", () => resolve()),
  );
  const result = new Promise<unknown>((resolve, reject) => {
    let bytes = 0,
      parts: Buffer[] = [],
      settled = false;
    const fail = (code: string) => {
      if (settled) return;
      settled = true;
      cancel();
      clearTimeout(timer);
      reject(Error(code));
    };
    const timer = setTimeout(() => fail("account_timeout"), 330000);
    timer.unref();
    child.stdout.on("data", (part: Buffer) => {
      bytes += part.length;
      if (bytes > 128 * 1024) fail("invalid_account_reply");
      else parts.push(part);
    });
    child.stderr.resume();
    child.stdin.on("error", () => {});
    child.once("error", () => fail("sidecar_unavailable"));
    child.once("exit", () => child.stdin.destroy());
    child.once("close", (status) => {
      if (settled) return;
      clearTimeout(timer);
      try {
        const raw = JSON.parse(Buffer.concat(parts).toString("utf8"));
        if (status !== 0 || raw.error)
          throw Error(
            typeof raw.error?.code === "string" &&
              /^[a-z_]+$/.test(raw.error.code)
              ? raw.error.code
              : "account_login_failed",
          );
        settled = true;
        resolve(raw);
      } catch (error) {
        fail(error instanceof Error ? error.message : "invalid_account_reply");
      }
    });
    child.stdin.write(input, () => input.fill(0));
  });
  return { result, closed, cancel };
}
export function createChatgptLoginHandlers(deps: {
  platform: string;
  repo(k: unknown): string | undefined;
  valid(): boolean;
  confirm(): Promise<boolean>;
  query(request: Record<string, unknown>): Promise<unknown>;
  start(request: Record<string, unknown>): AccountFlight;
}) {
  let active:
    { id: string; cancelled: boolean; flight?: AccountFlight } | undefined;
  const cancel = async (id?: string) => {
    const old = active;
    if (!old || (id !== undefined && old.id !== id)) return;
    old.cancelled = true;
    old.flight?.cancel();
    if (old.flight) await old.flight.closed;
  };
  return {
    cancel,
    routes: {
      chatgptLogin: async (
        project: unknown,
        version: unknown,
        serviceId: unknown,
        attemptId: unknown,
        ...extra: unknown[]
      ): Promise<ModelSetup & { accountNotice?: string }> => {
        if (
          extra.length ||
          typeof version !== "string" ||
          !/^(missing|[a-f0-9]{64})$/.test(version) ||
          typeof attemptId !== "string" ||
          !/^[a-zA-Z0-9-]{1,80}$/.test(attemptId) ||
          !(
            serviceId === undefined ||
            (typeof serviceId === "string" && serviceId.length <= 512)
          )
        )
          throw Error("invalid_account_request");
        if (deps.platform !== "win32")
          throw Error("account_platform_unsupported");
        if (active) throw Error("account_busy");
        const ticket = {
          id: attemptId,
          cancelled: false,
          flight: undefined as AccountFlight | undefined,
        };
        active = ticket;
        const current = () => {
          if (ticket.cancelled || active !== ticket || !deps.valid())
            throw Error("account_cancelled");
        };
        try {
          const repo = deps.repo(project);
          current();
          const read = async () => {
            const s = checkedSetup(
              await deps.query({ op: "modelSettings", repo }),
            );
            if (s.version !== version) throw Error("version_conflict");
            if (
              serviceId !== undefined &&
              !s.services.some(
                (s) =>
                  s.id === serviceId &&
                  s.backend === "siwc" &&
                  s.authKind === "account",
              )
            )
              throw Error("invalid_account_request");
            return s;
          };
          await read();
          current();
          if (!(await deps.confirm())) throw Error("confirmation_cancelled");
          current();
          await read();
          current();
          const flight = deps.start({
            repo,
            version,
            ...(serviceId === undefined ? {} : { serviceId }),
          });
          ticket.flight = flight;
          const raw = (await flight.result) as { accountNotice?: unknown };
          current();
          const result = checkedSetup(raw);
          return {
            ...result,
            ...(typeof raw.accountNotice === "string"
              ? { accountNotice: raw.accountNotice.slice(0, 2048) }
              : {}),
          };
        } finally {
          ticket.flight?.cancel();
          if (ticket.flight) await ticket.flight.closed;
          if (active === ticket) active = undefined;
        }
      },
      cancelChatgptLogin: async (id: unknown, ...extra: unknown[]) => {
        if (extra.length || typeof id !== "string")
          throw Error("invalid_account_request");
        await cancel(id);
      },
    },
  };
}
