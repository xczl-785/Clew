import type {
  ExternalPackage,
  ExternalSource,
  PluginSettings,
} from "../shared";
type Plugin = PluginSettings["items"][number];

export function githubSourcePinned(source: ExternalSource) {
  return (
    source.kind === "github" &&
    !!source.reference &&
    /^[a-f0-9]{40}$/i.test(source.reference)
  );
}

export function compareGithubUpdate(
  current: ExternalPackage,
  candidate: ExternalPackage,
) {
  if (
    current.id !== candidate.id ||
    !current.digest ||
    !candidate.digest ||
    current.source?.kind !== "github" ||
    candidate.source?.kind !== "github" ||
    current.source.repository !== candidate.source.repository ||
    current.source.reference !== candidate.source.reference ||
    current.source.subdirectory !== candidate.source.subdirectory
  )
    return "invalid";
  if (current.digest === candidate.digest) return "unchanged";
  return current.source.commit === candidate.source.commit
    ? "invalid"
    : "changed";
}

export function pluginNetworkFailure(error: unknown) {
  const value =
    error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : "";
  if (/\b(?:McpAuthUnavailable|plugin_credential_unavailable)\b/.test(value))
    return "暂时无法从系统读取或保存凭证。";
  if (/\b(?:McpAuthRequired|plugin_auth_expired)\b/.test(value))
    return "请检查凭证或重新登录服务。";
  if (/\b(?:McpInsufficientScope|McpAccessDenied)\b/.test(value))
    return "服务拒绝了当前授权范围，未获得工具目录。";
  if (
    /\b(?:McpRunnerUnavailable|McpLaunchDenied|McpEnvironmentUnavailable)\b/.test(
      value,
    )
  )
    return "请检查本机运行器、环境和启动权限。";
  if (/\bMcpCleanupUnconfirmed\b/.test(value))
    return "当前会话无法确认旧 MCP 进程已退出。";
  if (/\bMcpInvalidConfig\b/.test(value))
    return "当前会话无法读取有效的 MCP 配置。";
  if (/\b(?:McpProtocolError|McpRemoteError|McpResponseTooLarge)\b/.test(value))
    return "服务响应异常，请检查服务状态和 MCP 兼容性。";
  if (/\bMcpNoMatchingTools\b/.test(value))
    return "已连接服务，但没有找到所选工具。请检查工具类别与选择。";
  if (/\bMcpCatalogUnavailable\b/.test(value))
    return "服务返回的工具目录不完整或超过限制，暂时无法加载。";
  if (/\bMcpCatalogBudget\b/.test(value))
    return "当前会话的工具目录已达上限。请减少启用的工具。";
  if (/\bMcpInvalidSchema\b/.test(value))
    return "已连接服务，但 Clew 暂时无法识别所选工具的参数格式。";
  if (/\bMcpPartialTools\b/.test(value))
    return "可用工具已连接；部分所选工具未加载，请查看本页的工具说明。";
  if (/\bMcpUnavailable\b/.test(value))
    return "无法连接服务。请检查网络、代理或服务状态。";
  if (/\b(?:McpNetworkDns|oauth_network_dns)\b/.test(value))
    return "无法解析服务域名。请检查 DNS 设置后重试。";
  if (/\b(?:McpNetworkPublicDns|oauth_network_public_dns)\b/.test(value))
    // Historical diagnostics from before host-network alignment, not a current policy.
    return "旧版网络规则曾阻止连接。请重新检查服务连接状态。";
  if (/\b(?:McpNetworkProxy|oauth_network_proxy)\b/.test(value))
    return "未能通过代理连接服务。请检查代理设置和兼容性后重试。";
  if (
    /\b(?:McpTimeout|oauth_timeout|plugin_fetch_timeout|github_device_timeout)\b/.test(
      value,
    )
  )
    return "连接或请求超时。请检查网络后重试。";
  if (/\bplugin_github_login_required\b/.test(value))
    return "请先在插件设置中登录 GitHub，再重试。";
  if (/\bplugin_github_access_denied\b/.test(value))
    return "GitHub 无法访问此仓库。请核对地址、仓库权限，或重新登录。";
  if (/\bgithub_browser_unavailable\b/.test(value))
    return "无法打开 GitHub 授权页。请检查默认浏览器设置后重试。";
  if (/\b(?:plugin_fetch_connection|github_device_unavailable)\b/.test(value))
    return "无法连接到 GitHub。请检查网络或代理后重试。";
  return undefined;
}

type Overview = { text: string; tone?: "positive" | "warning" };
const overview: Record<Plugin["status"], Overview> = {
  not_installed: { text: "未安装" },
  enabled: { text: "已启用", tone: "positive" },
  connected: { text: "已连接", tone: "positive" },
  ready: { text: "已就绪", tone: "positive" },
  disabled: { text: "已停用" },
  error: { text: "连接有问题", tone: "warning" },
  needs_setup: { text: "待配置", tone: "warning" },
  auth_expired: { text: "授权已失效", tone: "warning" },
};

export function localAuthUnavailable(plugin: Plugin) {
  return (
    plugin.authorization === "unavailable" ||
    (plugin.authKind === "githubDevice" &&
      !plugin.githubDeviceLogin &&
      !plugin.githubDeviceConnected)
  );
}

export function pluginOverview(plugin: Plugin): Overview {
  if (plugin.cleanupPending || plugin.diagnostic === "plugin_cleanup_pending")
    return { text: "清理未完成", tone: "warning" };
  if (plugin.external?.packageReady === false)
    return { text: "待恢复插件包", tone: "warning" };
  if (!plugin.enabled) return overview[plugin.status];
  if (plugin.diagnostic === "plugin_mcp_owner_conflict")
    return { text: "服务名冲突", tone: "warning" };
  if (
    plugin.diagnostic === "plugin_mcp_package_invalid" ||
    plugin.skillStatus === "error"
  )
    return { text: "待修复", tone: "warning" };
  const services = plugin.external?.services ?? [];
  if (
    localAuthUnavailable(plugin) ||
    services.some((s) => s.authorization === "unavailable")
  )
    return { text: "本机授权不可用", tone: "warning" };
  if (services.some((s) => s.status === "launch_changed"))
    return { text: "待确认启动命令", tone: "warning" };
  if (services.some((s) => s.status === "auth_expired"))
    return overview.auth_expired;
  if (services.some((s) => s.status === "needs_setup"))
    return { text: "需要登录或凭证", tone: "warning" };
  if (
    plugin.status === "needs_setup" &&
    (plugin.authKind === "oauth" || plugin.authKind === "githubDevice")
  )
    return { text: "待授权", tone: "warning" };
  if (plugin.diagnostic === "McpPartialTools")
    return { text: "部分工具可用", tone: "warning" };

  if (plugin.enabled && plugin.google?.email && plugin.mcpStatus === "ready") {
    const google = plugin.google;
    const active = (key: string) =>
      plugin.options.some((o) => o.id === key && o.value === true);
    const services = (["drive", "gmail"] as const).filter(active);
    if (services.some((key) => !google[key]))
      return { text: "部分权限待授权", tone: "warning" };
    if (
      services.some(
        (key) => active(key + "_write") && google.writeState[key] !== "ready",
      )
    )
      return { text: "读取可用 · 写入待授权", tone: "warning" };
  }
  return overview[plugin.status];
}

export function pluginCheckBlocked(plugin: Plugin) {
  if (plugin.diagnostic === "plugin_mcp_package_invalid")
    return "请先修复插件包。";
  if (plugin.diagnostic === "plugin_mcp_owner_conflict")
    return "同名的手动 MCP 服务仍在使用。没有修改该服务。";
  if (localAuthUnavailable(plugin)) return "本机授权不可用";
  if (
    (plugin.authKind === "githubDevice" && !plugin.githubDeviceConnected) ||
    (plugin.authKind === "oauth" && plugin.authorization !== "authorized")
  )
    return "完成授权后可以测试连接。";
  return undefined;
}

export function isPluginInstalled(item: Plugin) {
  return item.installed || !!item.cleanupPending;
}

export function pluginGroups(
  items: Plugin[],
  query: string,
  installedOnly: boolean,
) {
  const needle = query.trim().toLocaleLowerCase();
  const visible = items.filter(
    (item) =>
      !needle ||
      [
        item.name,
        item.description,
        item.descriptionZh ?? "",
        item.mcp?.id ?? "",
        ...(item.external?.services.map((service) => service.id) ?? []),
      ].some((value) => value.toLocaleLowerCase().includes(needle)),
  );
  const installed = visible.filter(isPluginInstalled);
  // Catalog identity, not lifecycle state, owns the row's position.
  const builtin = visible.filter((item) => !item.external);
  const external = installed.filter((item) => !!item.external);
  const empty =
    needle &&
    !(installedOnly ? installed.length : builtin.length + external.length)
      ? "no_matches"
      : installedOnly && !installed.length
        ? "first_install"
        : undefined;
  return { installed, builtin, external, empty };
}
