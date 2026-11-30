/** A per-process choice over the existing safe settings projection, not a
 * configuration write, credential lookup, connection test, or default change. */
export async function sessionProfile(
  requested: unknown,
  settings: () => Promise<unknown>,
): Promise<string | undefined> {
  if (requested === undefined) return undefined;
  if (
    typeof requested !== "string" ||
    !requested.trim() ||
    requested.length > 512 ||
    requested.startsWith("--") ||
    /[\x00-\x1f\x7f]/.test(requested)
  )
    throw Error("invalid_model_profile");

  const snapshot = await settings();
  const profiles =
    snapshot && typeof snapshot === "object" && !Array.isArray(snapshot)
      ? (snapshot as { profiles?: unknown }).profiles
      : undefined;
  if (!Array.isArray(profiles)) throw Error("model_profile_unavailable");

  const matches = profiles.filter(
    (entry): entry is { id: string; credentialStatus?: unknown } =>
      !!entry &&
      typeof entry === "object" &&
      !Array.isArray(entry) &&
      entry.id === requested,
  );
  if (matches.length !== 1) throw Error("model_profile_unavailable");
  if (
    matches[0].credentialStatus !== "unverified" &&
    matches[0].credentialStatus !== "not_required" &&
    matches[0].credentialStatus !== "protected_configured"
  )
    throw Error("model_credentials_unavailable");
  return requested;
}

export function sessionArgs(repo: string, thread?: string, profile?: string) {
  return [
    "app-server",
    "--stdio",
    ...(thread ? ["--resume", thread] : ["--repo", repo]),
    ...(profile === undefined ? [] : ["--profile", profile]),
  ];
}
