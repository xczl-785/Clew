// Optional, session-local diagnostics for an empty browser_control observe.
// No runtime IDs, arbitrary string values, page data, pixel data or trace IPC.
export type WindowTransition = "hide" | "show" | "minimize" | "restore";
type TabTransition =
  | "tab_opened"
  | "guest_attached"
  | "guest_detached"
  | "document_started"
  | "same_document"
  | "surface"
  | "tab_closed";
export type PreviewSurfaceFacts = {
  tab: number;
  guest?: number;
  document: number;
  windowVisible: boolean;
  minimized: boolean;
  presented: boolean;
  rendererWidth?: number;
  rendererHeight?: number;
  attached: boolean;
  viewVisible: boolean;
  viewWidth?: number;
  viewHeight?: number;
  load: "empty" | "loading" | "ready" | "failed";
};

function count(value: unknown, max: number) {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0
    ? Math.min(value, max)
    : undefined;
}

// 0 stays explicit; positive dimensions are upper bounds in 64 CSS/DIP-pixel
// buckets (2048 is also the overflow bin). No coordinates, zoom or DPI.
export function sizeBucket(value: unknown) {
  return typeof value === "number" && Number.isFinite(value) && value >= 0
    ? Math.min(2048, Math.ceil(value / 64) * 64)
    : undefined;
}

const statuses = [
  "observed",
  "browser_route_unmatched",
  "browser_stopped",
  "expired",
  "invalid_action",
  "busy",
  "target_changed",
  "no_eligible_tab",
  "choose_tab",
  "unknown_tab",
  "page_changed",
  "page_loading",
  "restricted_page",
  "observation_revoked",
  "unavailable",
] as const;

export class BrowserPreviewDiagnostics {
  private remaining = 256;
  private sequence = 0;
  private nextIdentity = 0;
  private identities = new WeakMap<object, number>();
  private previousSurface = new WeakMap<object, string>();

  private readonly write: (line: string) => void;

  constructor(write: (line: string) => void) {
    this.write = write;
  }

  get active() {
    return this.remaining > 0;
  }

  identity(owner: object) {
    let id = this.identities.get(owner);
    if (id === undefined) {
      id = ++this.nextIdentity;
      this.identities.set(owner, id);
    }
    return id;
  }

  window(transition: WindowTransition, visible: boolean, minimized: boolean) {
    this.record({ event: "window", transition, visible, minimized });
  }

  tab(event: TabTransition, owner: object, surface: PreviewSurfaceFacts) {
    if (event === "surface") {
      const facts = JSON.stringify(surface);
      if (this.previousSurface.get(owner) === facts) return;
      this.previousSurface.set(owner, facts);
    }
    this.record({ event, surface });
  }

  observe(
    status: unknown,
    surface?: PreviewSurfaceFacts,
    outcome?: Record<string, unknown>,
    sample?: unknown,
  ) {
    const reported =
      statuses.find((candidate) => candidate === status) ?? "other";
    const raw =
      sample && typeof sample === "object"
        ? (sample as Record<string, unknown>)
        : undefined;
    const dom = raw && {
      visibility:
        raw.visibility === "visible" || raw.visibility === "hidden"
          ? raw.visibility
          : "other",
      ready:
        raw.ready === "loading" ||
        raw.ready === "interactive" ||
        raw.ready === "complete"
          ? raw.ready
          : "other",
      body: typeof raw.body === "boolean" ? raw.body : undefined,
      width: sizeBucket(raw.width),
      height: sizeBucket(raw.height),
      visited: count(raw.visited, 1200),
    };
    this.record({
      event: "observe",
      status: reported,
      surface,
      dom,
      visible: Array.isArray(outcome?.visible)
        ? Math.min(outcome.visible.length, 8)
        : undefined,
      controls: Array.isArray(outcome?.controls)
        ? Math.min(outcome.controls.length, 24)
        : undefined,
      limited:
        typeof outcome?.limited === "boolean" ? outcome.limited : undefined,
    });
  }

  private record(facts: object) {
    if (!this.active) return;
    const sequence = ++this.sequence;
    const row = --this.remaining === 0 ? { event: "capture_limit" } : facts;
    const line =
      "CBA_BROWSER_PREVIEW " + JSON.stringify({ sequence, ...row }) + "\n";
    // A broken or blocked pipe is never an input to a business decision.
    setImmediate(() => {
      try {
        this.write(line);
      } catch {
        this.remaining = 0;
      }
    });
  }
}
