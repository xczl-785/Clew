import type { GoogleClientInput } from "../shared";
export const personalSetup =
  "https://console.cloud.google.com/auth/overview/personal?apis=ws&clientType=web&isAgent=true";
export function setupLinks(gmail: boolean, drive: boolean, project?: string) {
  const cloud = "https://console.cloud.google.com";
  const apis = [
    gmail && "gmail.googleapis.com",
    drive && "drive.googleapis.com",
  ]
    .filter(Boolean)
    .join(",");
  const suffix =
    project && /^[a-z][a-z0-9-]{4,28}[a-z0-9]$/.test(project)
      ? "project=" + project
      : "";
  return {
    apis:
      cloud + "/flows/enableapi?apiid=" + apis + (suffix ? "&" + suffix : ""),
    clients: cloud + "/auth/clients" + (suffix ? "?" + suffix : ""),
    audience: cloud + "/auth/audience" + (suffix ? "?" + suffix : ""),
  };
}
export function parseGoogleClient(
  text: string,
  callback: string,
): { project?: string; client?: GoogleClientInput; error?: string } {
  try {
    const json = JSON.parse(text);
    const desktop = !!json?.installed;
    const web = desktop ? json.installed : json?.web;
    if (
      typeof web?.client_id !== "string" ||
      typeof web.client_secret !== "string" ||
      !web.client_id.trim() ||
      !web.client_secret.trim()
    )
      throw Error();
    const project =
      typeof web.project_id === "string" ? web.project_id : undefined;
    if (
      !desktop &&
      (!Array.isArray(web.redirect_uris) ||
        !web.redirect_uris.includes(callback))
    )
      return {
        project,
        error: "回调地址不匹配。请登记上方地址并重新下载 JSON。",
      };
    return {
      project,
      client: {
        clientId: web.client_id.trim(),
        clientSecret: web.client_secret.trim(),
        ...(desktop ? { desktop: true } : {}),
      },
    };
  } catch {
    return { error: "请选择有效的 Google Web 或桌面客户端 JSON。" };
  }
}
