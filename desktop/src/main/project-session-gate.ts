/**
 * Desktop registrations are local, but removing a visible entry must not
 * orphan an in-flight open or a live child. Reserve either operation before
 * its first await. A session's reservation ends only on actual child close.
 */
export class ProjectSessionGate {
  private readonly sessions = new Map<string, number>();
  private readonly removing = new Set<string>();

  beginSession(projectId: string): () => void {
    if (this.removing.has(projectId))
      throw Error("project_removal_in_progress");
    this.sessions.set(projectId, (this.sessions.get(projectId) ?? 0) + 1);
    let held = true;
    return () => {
      if (!held) return;
      held = false;
      const remaining = (this.sessions.get(projectId) ?? 1) - 1;
      if (remaining) this.sessions.set(projectId, remaining);
      else this.sessions.delete(projectId);
    };
  }

  beginRemoval(projectId: string): () => void {
    if (this.sessions.has(projectId)) throw Error("project_has_open_sessions");
    if (this.removing.has(projectId))
      throw Error("project_removal_in_progress");
    this.removing.add(projectId);
    let held = true;
    return () => {
      if (!held) return;
      held = false;
      this.removing.delete(projectId);
    };
  }
}
