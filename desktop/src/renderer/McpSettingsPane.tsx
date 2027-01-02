import { settingsText as st } from "./settings-locales";
import { pluginNetworkFailure } from "./plugin-ux-surface";
import { useI18n } from "./i18n";
import {
  type FormEvent,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type {
  McpDestination,
  McpEdit,
  McpProbeReport,
  McpRuntimeStatus,
  McpSettings,
} from "../shared";
import { ArrowLeft, Plus, Settings, X } from "lucide-react";
import {
  Button,
  Checkbox,
  Disclosure,
  DisclosureContent,
  DisclosureTrigger,
  IconButton,
  Input,
  SegmentedControl,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from "./ui";

type Server = McpSettings["servers"][number];
type Transport = McpDestination["transport"];
type Editor = { kind: "add" } | { kind: "details" | "replace"; id: string };
type Check = { id: string; version: string; report: McpProbeReport };
type Pending = "read" | "write" | "check" | "login" | "logout";
type Authorization = NonNullable<Server["authorization"]>;
type LoginAttempt = {
  version: string;
  id: string;
  cancelling: boolean;
};
type AuthorizationActions = {
  attempt: LoginAttempt | undefined;
  login: (id: string) => void;
  cancel: () => void;
  logout: (id: string) => void;
};

export const stdioProjectRequired =
  "本地 STDIO MCP 服务需要已登记的项目作为工作目录。请在工作台通过「打开文件夹」登记项目后重试。";

const transportName = (t: Server["transport"]) =>
  t === "google" ? "Google REST" : t === "stdio" ? "STDIO" : "Streamable HTTP";
const errorHas = (error: unknown, code: string) =>
  error instanceof Error && error.message.split(/[^A-Za-z_]+/).includes(code);

function describeRuntime(
  sessionId: string | undefined,
  status?: McpRuntimeStatus,
) {
  if (!sessionId) return st("打开会话后可查看实际的 MCP 工具目录状态。");
  switch (status?.state) {
    case "inactive":
      return st("当前会话没有启用的 MCP 服务。");
    case "pending":
      return st("当前会话将在下一轮尝试加载已保存的配置。");
    case "refreshing":
      return st("当前会话正在刷新 MCP 工具目录。");
    case "ready":
      return st("当前会话已连接 MCP 服务并更新工具目录。");
    case "partial":
      return [
        st("部分 MCP 服务未能加载。"),
        ...Object.entries(status.serverErrors).map(([id, code]) => {
          const message = pluginNetworkFailure(code);
          return message
            ? `${id} · ${st(message)} (${code})`
            : `${id} · ${code}`;
        }),
      ].join(" ");
    case "failed":
      if (status.code === "McpInvalidConfig")
        return st("当前会话无法读取有效的 MCP 配置。");
      if (status.code === "McpCleanupUnconfirmed")
        return st("当前会话无法确认旧 MCP 进程已退出。");
      return st(
        pluginNetworkFailure(status.code) ?? "当前会话未能刷新 MCP 工具目录。",
      );
    default:
      return st("尚未确认当前会话的 MCP 工具目录状态。");
  }
}

function operationError(error: unknown, operation: Pending) {
  if (errorHas(error, "mcp_server_exists")) return st("该服务名称已登记。");
  if (errorHas(error, "invalid_mcp_edit"))
    return st("配置格式无效。请核对名称、传输参数或工具选择后再试。");
  if (errorHas(error, "mcp_stop_before_revoking"))
    return st("请先停用服务，再移除最后一项许可。");
  if (errorHas(error, "mcp_tools_required"))
    return st("至少需要一项许可：选择工具，或允许服务声明的资源。");
  if (errorHas(error, "invalid_configuration"))
    return st("本机共享配置无效，无法在这里覆盖。请核对配置文件。");
  if (errorHas(error, "protected_path"))
    return st("这个配置文件不能在这里修改。");
  if (errorHas(error, "mcp_policy_unavailable"))
    return st("无法读取工作区的有效权限，本次没有连接。");
  if (errorHas(error, "mcp_project_required")) return st(stdioProjectRequired);
  if (errorHas(error, "mcp_probe_timeout")) return st("服务响应超时，请重试。");
  if (errorHas(error, "mcp_server_not_found"))
    return st("该服务已不存在，请重新打开 MCP 服务设置。");
  if (
    errorHas(error, "busy") ||
    errorHas(error, "mcp_check_in_progress") ||
    errorHas(error, "mcp_confirmation_in_progress")
  )
    return st("配置或检查正被使用，请稍后重试。");
  if (errorHas(error, "oauth_policy_denied"))
    return st("本次授权不符合服务的连接安全要求，未继续。");
  if (errorHas(error, "oauth_storage") || errorHas(error, "oauth_unsupported"))
    return st("暂时无法读取或保存登录信息。");
  if (errorHas(error, "oauth_timeout")) return st("等待授权超时，可重试。");
  if (errorHas(error, "oauth_callback_denied"))
    return st("服务方未批准授权，可重试。");
  if (errorHas(error, "oauth_already_authorized"))
    return st("此服务已有本机授权。请重新打开此页以刷新状态。");
  if (errorHas(error, "oauth_invalid_configuration"))
    return st("OAuth 配置无效，请核对 HTTPS 服务地址、发行者及公共客户端 ID。");
  if (operation === "login") return st("未能完成 OAuth 授权，可重试。");
  if (operation === "logout") return st("未能移除本机授权，可重试。");
  if (operation === "read") return st("无法读取本机 MCP 配置。");
  return operation === "check"
    ? st("未能完成检查，请重试。")
    : st("未能保存更改，请重试。");
}

function checkLabel(report: McpProbeReport) {
  if (report.cleanup === "unconfirmed") return st("未能确认连接或进程已清理");
  switch (report.status) {
    case "available":
      return st("上次检查通过");
    case "unavailable":
      return st("上次检查未通过");
    case "policyDenied":
      return st("当前权限不允许检查");
    case "needsAuthorization":
      return st("需要 OAuth 授权");
    case "insufficientScope":
      return st("当前授权范围不足");
    case "unsupportedPlatform":
      return st("当前平台不支持检查");
    case "cancelled":
      return st("上次检查已取消");
  }
}

function resourceCapability(report?: McpProbeReport) {
  return report?.status === "available" &&
    (report.cleanup === "transportClosed" ||
      report.cleanup === "processGroupReclaimed")
    ? report.resources
    : undefined;
}

function checkDescription(
  report: McpProbeReport,
  transport: Server["transport"],
) {
  if (report.cleanup === "unconfirmed")
    return st("无法确认服务已关闭，此次检查未通过。");
  if (report.status === "policyDenied")
    return st(
      transport === "stdio"
        ? "当前工作区不允许运行这个服务。"
        : "服务地址或连接设置不符合安全要求。",
    );
  if (report.status === "unsupportedPlatform")
    return st("此平台不支持运行该传输。");
  if (report.status === "unavailable")
    return st("无法连接服务或获取工具列表，请检查配置。");
  if (report.status === "needsAuthorization")
    return st("服务需要 OAuth 授权。请核对本机授权，再重新检查。");
  if (report.status === "insufficientScope")
    return st("服务拒绝了当前授权范围，未获得工具目录。");
  if (report.status === "cancelled") return st("检查已取消，没有更改配置。");
  return st("连接成功。");
}

function savedAuthorization(server: Server) {
  return server.transport === "streamable_http"
    ? server.authorization
    : undefined;
}

function authorizationLabel(status: Authorization, attempt?: LoginAttempt) {
  if (attempt)
    return attempt.cancelling ? st("正在取消授权…") : st("正在授权…");
  switch (status) {
    case "signedOut":
      return st("尚未授权");
    case "authorized":
      return st("本机已授权");
    case "reauthorizationRequired":
      return st("需要重新授权");
    case "unavailable":
      return st("本机授权状态不可用");
  }
}

function AuthorizationButton({
  id,
  status,
  actions,
  working,
}: {
  id: string;
  status: Authorization;
  actions: AuthorizationActions;
  working: boolean;
}) {
  const attempt = actions.attempt?.id === id ? actions.attempt : undefined;
  if (
    !attempt &&
    status !== "signedOut" &&
    status !== "reauthorizationRequired"
  )
    return null;
  const label = attempt
    ? attempt.cancelling
      ? st("正在取消…")
      : st("取消授权")
    : status === "reauthorizationRequired"
      ? st("重新授权")
      : st("授权");
  return (
    <Button
      type="button"
      variant="secondary"
      size="sm"
      className="cba-settings-secondary cba-mcp-auth-action h-[30px] whitespace-nowrap px-2.5 text-sm"
      aria-label={label + " " + id}
      data-testid={(attempt ? "mcp-oauth-cancel-" : "mcp-authenticate-") + id}
      disabled={attempt ? attempt.cancelling : working}
      onClick={attempt ? actions.cancel : () => actions.login(id)}
    >
      {label}
    </Button>
  );
}

function OptionalValues({
  title,
  values,
  max,
  maxLength,
  emptyAllowed = false,
  onChange,
}: {
  title: string;
  values: string[];
  max: number;
  maxLength: number;
  emptyAllowed?: boolean;
  onChange: (values: string[]) => void;
}) {
  return (
    <div className="cba-mcp-optional-values grid min-w-0 gap-[7px] [&_.cba-settings-secondary]:justify-self-stretch">
      {values.map((value, index) => (
        <div
          className="cba-mcp-value-row flex min-w-0 items-center justify-between gap-2.5"
          key={index}
        >
          <Input
            className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
            aria-label={title + " " + (index + 1)}
            type="text"
            value={value}
            required={!emptyAllowed}
            maxLength={maxLength}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) =>
              onChange(
                values.map((old, i) =>
                  i === index ? event.target.value : old,
                ),
              )
            }
          />
          <IconButton
            type="button"
            size="sm"
            className="cba-mcp-icon-button size-7 text-muted hover:text-primary"
            aria-label={st("移除") + title + " " + (index + 1)}
            onClick={() => onChange(values.filter((_, i) => i !== index))}
          >
            <X size={14} aria-hidden="true" />
          </IconButton>
        </div>
      ))}
      <Button
        type="button"
        variant="secondary"
        size="sm"
        className="cba-settings-secondary h-[30px] px-2.5 text-sm"
        disabled={values.length >= max}
        onClick={() => onChange([...values, ""])}
      >
        {st("添加")}
        {title}
      </Button>
    </div>
  );
}

function DestinationForm({
  server,
  pending,
  save,
  problem,
}: {
  server?: Server;
  pending: boolean;
  save: (edit: McpEdit) => void;
  problem: string;
}) {
  const heading = useId();
  const [name, setName] = useState("");
  const [transport, setTransport] = useState<Transport>(
    server?.transport === "streamable_http" ? "streamable_http" : "stdio",
  );
  const [url, setUrl] = useState("");
  const [httpAuth, setHttpAuth] = useState<"none" | "oauth">(
    server?.authorization ? "oauth" : "none",
  );
  const [issuer, setIssuer] = useState("");
  const [clientId, setClientId] = useState("");
  const [command, setCommand] = useState("");
  const [args, setArgs] = useState<string[]>([]);
  const [cwd, setCwd] = useState("");
  const [envVars, setEnvVars] = useState<string[]>([]);
  const [validation, setValidation] = useState("");
  const missingRequired =
    (!server && !name.trim()) ||
    !(transport === "stdio" ? command : url).trim();

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || !event.currentTarget.reportValidity()) return;
    setValidation("");
    let destination: McpDestination;
    if (transport === "streamable_http") {
      const raw = url.trim();
      // Explain common input mistakes without becoming the policy authority.
      // The host validates the raw URL, including canonical loopback forms.
      let address: URL;
      try {
        address = new URL(raw);
      } catch {
        setValidation(st("请输入完整的 URL。"));
        return;
      }
      if (
        !/^https?:\/\//.test(raw) ||
        /[\\\s]/.test(raw) ||
        address.username ||
        address.password ||
        /[?#]/.test(raw)
      ) {
        setValidation(st("请填写直连 URL，不含用户名、密码、查询参数或片段。"));
        return;
      }
      const pinnedIssuer = issuer.trim();
      const publicId = clientId.trim();
      if (httpAuth === "oauth") {
        if (
          address.protocol !== "https:" &&
          !["localhost", "127.0.0.1", "[::1]"].includes(address.hostname)
        ) {
          setValidation(
            st("OAuth 服务需要 HTTPS 地址，本机回环地址可使用 HTTP。"),
          );
          return;
        }
        if (publicId && !pinnedIssuer) {
          setValidation(
            st("填写公共客户端 ID 时，也需要填写发行者（Issuer）。"),
          );
          return;
        }
      }
      destination = {
        transport,
        url: raw,
        ...(httpAuth === "oauth"
          ? {
              oauth: {
                ...(pinnedIssuer ? { issuer: pinnedIssuer } : {}),
                ...(publicId ? { clientId: publicId } : {}),
              },
            }
          : {}),
      };
    } else {
      if (envVars.some((item) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(item))) {
        setValidation(st("环境变量请逐项填写名称，不填等号或值。"));
        return;
      }
      destination = {
        transport,
        command,
        args,
        ...(cwd ? { cwd } : {}),
        ...(envVars.length ? { envVars } : {}),
      };
    }
    save(
      server
        ? { action: "update", id: server.id, destination }
        : { action: "add", id: name, destination },
    );
  }

  return (
    <form
      className="cba-mcp-editor grid min-w-0 gap-2"
      onSubmit={submit}
      aria-labelledby={heading}
    >
      <span id={heading} className="cba-settings-sr sr-only">
        {server ? st("替换服务连接配置") : st("添加 MCP 服务")}
      </span>
      <fieldset
        className="cba-mcp-fields m-0 grid min-w-0 gap-2 border-0 p-0"
        disabled={pending}
      >
        {server ? (
          <p
            className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
            data-mcp-focus
            tabIndex={-1}
          >
            {st(
              "请完整填写新的连接配置。更改地址、认证方式或启动参数会停用服务，并清除原工具选择。",
            )}
          </p>
        ) : (
          <label className="cba-mcp-field cba-mcp-field-card grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere] rounded-[10px] border border-solid border-subtle bg-surface px-3 py-2.5">
            <span>{st("服务名称")}</span>
            <Input
              className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
              data-mcp-focus
              data-testid="mcp-server-name"
              value={name}
              required
              maxLength={32}
              pattern="[A-Za-z0-9][A-Za-z0-9_.\-]*"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setName(event.target.value)}
            />
            <small>{st("最多 32 个字符；以字母或数字开头，可含 . _ -")}</small>
          </label>
        )}
        <fieldset className="cba-mcp-transport m-0 min-w-0 border-0 p-0">
          <legend className="cba-settings-sr sr-only">{st("类型")}</legend>
          <SegmentedControl
            aria-label={st("类型")}
            options={[
              {
                value: "stdio",
                label: transportName("stdio"),
                testId: "mcp-type-stdio",
              },
              {
                value: "streamable_http",
                label: transportName("streamable_http"),
                testId: "mcp-type-http",
              },
            ]}
            value={transport}
            disabled={pending}
            className="grid grid-cols-2 gap-[3px] rounded-[9px] border border-solid border-subtle bg-surface p-[3px] [&>button]:min-h-[27px] [&>button]:h-auto [&>button]:rounded-[6px] [&>button]:px-[5px] [&>button]:py-[3px] [&>button]:whitespace-normal [&>button]:[overflow-wrap:anywhere] [&>button[aria-checked=true]]:font-semibold"
            onValueChange={(kind) => {
              setTransport(
                kind === "streamable_http" ? "streamable_http" : "stdio",
              );
              setValidation("");
            }}
          />
        </fieldset>
        {transport === "streamable_http" ? (
          <div className="cba-mcp-field-card cba-mcp-http-body rounded-[10px] border border-solid border-subtle bg-surface px-3 py-2.5 grid min-w-0 gap-2.5">
            <label className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
              <span>URL</span>
              <Input
                className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
                type="url"
                data-testid="mcp-http-url"
                aria-describedby={heading + "-url"}
                value={url}
                required
                maxLength={2048}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setUrl(event.target.value)}
              />
              <small id={heading + "-url"}>
                {httpAuth === "oauth"
                  ? st("OAuth 服务使用 HTTPS。")
                  : st("使用 HTTPS；仅本机环回地址可用 HTTP。")}{" "}
                {st("不填认证信息。")}
              </small>
            </label>
            <div className="cba-mcp-detail-row cba-mcp-field flex min-w-0 items-center justify-between gap-2.5 border-0 border-t border-solid border-subtle pt-2 text-sm font-medium text-primary">
              <span id={heading + "-auth"}>{st("认证方式")}</span>
              <Select
                value={httpAuth}
                disabled={pending}
                onValueChange={(value) => {
                  setHttpAuth(value === "oauth" ? "oauth" : "none");
                  setValidation("");
                }}
              >
                <SelectTrigger
                  className="cba-settings-select h-control-md max-w-full"
                  data-testid="mcp-http-auth"
                  aria-labelledby={heading + "-auth"}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="none">{st("无认证")}</SelectItem>
                  <SelectItem value="oauth">OAuth</SelectItem>
                </SelectContent>
              </Select>
            </div>
            {httpAuth === "oauth" && (
              <Disclosure className="cba-mcp-oauth-options grid min-w-0 gap-2.5 text-sm text-muted">
                <DisclosureTrigger
                  className="min-h-7 w-fit max-w-full p-0 text-sm font-normal text-muted hover:text-primary"
                  disabled={pending}
                >
                  {st("OAuth 高级选项")}
                </DisclosureTrigger>
                <DisclosureContent className="grid min-w-0 gap-2.5 p-0">
                  <label className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
                    <span>{st("发行者（Issuer，可选）")}</span>
                    <Input
                      className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
                      type="url"
                      value={issuer}
                      maxLength={4096}
                      autoComplete="off"
                      spellCheck={false}
                      data-testid="mcp-oauth-issuer"
                      onChange={(event) => setIssuer(event.target.value)}
                    />
                  </label>
                  <label className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
                    <span>{st("公共客户端 ID（可选）")}</span>
                    <Input
                      className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
                      value={clientId}
                      maxLength={512}
                      autoComplete="off"
                      spellCheck={false}
                      data-testid="mcp-oauth-client-id"
                      onChange={(event) => setClientId(event.target.value)}
                    />
                    <small>
                      {st(
                        "留空使用自动注册。使用预注册的公共客户端时，须同时填写发行者，不填写客户端密钥。",
                      )}
                    </small>
                  </label>
                </DisclosureContent>
              </Disclosure>
            )}
          </div>
        ) : (
          <div className="cba-mcp-field-card cba-mcp-stdio-body rounded-[10px] border border-solid border-subtle bg-surface px-3 py-2.5 [&>.cba-mcp-field+.cba-mcp-field]:mt-2.5 [&>.cba-mcp-field+.cba-mcp-field]:border-0 [&>.cba-mcp-field+.cba-mcp-field]:border-t [&>.cba-mcp-field+.cba-mcp-field]:border-solid [&>.cba-mcp-field+.cba-mcp-field]:border-subtle [&>.cba-mcp-field+.cba-mcp-field]:pt-[9px]">
            <label className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
              <span>{st("启动命令")}</span>
              <Input
                className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
                data-testid="mcp-stdio-command"
                value={command}
                required
                maxLength={4096}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setCommand(event.target.value)}
              />
              <small>
                {st(
                  "受信任的本机程序路径或 PATH 中的命令（如 npx、uvx）。不经过 Shell。",
                )}
              </small>
            </label>
            <div className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
              <span>{st("参数（可选）")}</span>
              <OptionalValues
                title={st("参数")}
                values={args}
                max={64}
                maxLength={4096}
                emptyAllowed
                onChange={setArgs}
              />
              <small>{st("每项按原样传给程序，不按空格拆分。")}</small>
            </div>
            <div className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
              <span>{st("环境变量传递（可选）")}</span>
              <OptionalValues
                title={st("环境变量名称")}
                values={envVars}
                max={32}
                maxLength={128}
                onChange={setEnvVars}
              />
              <small>
                {st("只填写要传递的名称，不存值；请勿把凭据写进命令参数。")}
              </small>
            </div>
            <label className="cba-mcp-field grid min-w-0 gap-1.5 text-sm font-medium text-primary [&>small]:m-0 [&>small]:text-xs [&>small]:font-normal [&>small]:leading-[1.5] [&>small]:text-muted [&>small]:[overflow-wrap:anywhere]">
              <span>{st("工作目录（可选）")}</span>
              <Input
                className="h-[33px] min-w-0 border-subtle bg-raised px-[9px] py-[5px] select-text"
                data-testid="mcp-stdio-cwd"
                value={cwd}
                maxLength={4096}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setCwd(event.target.value)}
              />
              <small>{st("相对工作区的目录；留空使用工作区。")}</small>
            </label>
          </div>
        )}
      </fieldset>
      {(validation || problem) && (
        <p className="cba-mcp-error m-0 text-sm text-danger" role="alert">
          {validation || problem}
        </p>
      )}
      <div className="cba-mcp-footer flex min-w-0 items-center justify-between gap-2.5 flex-wrap justify-end">
        <Button
          type="submit"
          variant="primary"
          size="sm"
          className="cba-mcp-primary h-7 rounded-[8px] px-2.5 text-sm font-normal"
          disabled={pending || missingRequired}
          data-testid="mcp-save"
        >
          {pending ? st("正在保存…") : st("保存")}
        </Button>
      </div>
    </form>
  );
}

function ServerDetails({
  server,
  report,
  pending,
  working,
  problem,
  notice,
  authorizationActions,
  projectId,
  replace,
  check,
  allowResources,
  write,
}: {
  server: Server;
  report?: McpProbeReport;
  pending: Pending | undefined;
  working: boolean;
  problem: string;
  notice: string;
  authorizationActions: AuthorizationActions;
  projectId?: string;
  replace: () => void;
  check: () => void;
  allowResources: (allowed: boolean) => void;
  write: (edit: McpEdit) => void;
}) {
  const [view, setView] = useState<"details" | "remove">("details");
  const resourceHelp = useId();
  const resources = resourceCapability(report);
  const defaultAdmission = server.deniedTools !== undefined;
  const configuredNames = server.deniedTools ?? server.enabledTools;
  const lastResourceGrant =
    server.enabled &&
    !defaultAdmission &&
    server.allowResources &&
    !server.enabledTools.length;
  const authorization = savedAuthorization(server);
  const loginAttempt =
    authorizationActions.attempt?.id === server.id
      ? authorizationActions.attempt
      : undefined;
  const [selection, setSelection] = useState(() => new Set(configuredNames));
  useEffect(() => {
    const eligible = new Set(
      report?.status === "available"
        ? report.tools
            .filter((tool) => tool.schemaSupported)
            .map((tool) => tool.name)
        : [],
    );
    const saved = new Set(configuredNames);
    setSelection(
      (before) =>
        new Set(
          [...before].filter((name) => saved.has(name) || eligible.has(name)),
        ),
    );
  }, [report, configuredNames]);
  const tools = report?.status === "available" ? report.tools : [];
  const discovered = new Map(tools.map((tool) => [tool.name, tool]));
  const choices = [
    ...tools.map((tool) => tool.name),
    ...configuredNames.filter((name) => !discovered.has(name)),
  ];
  const changed =
    selection.size !== configuredNames.length ||
    configuredNames.some((name) => !selection.has(name));
  const clearingLastGrant =
    server.enabled &&
    !defaultAdmission &&
    !selection.size &&
    !(server.allowResources && resources === "advertised");

  return (
    <div className="cba-mcp-editor grid min-w-0 gap-2">
      <div className="cba-mcp-field-card cba-mcp-detail-row rounded-[10px] border border-solid border-subtle bg-surface px-3 py-2.5 flex min-w-0 items-center justify-between gap-2.5 [&>div]:min-w-0 [&>div]:[overflow-wrap:anywhere] [&_b]:m-0 [&_b]:text-sm [&_b]:font-semibold [&_.cba-mcp-note]:mt-[3px]">
        <div>
          <b>{transportName(server.transport)}</b>
          {server.httpOrigin && (
            <div className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]">
              {server.httpOrigin}
            </div>
          )}
        </div>
        <Button
          type="button"
          variant="secondary"
          size="sm"
          className="cba-settings-secondary h-[30px] px-2.5 text-sm"
          disabled={working || view === "remove"}
          data-testid="mcp-replace"
          onClick={replace}
        >
          {server.transport === "stdio"
            ? st("替换启动配置")
            : st("替换连接地址")}
        </Button>
      </div>
      {authorization && (
        <section
          className="cba-mcp-field-card cba-mcp-detail-row cba-mcp-oauth-detail rounded-[10px] border border-solid border-subtle bg-surface px-3 py-2.5 flex min-w-0 items-center justify-between gap-2.5 [@media(max-width:470px)]:flex-col [@media(max-width:470px)]:items-start [&>div]:min-w-0 [&>div]:[overflow-wrap:anywhere] [&_h3]:m-0 [&_h3]:text-sm [&_h3]:font-semibold [&_.cba-mcp-note]:mt-[3px]"
          aria-label={st("本机 OAuth 授权")}
        >
          <div>
            <h3>{st("本机 OAuth 授权")}</h3>
            <p
              className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
              role="status"
              tabIndex={-1}
              data-testid={"mcp-oauth-status-" + server.id}
            >
              {authorizationLabel(authorization, loginAttempt)}
            </p>
            <p className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]">
              {loginAttempt
                ? st("请在系统浏览器完成授权，或在这里取消。")
                : authorization === "authorized"
                  ? st("授权已存于本机，不代表服务已连接。")
                  : st("授权不调用工具，也不启用服务。")}
            </p>
          </div>
          <div className="cba-mcp-controls flex shrink-0 items-center gap-2">
            <AuthorizationButton
              id={server.id}
              status={authorization}
              actions={authorizationActions}
              working={working || view === "remove"}
            />
            {!loginAttempt &&
              (authorization === "authorized" ||
                authorization === "reauthorizationRequired") && (
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  className="cba-settings-secondary h-[30px] px-2.5 text-sm"
                  data-testid="mcp-oauth-logout"
                  aria-label={st("移除 ") + server.id + st(" 的本机授权")}
                  disabled={working || view === "remove"}
                  onClick={() => authorizationActions.logout(server.id)}
                >
                  {st("移除本机授权")}
                </Button>
              )}
          </div>
        </section>
      )}
      {(!server.owner || server.owner === "manual") && (
        <label className="flex items-start gap-2 rounded-lg border border-subtle bg-surface p-3 text-sm">
          <Checkbox
            data-testid="mcp-trust-read-only"
            checked={server.trustReadOnlyHints === true}
            disabled={
              working || view === "remove" || !!server.configurationError
            }
            onCheckedChange={(checked) =>
              write({
                action: "setTrustReadOnlyHints",
                id: server.id,
                trusted: checked === true,
              })
            }
          />
          <span>
            {st("信任此服务的只读标注")}
            <small className="block text-xs text-muted">
              {st(
                "仅在你信任该服务时开启：标记为只读的工具可免确认，仍受已保存权限限制。",
              )}
            </small>
          </span>
        </label>
      )}
      <section
        className="cba-mcp-field-card cba-mcp-detail-work rounded-[10px] border border-solid border-subtle bg-surface px-3 py-2.5 grid min-w-0 gap-2"
        aria-label={st("检查与工具")}
      >
        <div className="cba-mcp-detail-row flex min-w-0 items-center justify-between gap-2.5 [&>div]:min-w-0 [&>div]:[overflow-wrap:anywhere] [&_h3]:m-0 [&_h3]:text-sm [&_h3]:font-semibold [&_.cba-mcp-note]:mt-[3px]">
          <div>
            <h3>{st("检查与工具")}</h3>
            <p className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]">
              {server.transport === "stdio" && !projectId
                ? st(stdioProjectRequired)
                : pending === "check"
                  ? st("正在检查连接…")
                  : report
                    ? checkDescription(report, server.transport)
                    : st(
                        "检查只核对服务声明和工具目录，不调用工具、不访问资源。",
                      )}
            </p>
          </div>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            className="cba-settings-secondary h-[30px] px-2.5 text-sm"
            disabled={
              working ||
              (server.transport === "stdio" && !projectId) ||
              view === "remove"
            }
            data-testid="mcp-check"
            onClick={check}
          >
            {pending === "check" ? st("检查中…") : st("检查连接")}
          </Button>
        </div>
        {report && pending !== "check" && (
          <p
            className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
            role="status"
            data-testid="mcp-check-result"
          >
            {checkLabel(report)}
            {report.status === "available" && !tools.length
              ? st("，没有发现工具。")
              : "。"}
          </p>
        )}
        {report?.stderrTail && (
          <pre
            className="max-h-40 overflow-auto whitespace-pre-wrap rounded border border-subtle bg-raised p-2 text-xs text-muted"
            aria-label={st("服务诊断日志")}
          >
            {report.stderrTail}
          </pre>
        )}
        {choices.length > 0 && (
          <>
            <fieldset
              className="cba-settings-card cba-settings-group cba-mcp-tools m-0 grid min-w-0 gap-0 rounded-[11px] border border-solid border-subtle bg-raised p-0 [.cba-settings-page_&.cba-mcp-tools]:gap-0 [.cba-settings-page_&.cba-mcp-tools]:p-0"
              disabled={working || view === "remove"}
            >
              <legend className="cba-settings-sr sr-only">
                {st("允许的工具")}
              </legend>
              {choices.map((name) => {
                const tool = discovered.get(name);
                const unavailable = !tool?.schemaSupported;
                const selected = defaultAdmission
                  ? !selection.has(name) && !unavailable
                  : selection.has(name);
                return (
                  <label
                    className="cba-mcp-tool flex min-w-0 items-center justify-between gap-2.5 px-2.5 py-[7px] [overflow-wrap:anywhere] [&+label]:border-0 [&+label]:border-t [&+label]:border-solid [&+label]:border-subtle [&_span]:min-w-0 [&_b]:m-0 [&_b]:text-sm [&_b]:font-semibold [&_small]:block [&_small]:text-xs [&_small]:text-muted"
                    key={name}
                  >
                    <span>
                      <b>{name}</b>
                      {tool?.description && <small>{tool.description}</small>}
                      {unavailable && (
                        <small>
                          {tool
                            ? tool.schemaDiagnostic?.code ===
                              "duplicate_tool_name"
                              ? st("工具名称重复")
                              : `${st("不支持的工具参数结构")} ${tool.schemaDiagnostic?.code ?? ""} ${tool.schemaDiagnostic?.path || "/"}`
                            : report?.status === "available"
                              ? st("本次未发现")
                              : st("已保存，未经本次检查")}
                        </small>
                      )}
                    </span>
                    <Checkbox
                      data-testid={"mcp-tool-" + name}
                      checked={selected}
                      disabled={
                        working ||
                        view === "remove" ||
                        (unavailable && !selected && !selection.has(name))
                      }
                      onCheckedChange={(checked) => {
                        const enabled = checked === true;
                        setSelection((before) => {
                          const next = new Set(before);
                          if (enabled === defaultAdmission) next.delete(name);
                          else next.add(name);
                          return next;
                        });
                      }}
                    />
                  </label>
                );
              })}
            </fieldset>
            <p className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]">
              {clearingLastGrant
                ? st("请先停用服务，再清空最后的工具许可。")
                : (defaultAdmission ? st("已排除 ") : st("已选 ")) +
                  selection.size +
                  st("。调用时按会话权限和工具规则处理。")}
            </p>
          </>
        )}
        <div className="cba-mcp-detail-row cba-mcp-resource-permission flex min-w-0 items-center justify-between gap-2.5 mt-0.5 items-start border-0 border-t border-solid border-subtle pt-2.5 [&>div]:min-w-0 [&>div]:[overflow-wrap:anywhere] [&_h3]:m-0 [&_h3]:text-sm [&_h3]:font-semibold [&_.cba-mcp-note]:mt-[3px]">
          <div>
            <h3>{st("允许会话访问资源")}</h3>
            {resources && pending !== "check" && (
              <p
                className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
                role="status"
                data-testid="mcp-resource-capability"
              >
                {resources === "advertised"
                  ? st("服务声明了资源能力。")
                  : st("服务未声明资源能力。")}
              </p>
            )}
            <p
              className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
              id={resourceHelp}
            >
              {lastResourceGrant
                ? st("请先停用服务，再关闭最后的资源许可。")
                : st(
                    "在新建或重新打开会话时生效。列出和读取资源仍需分别批准。",
                  )}
            </p>
          </div>
          <Switch
            className="cba-settings-switch mt-0.5 shrink-0 disabled:opacity-60"
            aria-label={st("允许会话访问资源")}
            aria-describedby={resourceHelp}
            data-testid="mcp-allow-resources"
            checked={server.allowResources}
            disabled={working || view === "remove" || lastResourceGrant}
            onCheckedChange={allowResources}
          />
        </div>
      </section>
      {notice && (
        <p
          className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
          role="status"
        >
          {notice}
        </p>
      )}
      {problem && (
        <p className="cba-mcp-error m-0 text-sm text-danger" role="alert">
          {problem}
        </p>
      )}
      {view === "remove" && (
        <p
          className="cba-mcp-note m-0 text-xs leading-[1.5] text-muted [overflow-wrap:anywhere]"
          role="status"
        >
          {st("移除「")}
          {server.id}
          {st("」的共享登记及工具选择。不删除本机程序或会话。")}
        </p>
      )}
      <div className="cba-mcp-footer cba-mcp-detail-footer flex min-w-0 items-center justify-between gap-2.5 flex-wrap justify-end [&>.cba-mcp-remove:first-child]:me-auto">
        {view === "remove" ? (
          <>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="cba-settings-secondary h-[30px] px-2.5 text-sm"
              disabled={working}
              onClick={() => setView("details")}
            >
              {st("取消")}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="cba-settings-secondary cba-mcp-remove h-[30px] px-2.5 text-sm text-danger [.cba-settings-page_&.cba-mcp-remove]:text-danger"
              data-testid="mcp-confirm-remove"
              disabled={working}
              onClick={() => write({ action: "remove", id: server.id })}
            >
              {st("确认移除")}
            </Button>
          </>
        ) : (
          <>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="cba-settings-secondary cba-mcp-remove h-[30px] px-2.5 text-sm text-danger [.cba-settings-page_&.cba-mcp-remove]:text-danger"
              data-testid="mcp-remove"
              disabled={working}
              onClick={() => setView("remove")}
            >
              {st("移除服务")}
            </Button>
            {!defaultAdmission && !server.enabledTools.length && (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                className="cba-settings-secondary h-[30px] px-2.5 text-sm"
                disabled={working}
                onClick={() =>
                  write({ action: "update", id: server.id, deniedTools: [] })
                }
              >
                {st("默认使用可用工具")}
              </Button>
            )}
            {choices.length > 0 && (
              <Button
                type="button"
                variant="primary"
                size="sm"
                className="cba-mcp-primary h-7 rounded-[8px] px-2.5 text-sm font-normal"
                data-testid="mcp-save-tools"
                disabled={working || !changed || clearingLastGrant}
                onClick={() =>
                  write({
                    action: "update",
                    id: server.id,
                    ...(defaultAdmission
                      ? { deniedTools: [...selection] }
                      : { enabledTools: [...selection] }),
                  })
                }
              >
                {st("保存工具")}
              </Button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

export function McpSettingsPane({
  projectId,
  sessionId,
  onWriting,
  onPlugin,
}: {
  projectId?: string;
  sessionId?: string;
  onWriting: (writing: boolean) => void;
  onPlugin?: (id: string, origin: HTMLElement) => void;
}) {
  const t = useI18n();
  const api = window.clew;
  const [snapshot, setSnapshot] = useState<McpSettings>();
  const [pending, setPending] = useState<Pending | undefined>("read");
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState("");
  const [runtime, setRuntime] = useState<{
    sessionId: string;
    revision?: string;
    generation: number;
    status?: McpRuntimeStatus;
    tools?: string[];
  }>();
  const [runtimeRevision, refreshRuntime] = useState(0);
  const [checks, setChecks] = useState<Check[]>([]);
  const [editor, setEditor] = useState<Editor>();
  const [loginAttempt, setLoginAttempt] = useState<LoginAttempt>();
  const activeLogin = useRef<LoginAttempt | undefined>(undefined);
  const oauthFocus = useRef<string | undefined>(undefined);
  const busy = useRef(false);
  const alive = useRef(false);
  const pane = useRef<HTMLDivElement>(null);
  const add = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<{ id?: string } | undefined>(undefined);
  const editorFocus = useRef<string | null>(null);
  const activityFocus = useRef<HTMLElement | null>(null);

  const revision = snapshot?.version;
  useEffect(() => {
    if (!sessionId) return;
    let disposed = false;
    let timer: number | undefined;
    const read = async () => {
      let status: McpRuntimeStatus | undefined;
      let tools: string[] | undefined;
      try {
        status = await api.mcpRuntimeStatus(sessionId);
        tools = (await api.mcpPublishedTools(sessionId)).tools;
      } catch {
        // A detached session has no runtime claim, even if settings loaded.
      }
      if (disposed) return;
      setRuntime({
        sessionId,
        revision,
        generation: runtimeRevision,
        status,
        tools,
      });
      timer = window.setTimeout(() => void read(), 750);
    };
    void read();
    return () => {
      disposed = true;
      clearTimeout(timer);
    };
  }, [api, sessionId, revision, runtimeRevision]);
  const runtimeStatus =
    runtime?.sessionId === sessionId &&
    runtime?.revision === revision &&
    runtime?.generation === runtimeRevision
      ? runtime?.status
      : undefined;

  useLayoutEffect(() => {
    if (pending || !pane.current) return;
    if (editor && editorFocus.current) {
      const selector = editorFocus.current;
      editorFocus.current = null;
      pane.current.querySelector<HTMLElement>(selector)?.focus();
    } else if (!editor && returnFocus.current) {
      const { id } = returnFocus.current;
      returnFocus.current = undefined;
      const source =
        id &&
        pane.current.querySelector<HTMLButtonElement>(
          `[data-testid="mcp-server-${id}"] [data-testid="mcp-details"]`,
        );
      const fallback = add.current?.disabled ? null : add.current;
      (
        source ||
        fallback ||
        pane.current.querySelector<HTMLElement>("h2")
      )?.focus({ preventScroll: true });
    } else if (
      activityFocus.current?.isConnected &&
      (document.activeElement === document.body || !document.activeElement)
    ) {
      activityFocus.current.focus({ preventScroll: true });
    }
    if (oauthFocus.current && document.activeElement === document.body) {
      pane.current
        .querySelector<HTMLElement>(
          `[data-testid="mcp-oauth-status-${oauthFocus.current}"]`,
        )
        ?.focus({ preventScroll: true });
    }
    oauthFocus.current = undefined;
    activityFocus.current = null;
  }, [editor, pending]);

  useEffect(() => {
    alive.current = true;
    let current = true;
    // Reading a settings snapshot never connects to a server.
    void (async () => {
      try {
        const value = await api.mcpSettings(projectId);
        if (current) setSnapshot(value);
      } catch (error) {
        if (current) setProblem(operationError(error, "read"));
      } finally {
        if (current) setPending(undefined);
      }
    })();
    return () => {
      current = false;
      alive.current = false;
    };
  }, [api, projectId]);

  function close() {
    if (busy.current) return;
    setProblem("");
    setNotice("");
    if (editor?.kind === "replace") {
      editorFocus.current = '[data-testid="mcp-replace"]';
      setEditor({ kind: "details", id: editor.id });
    } else {
      setEditor(undefined);
    }
  }

  useEffect(() => {
    if (!editor) return;
    const onEscape = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.isComposing ||
        event.keyCode === 229 ||
        event.defaultPrevented ||
        // The authentication menu owns its first Escape. Unlike a native
        // select, its Radix popup receives that key through a portal.
        pane.current?.querySelector(
          '[data-ui="select-trigger"][data-state="open"]',
        )
      )
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
      close();
    };
    window.addEventListener("keydown", onEscape, true);
    return () => window.removeEventListener("keydown", onEscape, true);
  }, [editor]);

  async function act(operation: Pending, work: () => Promise<void>) {
    if (busy.current) return;
    busy.current = true;
    activityFocus.current =
      document.activeElement instanceof HTMLElement &&
      pane.current?.contains(document.activeElement)
        ? document.activeElement
        : null;
    setPending(operation);
    if (operation !== "read") onWriting(true);
    setProblem("");
    setNotice("");
    try {
      await work();
    } catch (error) {
      if (!alive.current) return;
      if (
        errorHas(error, "confirmation_cancelled") ||
        errorHas(error, "oauth_cancelled")
      ) {
        if (operation === "login") setNotice(st("已取消授权。"));
        return;
      }
      if (errorHas(error, "version_conflict")) {
        // Do not retry any action on a different saved definition.
        setChecks([]);
        setEditor(undefined);
        setSnapshot(undefined);
        try {
          const current = await api.mcpSettings(projectId);
          if (alive.current) {
            setSnapshot(current);
            setNotice(st("共享配置已更改，已重新读取。请核对后再操作。"));
          }
        } catch (readError) {
          if (alive.current) setProblem(operationError(readError, "read"));
        }
      } else {
        setProblem(operationError(error, operation));
      }
    } finally {
      busy.current = false;
      if (operation !== "read") onWriting(false);
      if (alive.current) setPending(undefined);
    }
  }

  function write(edit: McpEdit, onSuccess?: () => void) {
    if (!snapshot) return;
    const version = snapshot.version;
    void act("write", async () => {
      const next = await api.mcpWrite(projectId, version, edit);
      if (!alive.current) return;
      setSnapshot(next);
      setNotice(st("配置已保存。"));
      refreshRuntime((value) => value + 1);
      // An exact CAS acknowledges this edit only. Keep observations if the
      // corresponding saved destination was not replaced or removed.
      setChecks((before) =>
        before
          .filter(
            (entry) =>
              entry.version === version &&
              (entry.id !== edit.id ||
                edit.action === "setEnabled" ||
                (edit.action === "update" && !edit.destination)),
          )
          .map((entry) => ({ ...entry, version: next.version })),
      );
      if (edit.action === "remove") returnFocus.current = {};
      if (edit.action === "add") returnFocus.current = { id: edit.id };
      onSuccess?.();
    });
  }

  function check(id: string) {
    if (!snapshot) return;
    const version = snapshot.version;
    const hasAuthorization = snapshot.servers.some(
      (row) => row.id === id && row.authorization !== undefined,
    );
    void act("check", async () => {
      const report = await api.mcpCheck(projectId, version, id);
      if (!alive.current) return;
      if (hasAuthorization) {
        // The check can invalidate a credential or renew it. Refresh the
        // local projection without a second check or any browser action.
        const local = await api.mcpSettings(projectId).catch(() => undefined);
        if (!alive.current) return;
        if (local && local.version !== version)
          throw new Error("version_conflict");
        if (local) setSnapshot(local);
      }
      setChecks((before) => [
        ...before.filter((entry) => entry.id !== id),
        { id, version, report },
      ]);
    });
  }

  function acceptAuthorization(next: McpSettings, id: string) {
    if (!alive.current) return;
    setSnapshot(next);
    refreshRuntime((value) => value + 1);
    // Credentials can change without a config-version change. Do not keep
    // tool discovery for this service from a prior authorization.
    setChecks((before) =>
      before.filter(
        (entry) => entry.id !== id && entry.version === next.version,
      ),
    );
  }

  function login(id: string) {
    if (!snapshot || busy.current) return;
    const attempt = {
      version: snapshot.version,
      id,
      cancelling: false,
    };
    void act("login", async () => {
      oauthFocus.current = id;
      activeLogin.current = attempt;
      setLoginAttempt(attempt);
      try {
        const next = await api.mcpLogin(undefined, attempt.version, id);
        acceptAuthorization(next, id);
      } finally {
        if (activeLogin.current === attempt) activeLogin.current = undefined;
        if (alive.current) setLoginAttempt(undefined);
      }
    });
  }

  function cancelLogin() {
    const attempt = activeLogin.current;
    if (!attempt || attempt.cancelling) return;
    attempt.cancelling = true;
    setLoginAttempt({ ...attempt });
    // Only the login resolution/its protected snapshot can settle the UI.
    void api
      .mcpCancelLogin(undefined, attempt.version, attempt.id)
      .catch(() => {
        if (!alive.current || activeLogin.current !== attempt) return;
        attempt.cancelling = false;
        setLoginAttempt({ ...attempt });
        setProblem(st("未能取消授权。你可以重试取消。"));
      });
  }

  function logout(id: string) {
    if (!snapshot) return;
    const version = snapshot.version;
    void act("logout", async () => {
      oauthFocus.current = id;
      const next = await api.mcpLogout(projectId, version, id);
      acceptAuthorization(next, id);
      if (
        alive.current &&
        next.servers.some(
          (row) => row.id === id && row.authorization === "signedOut",
        )
      )
        setNotice(st("已移除本机授权。未登出服务网站。"));
    });
  }

  const authorizationActions: AuthorizationActions = {
    attempt: loginAttempt,
    login,
    cancel: cancelLogin,
    logout,
  };
  const reportFor = (id: string) =>
    checks.find(
      (entry) => entry.id === id && entry.version === snapshot?.version,
    )?.report;
  const detailed =
    editor && editor.kind !== "add"
      ? snapshot?.servers.find((server) => server.id === editor.id)
      : undefined;
  const working = !!pending;
  const pluginOwner = (owner?: string) =>
    /^(?:external-)?plugin:(.+)$/.exec(owner ?? "")?.[1];
  const open = (value: Editor) => {
    setProblem("");
    setNotice("");
    returnFocus.current = value.kind === "add" ? {} : { id: value.id };
    editorFocus.current = "[data-mcp-focus]";
    setEditor(value);
  };

  return (
    <div
      className="cba-mcp-pane relative mx-auto grid w-[min(100%,672px)] min-w-0 gap-9 [@media(max-width:680px)]:gap-[23px] [@media(max-width:680px)]:has-[.cba-mcp-back]:pt-[25px]"
      ref={pane}
    >
      {editor && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="cba-mcp-back absolute start-0 top-[-45px] h-7 w-max gap-1.5 rounded-[6px] px-2 py-1 text-sm text-muted hover:text-primary [@media(max-width:680px)]:top-[-11px]"
          data-testid="mcp-back"
          onClick={close}
          disabled={working}
        >
          <ArrowLeft size={15} aria-hidden="true" />
          {" " + st("返回")}
        </Button>
      )}
      <header className="cba-settings-section-head cba-mcp-heading m-0 [&>p]:mt-1.5 [&>p]:mb-0 [&>p]:text-sm [&>p]:leading-[1.5] [&>p]:text-muted">
        <h2
          tabIndex={-1}
          data-mcp-focus={
            detailed && editor?.kind === "details" ? true : undefined
          }
        >
          {editor?.kind === "add"
            ? st("添加 MCP 服务")
            : editor?.kind === "replace"
              ? st("替换连接配置")
              : (detailed?.id ?? st("MCP 服务"))}
        </h2>
        <p>
          {editor?.kind === "add"
            ? st("添加服务后，可测试连接并选择允许的工具。")
            : editor?.kind === "replace"
              ? st("保留同一服务名称，更换传输地址或启动配置。")
              : detailed
                ? st("管理此服务的连接配置与可用工具。")
                : st("连接外部工具和数据源，扩展 Clew 能力。")}
        </p>
        {(snapshot || sessionId) && editor?.kind === "details" && (
          <p
            data-testid="mcp-runtime-status"
            data-state={runtimeStatus?.state}
            role="status"
          >
            {describeRuntime(sessionId, runtimeStatus)}
          </p>
        )}
      </header>
      {!editor && (
        <section
          className="cba-settings-area cba-mcp-list grid min-w-0 gap-[9px]"
          aria-labelledby="cba-mcp-list-heading"
          aria-busy={working || undefined}
        >
          <div className="cba-settings-group-head cba-mcp-list-head flex min-w-0 items-center justify-between gap-2.5 gap-3">
            <h3 id="cba-mcp-list-heading">
              {t("已配置的服务", "Configured servers", "已設定的服務")}
            </h3>
            <Button
              ref={add}
              type="button"
              variant="ghost"
              size="sm"
              className="cba-settings-secondary cba-mcp-add h-[30px] justify-self-end gap-[5px] rounded-[9px] border-transparent px-2.5 text-sm"
              data-testid="mcp-add"
              disabled={working || !snapshot}
              onClick={() => open({ kind: "add" })}
            >
              <Plus size={14} aria-hidden="true" />
              {" " + st("添加服务")}
            </Button>
          </div>
          <div className="cba-settings-card cba-settings-group">
            {!snapshot && pending === "read" && (
              <p
                className="cba-mcp-empty m-0 px-3 py-[13px] text-sm leading-[1.5] text-muted"
                role="status"
              >
                {st("正在读取本机配置…")}
              </p>
            )}
            {!snapshot && pending !== "read" && (
              <p className="cba-mcp-empty m-0 px-3 py-[13px] text-sm leading-[1.5] text-muted">
                {st("未能载入服务列表。")}
              </p>
            )}
            {snapshot?.servers.length === 0 && (
              <p className="cba-mcp-empty m-0 px-3 py-[13px] text-sm leading-[1.5] text-muted">
                {t(
                  "还没有添加 MCP 服务。点击右上角「添加服务」连接外部工具或数据源。",
                  "No MCP servers configured yet. Click Add server to connect external tools or data sources.",
                  "還沒有新增 MCP 服務。點擊右上角「新增服務」以連接外部工具或資料來源。",
                )}
              </p>
            )}
            {snapshot?.servers.map((server) => {
              const report = reportFor(server.id);
              const resources = resourceCapability(report);
              const allowResourceOnly =
                server.allowResources && resources === "advertised";
              const authorization = savedAuthorization(server);
              const attempt =
                loginAttempt?.id === server.id ? loginAttempt : undefined;
              const needsSetup =
                !server.enabled &&
                server.deniedTools === undefined &&
                !server.enabledTools.length &&
                !allowResourceOnly;
              const description = "cba-mcp-status-" + server.id;
              const summaryParts: string[] = [];
              if (server.configurationError)
                summaryParts.push(st("配置异常，请替换连接配置或移除服务"));
              else if (server.enabled) summaryParts.push(st("已启用"));
              else if (needsSetup)
                summaryParts.push(
                  t(
                    "需先检查并选择工具",
                    "Check and select tools to enable",
                    "需先檢查並選擇工具",
                  ),
                );
              else summaryParts.push(st("已停用"));
              if (server.deniedTools !== undefined)
                summaryParts.push(
                  server.deniedTools.length
                    ? st("已排除 ") + server.deniedTools.length + st(" 项工具")
                    : st("默认使用可用工具"),
                );
              else if (server.enabledTools.length)
                summaryParts.push(
                  "" + server.enabledTools.length + st(" 项工具"),
                );
              if (server.allowResources) summaryParts.push(st("已允许资源"));
              if (report && report.status !== "available")
                summaryParts.push(checkLabel(report));
              return (
                <div
                  className="cba-mcp-server flex min-w-0 items-center justify-between gap-2.5 min-h-[53px] px-3 py-[7px] leading-[1.35] [&+div]:border-0 [&+div]:border-t [&+div]:border-solid [&+div]:border-subtle"
                  data-testid={"mcp-server-" + server.id}
                  key={server.id}
                >
                  <div className="cba-mcp-server-copy grid min-w-0 gap-[3px] [overflow-wrap:anywhere] [&_b]:m-0 [&_b]:text-sm [&_b]:font-semibold [&_span:not(.cba-mcp-pill)]:m-0 [&_span:not(.cba-mcp-pill)]:text-xs [&_span:not(.cba-mcp-pill)]:leading-[1.5] [&_span:not(.cba-mcp-pill)]:text-muted">
                    <div className="cba-mcp-server-title flex flex-wrap items-center gap-1.5">
                      <b>{server.id}</b>
                      <span className="cba-mcp-pill rounded-full border border-solid border-subtle bg-surface px-1.5 py-px text-[11px] font-medium text-muted">
                        {transportName(server.transport)}
                      </span>
                      {authorization && (
                        <span
                          className="cba-mcp-pill rounded-full border border-solid border-subtle bg-surface px-1.5 py-px text-[11px] font-medium text-muted"
                          tabIndex={-1}
                          role="status"
                          data-testid={"mcp-oauth-status-" + server.id}
                        >
                          {authorizationLabel(authorization, attempt)}
                        </span>
                      )}
                    </div>
                    <span id={description}>{summaryParts.join(" · ")}</span>
                  </div>
                  <div className="cba-mcp-controls flex shrink-0 items-center gap-2">
                    {pluginOwner(server.owner) ? (
                      <>
                        <span className="cba-mcp-pill rounded-full border border-solid border-subtle bg-surface px-1.5 py-px text-[11px] font-medium text-muted">
                          {st("由插件添加")}
                        </span>
                        {onPlugin && (
                          <Button
                            type="button"
                            variant="secondary"
                            size="sm"
                            className="cba-settings-secondary h-[30px] px-2.5 text-sm"
                            disabled={working}
                            onClick={(event) =>
                              onPlugin(
                                pluginOwner(server.owner)!,
                                event.currentTarget,
                              )
                            }
                          >
                            {st("管理插件")}
                          </Button>
                        )}
                      </>
                    ) : (
                      <>
                        {authorization && (
                          <AuthorizationButton
                            id={server.id}
                            status={authorization}
                            actions={authorizationActions}
                            working={working}
                          />
                        )}
                        {needsSetup ? (
                          <Button
                            type="button"
                            variant="secondary"
                            size="sm"
                            className="cba-settings-secondary cba-mcp-setup-btn h-[26px] px-[9px] text-xs"
                            aria-label={st("配置 ") + server.id}
                            title={st("服务详情")}
                            data-testid="mcp-details"
                            disabled={working}
                            onClick={() =>
                              open({ kind: "details", id: server.id })
                            }
                          >
                            {t("配置", "Configure", "設定")}
                          </Button>
                        ) : (
                          <IconButton
                            type="button"
                            size="sm"
                            className="cba-mcp-icon-button size-7 text-muted hover:text-primary"
                            aria-label={st("配置 ") + server.id}
                            title={st("服务详情")}
                            data-testid="mcp-details"
                            disabled={working}
                            onClick={() =>
                              open({ kind: "details", id: server.id })
                            }
                          >
                            <Settings size={16} aria-hidden="true" />
                          </IconButton>
                        )}
                        <Switch
                          className="cba-settings-switch shrink-0"
                          aria-label={st("启用 ") + server.id}
                          aria-describedby={description}
                          data-testid={"mcp-enabled-" + server.id}
                          checked={server.enabled}
                          disabled={working || needsSetup}
                          title={
                            needsSetup
                              ? t(
                                  "请先点击「配置」检查服务并选择允许的工具",
                                  "Click Configure to check the server and choose allowed tools first",
                                  "請先點擊「設定」檢查服務並選擇允許的工具",
                                )
                              : undefined
                          }
                          onCheckedChange={(enabled) =>
                            write({
                              action: "setEnabled",
                              id: server.id,
                              enabled,
                            })
                          }
                        />
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          {notice && (
            <p className="cba-settings-footnote" role="status">
              {notice}
            </p>
          )}
          {problem && !editor && (
            <div className="cba-settings-error" role="alert">
              <p>{problem}</p>
              {!snapshot && (
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  className="cba-settings-secondary h-[30px] px-2.5 text-sm"
                  disabled={working}
                  onClick={() =>
                    void act("read", async () => {
                      const value = await api.mcpSettings(projectId);
                      if (alive.current) setSnapshot(value);
                    })
                  }
                >
                  {st("重新读取")}
                </Button>
              )}
            </div>
          )}
        </section>
      )}
      {!editor && (snapshot || sessionId) && (
        <section
          className="cba-settings-area"
          aria-label={st("当前会话 MCP 工具")}
        >
          <Disclosure className="cba-settings-advanced cba-mcp-runtime-details grid min-w-0 gap-[9px]">
            <DisclosureTrigger className="w-fit min-h-7 max-w-full p-0 text-sm font-medium text-muted hover:text-primary">
              {t(
                "当前会话运行状态",
                "Current session runtime status",
                "目前工作階段執行狀態",
              )}
              {sessionId &&
              runtime?.sessionId === sessionId &&
              runtime?.revision === revision &&
              runtime?.generation === runtimeRevision &&
              runtime.tools?.length
                ? ` (${runtime.tools.length})`
                : ""}
            </DisclosureTrigger>
            <DisclosureContent
              forceMount
              className="cba-settings-card cba-mcp-runtime-card grid min-w-0 gap-1.5 rounded-[11px] border border-solid border-subtle bg-raised p-4 data-[state=closed]:hidden [.cba-settings-page_&.cba-mcp-runtime-card]:data-[state=closed]:hidden"
            >
              <p
                data-testid="mcp-runtime-status"
                data-state={runtimeStatus?.state}
                role="status"
              >
                {describeRuntime(sessionId, runtimeStatus)}
              </p>
              {sessionId && (
                <>
                  {runtime?.sessionId !== sessionId ||
                  runtime?.revision !== revision ||
                  runtime?.generation !== runtimeRevision ||
                  runtime.tools === undefined ? (
                    <p role="status">
                      {t(
                        "运行时目录暂不可用。",
                        "Runtime catalog is unavailable.",
                        "執行時目錄暫不可用。",
                      )}
                    </p>
                  ) : runtime.tools.length ? (
                    <ul className="cba-mcp-runtime-tools mt-0.5 mb-0 flex list-none flex-wrap gap-1.5 p-0 [&_code]:rounded-[5px] [&_code]:border [&_code]:border-solid [&_code]:border-subtle [&_code]:bg-surface [&_code]:px-1.5 [&_code]:py-0.5 [&_code]:text-xs">
                      {runtime.tools.map((name) => (
                        <li key={name}>
                          <code>{name}</code>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p>{st("当前会话尚未发布 MCP 工具。")}</p>
                  )}
                </>
              )}
            </DisclosureContent>
          </Disclosure>
        </section>
      )}
      {editor?.kind === "add" && (
        <div data-testid="mcp-editor">
          <DestinationForm
            pending={working}
            problem={problem}
            save={(edit) => write(edit, () => setEditor(undefined))}
          />
        </div>
      )}
      {editor?.kind === "replace" && detailed && (
        <div data-testid="mcp-editor">
          <DestinationForm
            server={detailed}
            pending={working}
            problem={problem}
            save={(edit) =>
              write(edit, () => {
                editorFocus.current = "[data-mcp-focus]";
                setEditor({ kind: "details", id: detailed.id });
              })
            }
          />
        </div>
      )}
      {editor?.kind === "details" && detailed && (
        <div data-testid="mcp-editor">
          <ServerDetails
            key={detailed.id}
            server={detailed}
            report={reportFor(detailed.id)}
            pending={pending}
            working={working}
            problem={problem}
            notice={notice}
            authorizationActions={authorizationActions}
            projectId={projectId}
            replace={() => open({ kind: "replace", id: detailed.id })}
            check={() => check(detailed.id)}
            allowResources={(allowed) =>
              write({
                action: "update",
                id: detailed.id,
                allowResources: allowed,
              })
            }
            write={(edit) => write(edit, () => setEditor(undefined))}
          />
        </div>
      )}
    </div>
  );
}
