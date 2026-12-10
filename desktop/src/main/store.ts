import { codeFont, sendKeys, uiFont } from "../desktop-preferences.ts";
import { createHash, randomUUID } from "node:crypto";
import {
  readFile,
  writeFile,
  rename,
  mkdir,
  realpath,
  stat,
  unlink,
} from "node:fs/promises";
import path from "node:path";
import { projectPathIdentity } from "./identity.ts";
import { editOperationId } from "../edit-input-facts.ts";
import { checkedLastView } from "../continuity.ts";
import { checkedDraftSkills, type DraftSkill } from "../draft-skills.ts";
import { isImageRef, MAX_IMAGES_PER_INPUT } from "./image-attachment-facts.ts";
import type { ImageAttachmentRef, Project, ShellUI } from "../shared.ts";

type Disk = { projects: Project[]; removedProjects: string[]; ui: ShellUI };
const MAX_STATE_BYTES = 3 * 1024 * 1024;
const MAX_REMOVED_PROJECTS = 4096;
const empty = (): Disk => ({
  projects: [],
  removedProjects: [],
  ui: { drafts: {} },
});

function removedProjectIds(v: unknown): string[] {
  if (v === undefined) return []; // existing v1 stores did not carry tombstones
  if (
    !Array.isArray(v) ||
    v.length > MAX_REMOVED_PROJECTS ||
    !v.every((id) => typeof id === "string" && /^[a-f0-9]{32}$/.test(id))
  )
    throw Error("invalid_removed_projects");
  return [...new Set(v)];
}
const numeric = (v: unknown, min: number, max: number): v is number =>
  typeof v === "number" && Number.isFinite(v) && v >= min && v <= max;
export function checkedUI(v: unknown, includeNotifications = true): ShellUI {
  if (!v || typeof v !== "object" || Array.isArray(v))
    throw Error("invalid_ui_state");
  const o = v as Record<string, unknown>,
    drafts = o.drafts;
  if (!drafts || typeof drafts !== "object" || Array.isArray(drafts))
    throw Error("invalid_drafts");
  const entries = Object.entries(drafts);
  if (entries.length > 256) throw Error("too_many_drafts");
  const out: ShellUI = { drafts: Object.create(null) };
  if (Array.isArray(o.pendingForks)) {
    out.pendingForks = o.pendingForks
      .filter(
        (r) =>
          r &&
          typeof r === "object" &&
          typeof r.projectId === "string" &&
          r.projectId.length <= 256 &&
          typeof r.threadId === "string" &&
          /^[\w.:-]{1,256}$/.test(r.threadId) &&
          typeof r.operationId === "string" &&
          /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(
            r.operationId,
          ) &&
          (r.cutoff === undefined ||
            (Number.isSafeInteger(r.cutoff) && r.cutoff > 0)),
      )
      .slice(0, 64)
      .map(({ projectId, threadId, operationId, cutoff }) => ({
        projectId,
        threadId,
        operationId,
        cutoff,
      }));
  }
  if (Array.isArray(o.pendingSentEdits)) {
    out.pendingSentEdits = o.pendingSentEdits
      .filter(
        (r) =>
          r &&
          typeof r === "object" &&
          typeof r.projectId === "string" &&
          /^[a-f0-9]{32}$/.test(r.projectId) &&
          typeof r.threadId === "string" &&
          /^[\w.:-]{1,256}$/.test(r.threadId) &&
          editOperationId(r.operationId) &&
          editOperationId(r.inputId),
      )
      .slice(0, 16)
      .map(({ projectId, threadId, operationId, inputId }) => ({
        projectId,
        threadId,
        operationId,
        inputId,
      }));
  }
  const lastView = checkedLastView(o.lastView);
  if (lastView) out.lastView = lastView;
  for (const [k, s] of entries) {
    if (
      !k ||
      k.length > 360 ||
      typeof s !== "string" ||
      s.length > 260000 ||
      ["__proto__", "constructor", "prototype"].includes(k)
    )
      throw Error("invalid_draft");
    out.drafts[k] = s;
  }
  const safeKey = (k: unknown): k is string =>
    typeof k === "string" &&
    !!k &&
    k.length <= 360 &&
    !["__proto__", "constructor", "prototype"].includes(k);
  if (o.queuedDrafts !== undefined) {
    const v = o.queuedDrafts;
    if (
      !v ||
      typeof v !== "object" ||
      Array.isArray(v) ||
      Object.keys(v).length > 256
    )
      throw Error("invalid_queue");
    const q: Record<string, string[]> = Object.create(null);
    for (const [k, lines] of Object.entries(v)) {
      if (
        !safeKey(k) ||
        !Array.isArray(lines) ||
        lines.length > 32 ||
        !lines.every((s) => typeof s === "string" && s.length <= 260000)
      )
        throw Error("invalid_queue");
      q[k] = lines.slice();
    }
    out.queuedDrafts = q;
  }
  const imageRefs = (raw: unknown): ImageAttachmentRef[] | undefined => {
    if (raw === undefined) return undefined;
    if (
      !Array.isArray(raw) ||
      raw.length > MAX_IMAGES_PER_INPUT ||
      !raw.every(isImageRef)
    )
      throw Error("invalid_input_images");
    return raw.map(({ id, mime, width, height, byte_len }) => ({
      id,
      mime,
      width,
      height,
      byte_len,
    }));
  };
  if (o.queuedImages !== undefined) {
    const value = o.queuedImages;
    if (!value || typeof value !== "object" || Array.isArray(value))
      throw Error("invalid_queue_images");
    out.queuedImages = Object.create(null);
    for (const [key, refs] of Object.entries(value)) {
      if (
        !safeKey(key) ||
        !Array.isArray(refs) ||
        refs.length !== out.queuedDrafts?.[key]?.length
      )
        throw Error("invalid_queue_images");
      out.queuedImages![key] = refs.map((images) => imageRefs(images) ?? []);
    }
  }
  if (o.queuedKinds !== undefined) {
    const value = o.queuedKinds;
    if (!value || typeof value !== "object" || Array.isArray(value))
      throw Error("invalid_queue_kinds");
    out.queuedKinds = Object.create(null);
    for (const [key, kinds] of Object.entries(value)) {
      if (
        !safeKey(key) ||
        !Array.isArray(kinds) ||
        kinds.length !== out.queuedDrafts?.[key]?.length ||
        !kinds.every((k) => k === "text" || k === "compact")
      )
        throw Error("invalid_queue_kinds");
      out.queuedKinds![key] = kinds.slice();
    }
  }
  const identity = (value: unknown): value is string =>
    typeof value === "string" && /^[A-Za-z0-9_.:-]{1,160}$/.test(value);
  if (o.queuedIds !== undefined) {
    const value = o.queuedIds;
    if (!value || typeof value !== "object" || Array.isArray(value))
      throw Error("invalid_queue_ids");
    out.queuedIds = Object.create(null);
    for (const [key, ids] of Object.entries(value)) {
      if (
        !safeKey(key) ||
        !Array.isArray(ids) ||
        ids.length !== out.queuedDrafts?.[key]?.length ||
        !ids.every(identity) ||
        new Set(ids).size !== ids.length
      )
        throw Error("invalid_queue_ids");
      out.queuedIds![key] = ids.slice();
    }
  }
  if (o.queuedSteers !== undefined) {
    const value = o.queuedSteers;
    if (!value || typeof value !== "object" || Array.isArray(value))
      throw Error("invalid_queue_steers");
    out.queuedSteers = Object.create(null);
    for (const [key, claim] of Object.entries(value)) {
      if (
        !safeKey(key) ||
        !claim ||
        typeof claim !== "object" ||
        !identity(claim.id) ||
        !identity(claim.connection) ||
        !identity(claim.thread) ||
        !identity(claim.session) ||
        !key.endsWith(":" + claim.thread) ||
        !Number.isSafeInteger(claim.turn) ||
        claim.turn <= 0
      )
        throw Error("invalid_queue_steer");
      const at = out.queuedIds?.[key]?.indexOf(claim.id) ?? -1;
      if (at < 0 || out.queuedKinds?.[key]?.[at] === "compact")
        throw Error("invalid_queue_steer");
      out.queuedSteers![key] = {
        id: claim.id,
        connection: claim.connection,
        thread: claim.thread,
        session: claim.session,
        turn: claim.turn,
        ...(claim.uncertain === true ? { uncertain: true as const } : {}),
      };
    }
  }
  if (o.pendingInputs !== undefined) {
    const value = o.pendingInputs;
    if (
      !value ||
      typeof value !== "object" ||
      Array.isArray(value) ||
      Object.keys(value).length > 256
    )
      throw Error("invalid_pending_inputs");
    out.pendingInputs = Object.create(null);
    for (const [key, list] of Object.entries(value)) {
      if (!safeKey(key) || !Array.isArray(list) || list.length > 32)
        throw Error("invalid_pending_inputs");
      out.pendingInputs![key] = list.map((item) => {
        if (
          !item ||
          typeof item.id !== "string" ||
          !item.id ||
          item.id.length > 160 ||
          typeof item.sessionId !== "string" ||
          !item.sessionId ||
          item.sessionId.length > 160 ||
          typeof item.text !== "string" ||
          item.text.length > 260000
        )
          throw Error("invalid_pending_input");
        return {
          id: item.id,
          sessionId: item.sessionId,
          text: item.text,
          isSteer: item.isSteer === true,
          images: imageRefs(item.images),
          skills: item.skills
            ? checkedDraftSkills(item.text, item.skills)
            : undefined,
        };
      });
    }
  }
  if (o.draftSkills !== undefined) {
    const value = o.draftSkills;
    if (
      !value ||
      typeof value !== "object" ||
      Array.isArray(value) ||
      Object.keys(value).length > 256
    )
      throw Error("invalid_draft_skills");
    const saved: Record<string, DraftSkill[]> = Object.create(null);
    for (const [key, list] of Object.entries(value)) {
      const text = out.drafts[key];
      if (text === undefined) throw Error("invalid_draft_skills");
      const checked = checkedDraftSkills(text, list);
      if (checked.length) saved[key] = checked;
    }
    out.draftSkills = saved;
  }
  if (o.queuedSkills !== undefined) {
    const value = o.queuedSkills;
    if (
      !value ||
      typeof value !== "object" ||
      Array.isArray(value) ||
      Object.keys(value).length > 256
    )
      throw Error("invalid_queued_skills");
    const saved: Record<string, DraftSkill[][]> = Object.create(null);
    for (const [key, list] of Object.entries(value)) {
      const texts = out.queuedDrafts?.[key];
      if (!texts || !Array.isArray(list) || list.length !== texts.length)
        throw Error("invalid_queued_skills");
      const checked = texts.map((text, i) => checkedDraftSkills(text, list[i]));
      if (checked.some((items) => items.length)) saved[key] = checked;
    }
    out.queuedSkills = saved;
  }
  for (const field of ["threadLabels", "projectLabels"] as const) {
    if (o[field] === undefined) continue;
    const v = o[field];
    if (
      !v ||
      typeof v !== "object" ||
      Array.isArray(v) ||
      Object.keys(v).length > 4096
    )
      throw Error("invalid_labels");
    const labels: Record<string, string> = Object.create(null);
    for (const [k, s] of Object.entries(v)) {
      if (!safeKey(k) || typeof s !== "string" || s.length > 512)
        throw Error("invalid_label");
      labels[k] = s;
    }
    out[field] = labels;
  }
  for (const field of ["archivedThreads", "favoriteThreads"] as const) {
    if (o[field] === undefined) continue;
    const v = o[field];
    if (!Array.isArray(v) || v.length > 4096 || !v.every(safeKey))
      throw Error("invalid_thread_list");
    out[field] = [...new Set(v)];
  }
  if (o.sidebarWidth !== undefined) {
    if (!numeric(o.sidebarWidth, 120, 2000)) throw Error("invalid_width");
    out.sidebarWidth = o.sidebarWidth;
  }
  if (o.reviewWidth !== undefined) {
    if (!numeric(o.reviewWidth, 120, 4000)) throw Error("invalid_width");
    out.reviewWidth = o.reviewWidth;
  }
  if (o.theme !== undefined) {
    if (!["system", "light", "dark"].includes(String(o.theme)))
      throw Error("invalid_theme");
    out.theme = o.theme as ShellUI["theme"];
  }
  if (o.sendKey !== undefined) {
    if (!sendKeys.some((value) => value === o.sendKey))
      throw Error("invalid_send_key");
    out.sendKey = o.sendKey as ShellUI["sendKey"];
  }
  if (o.followUp !== undefined) {
    if (o.followUp !== "steer" && o.followUp !== "queue")
      throw Error("invalid_follow_up");
    out.followUp = o.followUp;
  }
  for (const [key, limits] of [
    ["uiFontSize", uiFont],
    ["codeFontSize", codeFont],
  ] as const) {
    const value = o[key];
    if (value === undefined) continue;
    if (
      typeof value !== "number" ||
      !Number.isSafeInteger(value) ||
      !numeric(value, limits.min, limits.max)
    )
      throw Error("invalid_font_size");
    out[key] = value;
  }
  if (o.showContext !== undefined) {
    if (typeof o.showContext !== "boolean")
      throw Error("invalid_context_preference");
    out.showContext = o.showContext;
  }
  if (includeNotifications && typeof o.backgroundNotifications === "boolean")
    out.backgroundNotifications = o.backgroundNotifications;
  if (includeNotifications && typeof o.peerThreads === "boolean")
    out.peerThreads = o.peerThreads;
  if (Buffer.byteLength(JSON.stringify(out)) > 2 * 1024 * 1024)
    throw Error("draft_storage_limit");
  return out;
}
export class DesktopStore {
  private data: Disk = empty();
  private chain: Promise<unknown> = Promise.resolve();
  private known = new Map<string, Project>();
  readonly file: string;
  constructor(readonly dir: string) {
    this.file = path.join(dir, "desktop-state-v1.json");
  }
  async load() {
    let raw: string;
    try {
      const info = await stat(this.file);
      if (info.size > MAX_STATE_BYTES) throw Error("ui_state_too_large");
      raw = await readFile(this.file, "utf8");
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code === "ENOENT") return;
      throw e;
    }
    const v = JSON.parse(raw);
    this.data = {
      projects: [],
      removedProjects: removedProjectIds(v.removedProjects),
      ui: checkedUI(v.ui),
    };
    this.known.clear();
    for (const p of (Array.isArray(v.projects) ? v.projects : []).slice(
      0,
      1024,
    )) {
      if (typeof p?.path === "string" && path.isAbsolute(p.path)) {
        const item = this.item(p.path);
        if (
          !item ||
          this.data.removedProjects.includes(item.id) ||
          this.known.has(item.id)
        )
          continue;
        this.known.set(item.id, item);
        this.data.projects.push(item);
      }
    }
  }
  private item(p: string): Project | null {
    const canon = path.normalize(p),
      key = projectPathIdentity(canon);
    if (key === null) return null;
    return {
      id: createHash("sha256").update(key).digest("hex").slice(0, 32),
      path: canon,
      name: path.basename(canon) || canon,
    };
  }
  get(id: string) {
    const p = this.known.get(id);
    if (!p) throw Error("unknown_project");
    return p;
  }
  registered(id: string) {
    const project = this.data.projects.find((p) => p.id === id);
    if (!project) throw Error("mcp_project_required");
    return project;
  }
  projects() {
    return Array.from(this.known.values());
  }
  // Explicit Desktop registrations only; discover() is not peer authority.
  registeredProjects() {
    return this.data.projects.map((p) => ({ ...p }));
  }
  discover(p: string) {
    if (!path.isAbsolute(p) || p.includes("\0")) return;
    const it = this.item(p);
    // A stale catalog reply is merely an observation, not an explicit
    // selection. Even a discovered-only entry can be deliberately removed.
    if (
      it &&
      !this.data.removedProjects.includes(it.id) &&
      !this.known.has(it.id)
    )
      this.known.set(it.id, it);
  }
  async register(p: string, validate?: (resolved: string) => void) {
    const resolved = await realpath(p);
    if (!(await stat(resolved)).isDirectory()) throw Error("not_a_directory");
    const item = this.item(resolved);
    if (!item) throw Error("invalid_project_path");
    await this.change(
      (existing) => {
        validate?.(resolved);
        const projects = existing.projects.filter((i) => i.id !== item.id);
        if (projects.length >= 1024) throw Error("project_limit");
        return {
          ...existing,
          projects: [item, ...projects],
          removedProjects: existing.removedProjects.filter(
            (id) => id !== item.id,
          ),
        };
      },
      () => this.known.set(item.id, item),
    );
    return item;
  }
  async remove(id: string): Promise<Project[]> {
    // Serialize durable tombstone and node deletion with pending UI snapshots.
    // Never mutate the working directory or clear state keyed by this project.
    await this.change(
      (existing) => {
        if (!this.known.has(id)) throw Error("unknown_project");
        if (existing.removedProjects.length >= MAX_REMOVED_PROJECTS)
          throw Error("removed_project_limit");
        return {
          ...existing,
          projects: existing.projects.filter((project) => project.id !== id),
          removedProjects: [...existing.removedProjects, id],
        };
      },
      () => this.known.delete(id),
    );
    return this.projects();
  }
  ui() {
    return this.data.ui;
  }
  saveUI(value: ShellUI) {
    const ui = checkedUI(value, false);
    // The opt-in is a separate main-owned transaction, not part of a
    // potentially stale draft debounce or the renderer's final close flush.
    return this.change((existing) => ({
      ...existing,
      ui: {
        ...ui,
        backgroundNotifications: existing.ui.backgroundNotifications,
        peerThreads: existing.ui.peerThreads,
      },
    }));
  }
  setBackgroundNotifications(enabled: boolean) {
    if (typeof enabled !== "boolean") throw Error("invalid_boolean");
    return this.change((existing) => ({
      ...existing,
      ui: { ...existing.ui, backgroundNotifications: enabled },
    }));
  }
  setPeerThreads(enabled: boolean) {
    if (typeof enabled !== "boolean") throw Error("invalid_boolean");
    return this.change((existing) => ({
      ...existing,
      ui: { ...existing.ui, peerThreads: enabled },
    }));
  }
  private change(fn: (prev: Disk) => Disk, afterCommit?: () => void) {
    const apply = async () => {
      const next = fn(this.data),
        tmp = this.file + "." + randomUUID() + ".tmp";
      const bytes = JSON.stringify(next);
      if (Buffer.byteLength(bytes) > MAX_STATE_BYTES)
        throw Error("ui_state_too_large");
      await mkdir(this.dir, { recursive: true, mode: 0o700 });
      try {
        await writeFile(tmp, bytes, { flag: "wx", mode: 0o600 });
        await rename(tmp, this.file);
        this.data = next;
        afterCommit?.();
      } finally {
        await unlink(tmp).catch(() => {});
      }
    };
    const job = this.chain.then(apply, apply);
    this.chain = job.catch(() => {});
    return job;
  }
}
