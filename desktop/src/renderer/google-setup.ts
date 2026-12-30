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
    if (json?.installed)
      return { error: "请创建 Web 应用客户端，桌面客户端不能用于此回调。" };
    const web = json?.web;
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
      !Array.isArray(web.redirect_uris) ||
      !web.redirect_uris.includes(callback)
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
      },
    };
  } catch {
    return { error: "请选择有效的 Google Web 客户端 JSON。" };
  }
}
