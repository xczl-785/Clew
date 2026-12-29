import { useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import type { TerminalEvent } from "../shared";
import { useI18n } from "./i18n";
import "@xterm/xterm/css/xterm.css";

type Status =
  | { kind: "running" }
  | { kind: "exited"; code: number; signal?: number }
  | { kind: "error"; message: string };

// One instance per user-created tab, not per mounted React panel. Its
// detached DOM container keeps the same xterm write buffer while other
// conversations are selected; no terminal bytes are stored on disk.
export class TerminalTab {
  private readonly terminal = new Terminal({
    cols: 80,
    rows: 24,
    scrollback: 3000,
    cursorBlink: false,
    fontFamily:
      '"Cascadia Mono", Consolas, Menlo, "DejaVu Sans Mono", "Liberation Mono", monospace',
    fontSize: 14,
    // Set leading in xterm, not CSS: FitAddon and the native PTY must use
    // exactly the same cell height as the renderer and IME candidate.
    lineHeight: 1.4,
  });
  private readonly fit = new FitAddon();
  private readonly box = document.createElement("div");
  private readonly listeners = new Set<() => void>();
  private status: Status = { kind: "running" };
  private mounted = false;

  constructor(
    readonly id: string,
    readonly shell: string,
    readonly project: string,
  ) {
    this.box.className =
      "local-terminal-emulator size-full [&_.xterm]:size-full";
    this.terminal.loadAddon(this.fit);
    // Terminal output is untrusted. Do not interpret the shell's hyperlinks
    // or clipboard requests as browser/desktop actions.
    this.terminal.parser.registerOscHandler(8, () => true);
    this.terminal.parser.registerOscHandler(52, () => true);
    this.terminal.onData((data) => {
      if (this.status.kind !== "running") return;
      // Bound each IPC message, preserving order for pasted blocks and large
      // input, without firing one IPC event per individual Unicode codepoint.
      const send = async () => {
        for (let start = 0; start < data.length;) {
          let end = Math.min(data.length, start + 65536);
          if (end < data.length && /[\uD800-\uDBFF]/.test(data[end - 1])) end--;
          await window.clew.terminalInput(id, data.slice(start, end));
          start = end;
        }
      };
      this.input = this.input.then(send).catch((error) => this.fail(error));
    });
    this.terminal.onResize(({ cols, rows }) => {
      void window.clew
        .terminalResize(id, cols, rows)
        .catch((error) => this.fail(error));
    });
  }

  private input = Promise.resolve();

  snapshot = () => this.status;
  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };

  private change(next: Status) {
    this.status = next;
    this.terminal.options.disableStdin = next.kind !== "running";
    for (const listener of this.listeners) listener();
  }

  fail(error: unknown) {
    if (this.status.kind === "running")
      this.change({
        kind: "error",
        message: error instanceof Error ? error.message : String(error),
      });
  }

  accept(event: TerminalEvent) {
    if (event.kind === "exit") {
      this.change({ kind: "exited", code: event.code, signal: event.signal });
    } else {
      this.terminal.write(event.data, () => {
        // An acknowledgement after a close is normal; it has no other target.
        void window.clew.terminalConsumed(this.id, event.seq).catch(() => {});
      });
    }
  }

  show(host: HTMLDivElement) {
    host.append(this.box);
    const firstOpen = !this.mounted;
    if (firstOpen) {
      this.terminal.open(this.box);
      this.mounted = true;
    }
    const repaint = () => {
      if (
        this.box.parentElement !== host ||
        host.clientWidth < 2 ||
        host.clientHeight < 2
      )
        return;
      const colors = getComputedStyle(host);
      this.terminal.options.theme = {
        background: colors.backgroundColor,
        foreground: colors.color,
        cursor: colors.color,
      };
      const fitted = this.fit.proposeDimensions();
      if (fitted)
        this.terminal.resize(
          Math.max(2, Math.min(fitted.cols, 512)),
          Math.max(1, Math.min(fitted.rows, 256)),
        );
    };
    const size = new ResizeObserver(repaint);
    const theme = new MutationObserver(repaint);
    const mode = matchMedia("(prefers-color-scheme: dark)");
    size.observe(host);
    theme.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });
    mode.addEventListener("change", repaint);
    repaint();
    const focus = firstOpen
      ? requestAnimationFrame(() => {
          if (this.box.parentElement === host && !host.closest("[inert]"))
            this.terminal.focus();
        })
      : 0;
    return () => {
      cancelAnimationFrame(focus);
      size.disconnect();
      theme.disconnect();
      mode.removeEventListener("change", repaint);
      if (this.box.parentElement === host) this.box.remove();
    };
  }

  dispose() {
    this.terminal.dispose();
    this.box.remove();
    this.listeners.clear();
  }
}

const tabs = new Map<string, TerminalTab>();
let observe: (() => void) | undefined;

export async function openTerminal(project: string) {
  observe ??= window.clew.onTerminal((event) =>
    tabs.get(event.id)?.accept(event),
  );
  const { id, shell } = await window.clew.terminalOpen(project);
  const tab = new TerminalTab(id, shell, project);
  tabs.set(id, tab);
  // Begin output only after the unique frontend tab is listening.
  void window.clew.terminalReady(id).catch((error) => tab.fail(error));
  return tab;
}

export async function closeTerminal(tab: TerminalTab) {
  await window.clew.terminalClose(tab.id);
  tabs.delete(tab.id);
  tab.dispose();
}

export function forgetTerminalsForProject(project: string) {
  for (const tab of tabs.values()) {
    if (tab.project === project) {
      tabs.delete(tab.id);
      tab.dispose();
    }
  }
}

export function TerminalPane({
  terminal,
  active,
}: {
  terminal: TerminalTab;
  active: boolean;
}) {
  const t = useI18n();
  const host = useRef<HTMLDivElement>(null);
  const status = useSyncExternalStore(terminal.subscribe, terminal.snapshot);
  useLayoutEffect(() => {
    if (active && host.current) return terminal.show(host.current);
  }, [active, terminal]);
  return (
    <div className="local-terminal flex h-full min-h-0 min-w-0 flex-col bg-workbench-conversation text-workbench-text">
      <div className="local-terminal-header flex shrink-0 items-center justify-between gap-2 border-b border-solid border-workbench-rule px-3 py-[5px] text-xs text-workbench-muted">
        <bdi>{terminal.shell}</bdi>
        <span data-testid="terminal-status" role="status">
          {status.kind === "running"
            ? t("运行中", "Running", "執行中")
            : status.kind === "exited"
              ? t("已退出", "Exited", "已結束") +
                " · " +
                (status.signal
                  ? t("信号", "Signal", "訊號") + " " + status.signal
                  : status.code)
              : t("终端不可用", "Terminal unavailable", "無法使用終端機")}
        </span>
      </div>
      {status.kind === "error" && (
        <p
          className="local-terminal-error mx-3 my-1 text-danger [overflow-wrap:anywhere]"
          role="alert"
        >
          {status.message}
        </p>
      )}
      <div
        ref={host}
        className="local-terminal-host min-h-0 min-w-0 flex-1 overflow-hidden bg-workbench-conversation px-2 py-1.5 text-workbench-text [&_.xterm-viewport]:bg-workbench-conversation"
        data-testid="terminal-screen"
      />
    </div>
  );
}
