import path from "node:path";
import { sameProject } from "./identity.ts";
import { realpath, stat } from "node:fs/promises";

export type PeerRoot = { project_id: string; repo: string };
export type PeerWake = {
  dispatch_id: string;
  target_thread_id: string;
  target_repo: string;
};
type Endpoint = { ask(command: Record<string, unknown>): Promise<unknown> };
export type PeerBinding = Endpoint & {
  id: string;
  projectId: string;
  registeredProjectId: string;
  threadId: string;
  repo: string;
};
type RouteStatus =
  | "offered"
  | "in_use_elsewhere"
  | "capacity"
  | "target_unavailable"
  | "authority_revoked";
export function peerThreadStageAEnabled(
  packaged: boolean,
  env: NodeJS.ProcessEnv,
) {
  return !packaged && env.CLEW_PEER_THREAD_STAGE_A === "1";
}
export async function registeredPeerTarget(
  roots: PeerRoot[],
  requested: string,
): Promise<PeerRoot> {
  if (!path.isAbsolute(requested) || requested.includes("\0"))
    throw Error("authority_revoked");
  const repo = await realpath(requested);
  if (!(await stat(repo)).isDirectory()) throw Error("target_unavailable");
  const matches: PeerRoot[] = [];
  for (const root of roots) {
    // Registration is a path identity, not permission to follow a later replacement symlink.
    let canonical: string;
    try {
      canonical = await realpath(root.repo);
    } catch {
      continue;
    }
    if (!sameProject(canonical, root.repo)) continue;
    const relative = path.relative(canonical, repo);
    if (
      !relative ||
      (!relative.startsWith(".." + path.sep) &&
        relative !== ".." &&
        !path.isAbsolute(relative))
    )
      matches.push({ project_id: root.project_id, repo: canonical });
  }
  matches.sort(
    (a, b) =>
      b.repo.length - a.repo.length || a.project_id.localeCompare(b.project_id),
  );
  if (!matches.length) throw Error("authority_revoked");
  return { project_id: matches[0].project_id, repo };
}
function routeFailure(error: unknown): RouteStatus {
  const code = error instanceof Error ? error.message : "";
  if (code === "thread_already_active") return "in_use_elsewhere";
  if (code === "session_limit") return "capacity";
  if (code === "authority_revoked") return "authority_revoked";
  return "target_unavailable";
}
/** Transport admission only. The durable mailbox, order and exactly-once receipt belong to Rust. */
export class PeerThreadBridge {
  private opening = new Map<string, Promise<PeerBinding>>();
  private offers = new Map<
    string,
    { binding: PeerBinding; dispatch: string }
  >();
  constructor(
    private host: {
      enabled(): boolean;
      target(repo: string): Promise<PeerRoot>;
      find(thread: string): PeerBinding | undefined;
      open(target: PeerRoot, thread: string): Promise<PeerBinding>;
      valid(binding: PeerBinding): boolean;
    },
  ) {}
  offer(binding: PeerBinding, dispatch: string | null) {
    if (!dispatch) this.offers.delete(binding.id);
    else if (this.host.enabled() && this.host.valid(binding))
      this.offers.set(binding.id, { binding, dispatch });
  }
  release(id: string) {
    this.offers.delete(id);
  }
  async wake(source: Endpoint, wake: PeerWake) {
    let status: RouteStatus = "authority_revoked";
    try {
      if (!this.host.enabled()) throw Error("authority_revoked");
      const target = await this.host.target(wake.target_repo);
      if (!this.host.enabled()) throw Error("authority_revoked");
      let binding = this.host.find(wake.target_thread_id);
      if (!binding) {
        let pending = this.opening.get(wake.target_thread_id);
        if (!pending) {
          pending = this.host.open(target, wake.target_thread_id);
          this.opening.set(wake.target_thread_id, pending);
          void pending
            .finally(() => {
              if (this.opening.get(wake.target_thread_id) === pending)
                this.opening.delete(wake.target_thread_id);
            })
            .catch(() => {});
        }
        binding = await pending;
      }
      if (
        !this.host.enabled() ||
        !this.host.valid(binding) ||
        binding.registeredProjectId !== target.project_id ||
        !sameProject(binding.repo, target.repo)
      )
        throw Error("authority_revoked");
      await binding.ask({
        method: "peer_thread_offer",
        dispatch_id: wake.dispatch_id,
      });
      status = "offered";
    } catch (error) {
      status = routeFailure(error);
    }
    // No arbitrary exception text, paths, or fabricated running state crosses the wire.
    await source.ask({
      method: "peer_thread_route_result",
      dispatch_id: wake.dispatch_id,
      status,
    });
  }
  async claim(
    binding: PeerBinding,
    dispatch: string,
  ): Promise<{ accepted: boolean; status: string }> {
    const offered = this.offers.get(binding.id);
    if (!this.host.enabled() || !this.host.valid(binding))
      throw Error("authority_revoked");
    if (
      !offered ||
      offered.binding !== binding ||
      offered.dispatch !== dispatch
    )
      throw Error("peer_thread_offer_required");
    const target = await this.host.target(binding.repo);
    if (!this.host.enabled() || !this.host.valid(binding) || target.project_id !== binding.registeredProjectId)
      throw Error("authority_revoked");
    const raw = await binding.ask({
      method: "peer_thread_claim",
      dispatch_id: dispatch,
    });
    if (
      !raw ||
      typeof raw !== "object" ||
      Array.isArray(raw) ||
      !("accepted" in raw) ||
      typeof raw.accepted !== "boolean" ||
      !("status" in raw) ||
      typeof raw.status !== "string" ||
      !/^[a-z_]{1,64}$/.test(raw.status)
    )
      throw Error("invalid_peer_thread_receipt");
    if (raw.accepted && this.offers.get(binding.id) === offered)
      this.offers.delete(binding.id);
    return { accepted: raw.accepted, status: raw.status };
  }
}
