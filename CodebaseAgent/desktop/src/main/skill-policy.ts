/** Durable policy and live-session adoption are separate outcomes. */
export async function applySkillPolicy<T extends object>(
  save: () => Promise<T>,
  adopt?: () => Promise<unknown>,
): Promise<T & { sessionUpdate?: "applied" | "unavailable" }> {
  const saved = await save();
  if (!adopt) return saved;
  try {
    await adopt();
    return { ...saved, sessionUpdate: "applied" };
  } catch {
    return { ...saved, sessionUpdate: "unavailable" };
  }
}
