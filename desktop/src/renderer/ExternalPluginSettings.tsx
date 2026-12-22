import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { PluginStatusBadge as Badge } from "./PluginStatusBadge";
import { settingsText as st } from "./settings-locales";

import type {
  ExternalSourceKind as SourceKind,
  ExternalPackage as PackageInfo,
  ExternalInstallPreview as InstallPreview,
  PluginImportPreview as ImportPreview,
  PluginPortableDetail,
  PluginPortablePrerequisite,
} from "../shared";

export function ExternalPane({
  title,
  intro,
  back,
  pending,
  children,
}: {
  title: string;
  intro?: string;
  back: () => void;
  pending: boolean;
  children: React.ReactNode;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => heading.current?.focus({ preventScroll: true }), []);
  return (
    <div className="clew-plugin-detail clew-plugin-external-pane">
      <div className="clew-plugin-detail-top">
        <button
          type="button"
          className="clew-plugin-back"
          disabled={pending}
          onClick={back}
        >
          <span aria-hidden="true">←</span> {st("返回插件")}
        </button>
      </div>
      <header className="cba-settings-heading">
        <h2 tabIndex={-1} ref={heading}>
          {title}
        </h2>
        {intro && <p>{intro}</p>}
      </header>
      {children}
    </div>
  );
}

function Labeled({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <div className="clew-plugin-external-fact">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

const authLabel = (auth: string) =>
  ({
    discover_at_connection: "连接时检查认证",
    not_applicable: "不适用",
    oauth: "OAuth 授权",
    bearer: "需要令牌",
    unsupported: "不支持",
  })[auth] ?? "由服务决定";

const blockedLabel = (reason: string) =>
  ({
    localCommand: "此启动声明不受支持",
    environment: "环境变量声明不受支持",
    legacyTransport: "不支持旧版 SSE",
    insecureEndpoint: "仅支持 HTTPS 端点",
    customHeaders: "不加载包内自定义请求头",
  })[reason] ?? "不会启用";

const changeReason = (reason: string) =>
  ({
    plugin_cleanup_pending: "请先完成本机插件清理。",
    plugin_id_conflict: "插件标识与本机已有设置冲突。",
    plugin_mcp_owner_conflict: "本机的同名 MCP 服务不会被覆盖。",
    plugin_source_conflict: "本机插件与导入的来源或锁定版本冲突。",
  })[reason] ?? "";

export function PackageFacts({ item }: { item: PackageInfo }) {
  const source = item.source;
  const location = source?.kind === "github" ? source.repository : source?.path;
  const lock = source?.kind === "github" ? source.commit : item.digest;
  const folder =
    source?.kind === "local" && location
      ? location.split(/[\\/]/).filter(Boolean).at(-1)
      : undefined;
  return (
    <>
      {source && (
        <section
          className="cba-settings-area"
          aria-label={st("来源与锁定版本")}
        >
          <h3>{st("来源与锁定版本")}</h3>
          <dl className="cba-settings-card clew-plugin-external-facts">
            <Labeled label={st("来源")}>
              <strong>
                {st(source.kind === "github" ? "GitHub 仓库" : "本地目录")}
              </strong>
              {folder && location ? (
                <details data-testid="external-local-source">
                  <summary>
                    <code>{folder}</code>
                  </summary>
                  <code className="clew-plugin-full-origin">{location}</code>
                </details>
              ) : (
                location && <code>{location}</code>
              )}
              {source.kind === "github" && source.reference && (
                <code>{source.reference}</code>
              )}
              {source.kind === "github" && source.subdirectory && (
                <code>{source.subdirectory}</code>
              )}
            </Labeled>
            <Labeled
              label={st(source.kind === "github" ? "锁定提交" : "内容摘要")}
            >
              {lock && (
                <details data-testid="external-source-lock">
                  <summary>
                    <code>
                      {lock.slice(0, 16)}…{lock.slice(-8)}
                    </code>
                  </summary>
                  <code className="clew-plugin-full-origin">{lock}</code>
                </details>
              )}
            </Labeled>
            {item.version && (
              <Labeled label={st("插件版本")}>{item.version}</Labeled>
            )}
          </dl>
        </section>
      )}
      {item.packageReady !== false && (
        <section className="cba-settings-area" aria-label={st("声明能力")}>
          <h3>{st("声明能力")}</h3>
          <div className="cba-settings-card cba-settings-group">
            {item.services.map((service) => (
              <div key={service.id} className="cba-settings-row">
                <div className="cba-settings-row-copy">
                  <div className="cba-settings-row-title">{service.id}</div>
                  <p className="cba-settings-row-description clew-plugin-endpoint">
                    {service.transport === "streamable_http"
                      ? "Streamable HTTP"
                      : service.transport}
                    {service.endpoint && (
                      <>
                        {" "}
                        · <code>{service.endpoint}</code>
                      </>
                    )}
                    {Object.entries(service.envLiterals ?? {}).map(
                      ([key, value]) => (
                        <span key={key}>
                          {" "}
                          ·{" "}
                          <code>
                            {key}={value}
                          </code>
                        </span>
                      ),
                    )}
                  </p>
                </div>
                <Badge
                  warning={!!service.blockedReason}
                  text={st(
                    !service.blockedReason
                      ? authLabel(service.auth)
                      : blockedLabel(service.blockedReason),
                  )}
                />
              </div>
            ))}
            {item.skills.map((skill) => (
              <div key={skill.name} className="cba-settings-row">
                <div className="cba-settings-row-copy">
                  <div className="cba-settings-row-title">{skill.name}</div>
                  {skill.description && (
                    <p className="cba-settings-row-description">
                      {skill.description}
                    </p>
                  )}
                </div>
                <Badge text={st("外部技能")} />
              </div>
            ))}
            {!item.skills.length && !item.services.length && (
              <p className="cba-settings-row-description clew-plugin-external-empty">
                {st("未声明 MCP 服务或技能。")}
              </p>
            )}
          </div>
        </section>
      )}
    </>
  );
}

type LocalFeedback = { completion?: string };

function OperationFeedback({ completion }: LocalFeedback) {
  return completion ? (
    <p className="cba-settings-footnote" role="status">
      {completion}
    </p>
  ) : null;
}

export function InstallExternal({
  updating,
  preview,
  pending,
  back,
  inspect,
  choose,
  apply,
  ...feedback
}: LocalFeedback & {
  preview?: InstallPreview;
  updating?: PackageInfo;
  pending: boolean;
  back: () => void;
  inspect: (kind: SourceKind, url?: string) => void;
  choose: (entry: string) => void;
  apply: () => void;
}) {
  const [kind, setKind] = useState<SourceKind>("github");
  const [value, setValue] = useState("");
  const [selected, setSelected] = useState<string>();
  const [operation, setOperation] = useState<"inspect" | "choose" | "apply">();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!pending && (kind === "local" || value.trim())) {
      setOperation("inspect");
      inspect(kind, value.trim());
    }
  };
  return (
    <ExternalPane
      title={st(updating ? "更新外部插件" : "安装外部插件")}
      intro={st(
        updating
          ? "跟踪版本的内容有变化，版本未必更高。更新后请重新检查服务连接和工具授权。"
          : "先核对来源和声明的能力。预览不会安装插件或启用任何工具。",
      )}
      back={back}
      pending={pending}
    >
      {preview?.kind === "package" ? (
        <>
          <section
            className="cba-settings-area"
            data-testid="external-install-preview"
          >
            <div className="clew-plugin-external-head">
              <div className="cba-settings-row-copy">
                <div className="cba-settings-row-title">
                  {preview.package.name}
                </div>
                {preview.package.description && (
                  <p className="cba-settings-row-description">
                    {preview.package.description}
                  </p>
                )}
              </div>
              <Badge text={st("待确认")} warning />
            </div>
          </section>
          {updating?.source?.kind === "github" && (
            <p className="cba-settings-footnote">
              {st("当前锁定提交")} <code>{updating.source.commit}</code>{" "}
              {updating.version}
            </p>
          )}
          <PackageFacts item={preview.package} />
          <p className="cba-settings-footnote">
            {st("安装时不会运行插件脚本。安装后须另行确认允许的 MCP 工具。")}
          </p>
          <div className="clew-plugin-actions">
            <button
              type="button"
              className="cba-settings-primary"
              disabled={pending}
              aria-busy={pending && operation === "apply"}
              onClick={() => {
                setOperation("apply");
                apply();
              }}
            >
              {st(
                pending && operation === "apply"
                  ? "正在安装…"
                  : updating
                    ? "确认并更新"
                    : "确认并安装",
              )}
            </button>
          </div>
        </>
      ) : preview?.kind === "registry" ? (
        <section
          className="cba-settings-area"
          data-testid="external-registry-entries"
        >
          <h3>{st("索引中的插件")}</h3>
          {preview.entries.length ? (
            <div className="cba-settings-card cba-settings-group">
              {preview.entries.map((entry) => (
                <label key={entry.id} className="cba-settings-row">
                  <span className="cba-settings-row-copy">
                    <strong>{entry.name}</strong>
                  </span>
                  <input
                    type="radio"
                    name="external-registry-entry"
                    disabled={pending}
                    checked={selected === entry.id}
                    onChange={() => setSelected(entry.id)}
                  />
                </label>
              ))}
            </div>
          ) : (
            <p className="cba-settings-footnote">{st("索引中没有插件。")}</p>
          )}
          <div className="clew-plugin-actions">
            <button
              type="button"
              className="cba-settings-primary"
              disabled={pending || !selected}
              aria-busy={pending && operation === "choose"}
              onClick={() => {
                if (selected) {
                  setOperation("choose");
                  choose(selected);
                }
              }}
            >
              {st(
                pending && operation === "choose"
                  ? "正在读取…"
                  : "预览所选插件",
              )}
            </button>
          </div>
        </section>
      ) : (
        <form
          onSubmit={submit}
          className="cba-settings-area clew-plugin-external-input"
        >
          <h3>{st("选择来源")}</h3>
          <div className="clew-plugin-filters" aria-label={st("选择来源")}>
            {(
              [
                ["github", "GitHub 仓库"],
                ["registry", "GitHub 索引"],
                ["local", "本地目录"],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                aria-pressed={kind === id}
                disabled={pending}
                onClick={() => {
                  setKind(id);
                  setValue("");
                }}
              >
                {st(label)}
              </button>
            ))}
          </div>
          {kind === "local" ? (
            <p className="cba-settings-footnote">
              {st(
                "请选择包含 plugin.json 的目录。安装时复制受支持的插件内容。",
              )}
            </p>
          ) : (
            <label className="clew-plugin-external-url">
              <span>
                {st(kind === "github" ? "GitHub 仓库 URL" : "GitHub 索引 URL")}
              </span>
              <input
                type="url"
                required
                maxLength={2048}
                value={value}
                disabled={pending}
                onChange={(event) => setValue(event.target.value)}
                placeholder={
                  kind === "github"
                    ? "https://github.com/owner/repository"
                    : "https://raw.githubusercontent.com/owner/repository/ref/index.json"
                }
              />
            </label>
          )}
          <div className="clew-plugin-actions">
            <button
              type="submit"
              className="cba-settings-primary"
              disabled={pending || (kind !== "local" && !value.trim())}
              aria-busy={pending}
            >
              {st(
                pending
                  ? "正在读取…"
                  : kind === "local"
                    ? "选择目录并预览"
                    : "读取并预览",
              )}
            </button>
          </div>
        </form>
      )}
      <OperationFeedback {...feedback} />
    </ExternalPane>
  );
}

const detailLabels: Record<PluginPortableDetail["field"], string> = {
  enabled: "插件启用状态",
  drive: "Drive 服务",
  gmail: "Gmail 服务",
  drive_write: "Drive 写入",
  gmail_write: "Gmail 写入",
  readonly: "只读模式",
  toolsets: "工具集",
  wanted_tools: "文件中的工具白名单",
  local_tools: "本机生效的工具白名单",
  wanted_denied_tools: "文件中的工具排除项",
  local_denied_tools: "本机生效的工具排除项",
  builtin_tools: "内置工具白名单",
};
const prerequisiteLabels: Record<PluginPortablePrerequisite, string> = {
  package_required: "此设备需恢复锁定的插件包。",
  local_tool_confirmation: "需在本机发现并确认允许的工具。",
  workspace_check_required: "需在本机重新检测 Google Workspace 授权。",
  drive_write_scope_required: "本机缺少 Drive 写入授权。",
  gmail_write_scope_required: "本机缺少 Gmail 写入授权。",
  credentials_required: "需在本机设置凭证。",
  oauth_required: "需在本机完成 OAuth 授权。",
};
function DetailValue({ value }: { value: PluginPortableDetail["before"] }) {
  if (value === null) return <>{st("无记录")}</>;
  if (typeof value === "boolean") return <>{st(value ? "开启" : "关闭")}</>;
  if (!value.length) return <>{st("无")}</>;
  return <code>{value.join(", ")}</code>;
}
function PortableChanges({ details }: { details: PluginPortableDetail[] }) {
  return (
    <dl className="clew-plugin-portable-diff">
      {details.map((detail) => (
        <div key={detail.field + ":" + (detail.serverId ?? "")}>
          <dt>
            {st(detailLabels[detail.field])}
            {detail.serverId && (
              <>
                {" "}
                · <code>{detail.serverId}</code>
              </>
            )}
          </dt>
          <dd>
            <small>{st("当前设置")} </small>
            <DetailValue value={detail.before} />
            <span aria-hidden="true"> → </span>
            <small>{st("导入后")} </small>
            <DetailValue value={detail.after} />
          </dd>
        </div>
      ))}
    </dl>
  );
}

export function TransferPlugins({
  mode,
  preview,
  pending,
  back,
  choose,
  apply,
  save,
  ...feedback
}: LocalFeedback & {
  mode: "import" | "export";
  preview?: ImportPreview;
  pending: boolean;
  back: () => void;
  choose: () => void;
  apply: () => void;
  save: () => void;
}) {
  const [operation, setOperation] = useState<"choose" | "apply" | "save">();
  const copy = {
    add: "新增",
    update: "更新",
    skip: "跳过",
    conflict: "冲突",
  } as const;
  return (
    <ExternalPane
      title={st(mode === "import" ? "导入插件配置" : "导出插件配置")}
      intro={st("配置文件不含密钥、令牌、本机路径或登录记录。")}
      pending={pending}
      back={back}
    >
      {mode === "export" ? (
        <section
          className="cba-settings-area"
          data-testid="external-export-state"
        >
          <h3>{st("导出内容")}</h3>
          <div className="cba-settings-card clew-plugin-external-facts">
            <p className="cba-settings-row-description">
              {st("保存插件及其来源、版本、开启状态、选项和已允许的工具。")}
            </p>
          </div>
          <div className="clew-plugin-actions">
            <button
              className="cba-settings-primary"
              type="button"
              disabled={pending}
              aria-busy={pending && operation === "save"}
              onClick={() => {
                setOperation("save");
                save();
              }}
            >
              {st(
                pending && operation === "save"
                  ? "正在保存…"
                  : "保存 JSON 文件",
              )}
            </button>
          </div>
        </section>
      ) : preview ? (
        <section
          className="cba-settings-area"
          data-testid="external-import-preview"
        >
          <h3>{st("将更改的设置")}</h3>
          <p className="cba-settings-footnote">
            {st(
              "不会覆盖手动配置的 MCP 服务。工具能否使用仍取决于本机授权和凭证。",
            )}
          </p>
          <div className="cba-settings-card cba-settings-group">
            {preview.changes.map((row) => (
              <div className="cba-settings-row" key={row.id}>
                <div className="cba-settings-row-copy">
                  <strong>{row.id}</strong>
                  {row.desired?.source && (
                    <p className="cba-settings-row-description">
                      {row.desired.source.kind === "github"
                        ? row.desired.source.repository
                        : st("本地目录")}
                      {row.desired.source.kind === "github" &&
                        row.desired.source.reference && (
                          <>
                            {" · "}
                            <code>{row.desired.source.reference}</code>
                          </>
                        )}
                      {row.desired.source.kind === "github" &&
                        row.desired.source.subdirectory && (
                          <>
                            {" · "}
                            <code>{row.desired.source.subdirectory}</code>
                          </>
                        )}
                      {" · "}
                      <code
                        title={
                          row.desired.source.kind === "github"
                            ? row.desired.source.commit
                            : row.desired.source.digest
                        }
                      >
                        {(row.desired.source.kind === "github"
                          ? row.desired.source.commit
                          : row.desired.source.digest
                        ).slice(0, 12)}
                      </code>
                    </p>
                  )}
                  {row.reason && changeReason(row.reason) && (
                    <p className="cba-settings-row-description">
                      {st(changeReason(row.reason))}
                    </p>
                  )}
                  {row.details.length > 0 && (
                    <PortableChanges details={row.details} />
                  )}
                  {!!row.prerequisites.length && (
                    <ul className="cba-settings-row-description">
                      {row.prerequisites.map((item) => (
                        <li key={item}>{st(prerequisiteLabels[item])}</li>
                      ))}
                    </ul>
                  )}
                </div>
                <Badge
                  text={st(copy[row.kind])}
                  positive={row.kind === "add"}
                  warning={row.kind === "conflict"}
                />
              </div>
            ))}
            {!preview.changes.length && (
              <p className="cba-settings-row-description clew-plugin-external-empty">
                {st("没有需要应用的更改。")}
              </p>
            )}
          </div>
          <div className="clew-plugin-actions">
            <button
              className="cba-settings-secondary"
              type="button"
              disabled={pending}
              aria-busy={pending && operation === "choose"}
              onClick={() => {
                setOperation("choose");
                choose();
              }}
            >
              {st(
                pending && operation === "choose"
                  ? "正在读取…"
                  : "选择其他 JSON 文件",
              )}
            </button>
            <button
              className="cba-settings-primary"
              type="button"
              disabled={
                pending ||
                !!feedback.completion ||
                !preview.changes.some(
                  (row) => row.kind === "add" || row.kind === "update",
                )
              }
              aria-busy={pending && operation === "apply"}
              onClick={() => {
                setOperation("apply");
                apply();
              }}
            >
              {st(
                pending && operation === "apply" ? "正在应用…" : "确认并应用",
              )}
            </button>
          </div>
        </section>
      ) : (
        <section className="cba-settings-area">
          <div className="cba-settings-card cba-settings-row">
            <p className="cba-settings-row-description">
              {st("读取文件后先核对差异，不会立即更改本机设置。")}
            </p>
            <button
              className="cba-settings-secondary"
              type="button"
              disabled={pending}
              aria-busy={pending && operation === "choose"}
              onClick={() => {
                setOperation("choose");
                choose();
              }}
            >
              {st(
                pending && operation === "choose"
                  ? "正在读取…"
                  : "选择 JSON 文件",
              )}
            </button>
          </div>
        </section>
      )}
      <OperationFeedback {...feedback} />
    </ExternalPane>
  );
}
