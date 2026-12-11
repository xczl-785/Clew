import type { BrowserPreviewEvent } from "../shared";
import type { BrowserAnnotationDraft } from "./browser-annotation-delivery";

type Snapshot = Extract<BrowserPreviewEvent, { kind: "annotation-drafts" }>;
export type AnnotationDraftRow = {
  key: string;
  scope: string;
  browser: string;
  documentRevision: number;
  version: number;
  draft: BrowserAnnotationDraft;
  attached: boolean;
  available: boolean;
  pending?: string;
};
export type AnnotationSubmission = readonly AnnotationDraftRow[];
export function annotationDraftGuard(row: AnnotationDraftRow) {
  return {
    documentRevision: row.documentRevision,
    ...(row.draft.draftRevision
      ? { draftRevision: row.draft.draftRevision }
      : {}),
  };
}

/** One window owner. Native snapshots own text; this owner owns attachment relations. */
export class AnnotationDraftOwner {
  private bindings = new Map<string, string>();
  private snapshots = new Map<string, Snapshot>();
  private entries = new Map<string, AnnotationDraftRow>();
  private claims = new Map<string, AnnotationSubmission>();
  private settled = new Map<
    string,
    { browser: string; documentRevision: number; value: string }
  >();
  constructor(private changed: () => void) {}
  bind(browser: string, scope: string) {
    if (this.bindings.has(browser) && this.bindings.get(browser) !== scope)
      return;
    this.bindings.set(browser, scope);
    const snapshot = this.snapshots.get(browser);
    if (snapshot) this.accept(snapshot);
  }
  accept(snapshot: Snapshot) {
    this.snapshots.set(snapshot.id, snapshot);
    const scope = this.bindings.get(snapshot.id);
    if (!scope) return;
    const seen = new Set<string>();
    for (const selection of snapshot.drafts) {
      if (!selection.note?.trim()) continue;
      const key = JSON.stringify([
        scope,
        snapshot.id,
        snapshot.documentRevision,
        selection.number,
      ]);
      seen.add(key);
      const value = JSON.stringify(selection);
      if (this.settled.get(key)?.value === value) continue;
      this.settled.delete(key);
      const old = this.entries.get(key);
      const draft = { ...selection, note: selection.note };
      const same = old && JSON.stringify(old.draft) === JSON.stringify(draft);
      this.entries.set(key, {
        key,
        scope,
        browser: snapshot.id,
        documentRevision: snapshot.documentRevision,
        draft,
        version: same ? old.version : (old?.version ?? 0) + 1,
        available: snapshot.available,
        attached: same ? old.attached : true,
        pending: same ? old.pending : undefined,
      });
    }
    for (const [key, row] of this.entries) {
      if (row.browser !== snapshot.id || seen.has(key)) continue;
      if (
        snapshot.available &&
        row.documentRevision === snapshot.documentRevision &&
        !row.pending
      )
        this.entries.delete(key);
      else this.entries.set(key, { ...row, available: false });
    }
    for (const [key, row] of this.settled) {
      if (
        row.browser === snapshot.id &&
        snapshot.available &&
        (row.documentRevision !== snapshot.documentRevision || !seen.has(key))
      )
        this.settled.delete(key);
    }
    this.changed();
  }
  rows(scope: string) {
    return [...this.entries.values()].filter(
      (row) => row.scope === scope && row.attached && !row.pending,
    );
  }
  editing(scope: string) {
    return [...this.snapshots.values()].some(
      (s) => this.bindings.get(s.id) === scope && s.editing,
    );
  }
  editingBrowsers(scope: string) {
    return [...this.snapshots.values()]
      .filter((s) => this.bindings.get(s.id) === scope && s.editing)
      .map((s) => s.id);
  }
  detach(scope: string) {
    for (const [key, row] of this.entries)
      if (row.scope === scope && !row.pending)
        this.entries.set(key, { ...row, attached: false });
    this.changed();
  }
  remove(key: string) {
    this.entries.delete(key);
    this.changed();
  }
  current(rows: AnnotationSubmission) {
    return rows.every((row) => {
      const now = this.entries.get(row.key);
      return now?.version === row.version && now.attached && !now.pending;
    });
  }
  claim(connection: string, inputId: string, rows: AnnotationSubmission) {
    if (!this.current(rows)) throw Error("annotation_draft_changed");
    const token = JSON.stringify([connection, inputId]);
    this.claims.set(token, rows);
    for (const row of rows)
      this.entries.set(row.key, { ...row, pending: token });
    this.changed();
  }
  record(connection: string, inputId: string) {
    const token = JSON.stringify([connection, inputId]);
    const rows = this.claims.get(token) ?? [];
    this.claims.delete(token);
    const remove: AnnotationDraftRow[] = [];
    for (const row of rows) {
      const now = this.entries.get(row.key);
      if (now?.version !== row.version || now.pending !== token) continue;
      this.entries.delete(row.key);
      this.settled.set(row.key, {
        browser: row.browser,
        documentRevision: row.documentRevision,
        value: JSON.stringify(row.draft),
      });
      const source = this.snapshots.get(row.browser);
      if (source?.available && source.documentRevision === row.documentRevision)
        remove.push(now);
    }
    if (rows.length) this.changed();
    return remove;
  }
  release(connection: string, inputId: string) {
    const token = JSON.stringify([connection, inputId]);
    const rows = this.claims.get(token) ?? [];
    this.claims.delete(token);
    for (const row of rows) {
      const now = this.entries.get(row.key);
      if (now?.version === row.version && now.pending === token)
        this.entries.set(row.key, { ...now, pending: undefined });
    }
    if (rows.length) this.changed();
  }
  restoreInput(inputId: string) {
    for (const [token, rows] of this.claims) {
      const [connection, id] = JSON.parse(token) as [string, string];
      if (id === inputId) {
        const replaced = rows.filter(
          (row) => this.entries.get(row.key)?.version !== row.version,
        );
        this.release(connection, id);
        for (const row of replaced) this.import(row.scope, [row.draft]);
        return true;
      }
    }
    return false;
  }
  hasCapturedImages(inputId: string) {
    for (const [token, rows] of this.claims)
      if ((JSON.parse(token) as [string, string])[1] === inputId)
        return rows.some((row) => !!row.draft.image);
    return false;
  }
  rebind(inputId: string, connection: string, scope: string) {
    for (const [token, rows] of this.claims) {
      const [, id] = JSON.parse(token) as [string, string];
      if (id !== inputId || rows.some((row) => row.scope !== scope)) continue;
      const nextToken = JSON.stringify([connection, inputId]);
      this.claims.delete(token);
      this.claims.set(nextToken, rows);
      for (const row of rows) {
        const now = this.entries.get(row.key);
        if (now?.pending === token)
          this.entries.set(row.key, { ...now, pending: nextToken });
      }
      break;
    }
  }
  discardInput(inputId: string) {
    for (const token of this.claims.keys()) {
      const [connection, id] = JSON.parse(token) as [string, string];
      if (id === inputId) return this.record(connection, id);
    }
    return [];
  }
  import(scope: string, drafts: readonly BrowserAnnotationDraft[]) {
    const browser = "recovered:" + crypto.randomUUID();
    for (const draft of drafts) {
      const key = JSON.stringify([scope, browser, draft.number]);
      this.entries.set(key, {
        key,
        scope,
        browser,
        documentRevision: -1,
        version: 1,
        draft,
        attached: true,
        available: false,
      });
    }
    this.changed();
  }
}
