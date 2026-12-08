import type { CatalogRevision, Project } from "../shared.ts";

type RevisionRequest = { op: "catalogRevision"; repo?: string };
const token = (value: unknown): value is string =>
  typeof value === "string" &&
  value.length === 64 &&
  /^[a-f0-9]{64}$/.test(value);

/** A read-only change hint, never a list or a raw repository-path API. */
export async function readCatalogRevision(
  projectKey: unknown,
  lookup: (id: string) => Pick<Project, "path">,
  query: (request: RevisionRequest) => Promise<unknown>,
): Promise<CatalogRevision> {
  const request: RevisionRequest = { op: "catalogRevision" };
  const scoped = projectKey !== undefined;
  if (scoped) {
    if (
      typeof projectKey !== "string" ||
      projectKey.length !== 32 ||
      !/^[a-f0-9]{32}$/.test(projectKey)
    )
      throw Error("invalid_project_id");
    request.repo = lookup(projectKey).path;
  }
  const raw = await query(request);
  if (!raw || typeof raw !== "object" || Array.isArray(raw))
    throw Error("invalid_catalog_revision");
  const { catalog, project } = raw as Record<string, unknown>;
  if (!token(catalog) || (project !== null && (!scoped || !token(project))))
    throw Error("invalid_catalog_revision");
  // Do not relay any other sidecar fields across the preload boundary.
  return { catalog, project };
}
