import { launchableCredential } from "../model-credential";
import type { Settings } from "../shared";

type Profile = Settings["profiles"][number];
export type ModelChoice = { id: string; label: string; detail?: string };

export const modelChoiceLabel = (profile: Profile) =>
  profile.displayName || profile.model;

export const normalizeModelSearch = (text: string) =>
  text.trim().toLocaleLowerCase();

function groupBy<T>(items: T[], keyOf: (item: T) => string) {
  const groups = new Map<string, T[]>();
  for (const item of items) {
    const key = keyOf(item);
    const group = groups.get(key);
    if (group) group.push(item);
    else groups.set(key, [item]);
  }
  return groups;
}

function protocolLabel(profile: Profile) {
  switch (profile.protocol) {
    case "responses":
      return "Responses";
    case "chat_completions":
      return "Chat";
    default:
      return "";
  }
}

function serviceChoiceDetails(profiles: Profile[]) {
  const details = new Map<string, string>();
  for (const sameLabel of groupBy(profiles, modelChoiceLabel).values()) {
    if (sameLabel.length < 2) continue;
    const routes = groupBy(sameLabel, (p) => p.model);
    for (const [slug, sameRoute] of routes) {
      const protocols = groupBy(sameRoute, protocolLabel);
      for (const [protocol, sameProtocol] of protocols) {
        sameProtocol.forEach((p, index) => {
          const detail = [
            sameProtocol.length > 1 ? `#${index + 1}` : "",
            protocols.size > 1 ? protocol : "",
            routes.size > 1 ? slug : "",
          ]
            .filter(Boolean)
            .join(" · ");
          if (detail) details.set(p.id, detail);
        });
      }
    }
  }
  return details;
}

export function modelPickerChoices(
  profiles: Profile[],
  groupLabel: (profile: Profile) => string,
  needle: string,
  selected: string | undefined,
) {
  // Settings already excludes hidden profiles/services. Use the same credential
  // eligibility as the real choices, not the historical/stale selection.
  const launchable = profiles.filter((p) =>
    launchableCredential(p.credentialStatus),
  );
  const byService = groupBy(launchable, (p) =>
    p.service ? "service:" + p.service : "fallback:" + groupLabel(p),
  );
  const groups = [...byService].flatMap(([key, service]) => {
    const label = groupLabel(service[0]);
    // Resolve conflicts before live search or moving the selection to the top.
    // Matching fallback headings alone don't prove profiles share a service.
    const details = service[0].service
      ? serviceChoiceDetails(service)
      : undefined;
    const choices: ModelChoice[] = [];
    for (const p of service) {
      const name = modelChoiceLabel(p);
      if (
        needle &&
        ![name, p.id, p.model, label, p.service, p.backend].some(
          (text) => text && normalizeModelSearch(text).includes(needle),
        )
      )
        continue;
      const choice = { id: p.id, label: name, detail: details?.get(p.id) };
      if (p.id === selected) choices.unshift(choice);
      else choices.push(choice);
    }
    return choices.length ? [{ key, label, choices }] : [];
  });
  const selectedGroup = groups.findIndex((g) => g.choices[0].id === selected);
  if (selectedGroup > 0) groups.unshift(groups.splice(selectedGroup, 1)[0]);
  return { groups, available: groups.flatMap((group) => group.choices) };
}
