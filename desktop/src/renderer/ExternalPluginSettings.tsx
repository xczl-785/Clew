import {
  Button,
  Input,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
  SegmentedControl,
} from "./ui";
import { ArrowLeft, Circle, CircleDot } from "lucide-react";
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
    <div className="clew-plugin-detail clew-plugin-external-pane grid min-w-0 gap-4 [&_.clew-plugin-actions]:mt-3 [&_.cba-settings-area>h3]:m-0 [&_.cba-settings-area>h3]:mb-[7px]">
      <div className="clew-plugin-detail-top flex items-center justify-between gap-2">
        <Button
          type="button"
          variant="ghost"
          className="clew-plugin-back h-auto justify-start gap-1.5 px-0 py-[5px] font-normal hover:bg-transparent hover:underline"
          disabled={pending}
          onClick={back}
        >
          <ArrowLeft size={16} aria-hidden="true" /> {st("返回插件")}
        </Button>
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
    <div className="clew-plugin-external-fact grid min-w-0 grid-cols-[minmax(92px,24%)_minmax(0,1fr)] gap-2 [&>dt]:text-muted [&>dd]:m-0 [&>dd]:grid [&>dd]:wrap-anywhere [&>dd]:select-text [&+.clew-plugin-external-fact]:border-t [&+.clew-plugin-external-fact]:border-subtle [&+.clew-plugin-external-fact]:pt-2">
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
    customHeaders: "请求头含认证信息，请通过密钥库授权",
    invalidDeclaration: "服务声明无效，其他服务仍可用",
  })[reason] ?? "不会启用";

const changeReason = (reason: string) =>
  ({
    plugin_cleanup_pending: "请先完成本机插件清理。",
    plugin_id_conflict: "插件标识与本机已有设置冲突。",
    plugin_mcp_owner_conflict: "本机的同名 MCP 服务不会被覆盖。",
    plugin_source_conflict: "本机插件与导入的来源冲突。",
    needs_review_update:
      "已保留本机版本。可检查导入版本后确认替换，或保留现状。",
    invalid_plugin_entry: "此条配置无效，已跳过，其他条目可继续导入。",
    invalid_external_plugin_source: "此条来源无效，已跳过。",
    plugin_state_contains_credentials: "此条配置包含疑似凭据，已拒绝导入。",
    duplicate_plugin_id: "重复的插件标识，已跳过。",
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
          <dl className="cba-settings-card clew-plugin-external-facts m-0 grid gap-2 px-3 py-3 [&>p]:wrap-anywhere">
            <Labeled label={st("来源")}>
              <strong>
                {st(source.kind === "github" ? "GitHub 仓库" : "本地目录")}
              </strong>
              {folder && location ? (
                <Disclosure
                  data-testid="external-local-source"
                  className="min-w-0"
                >
                  <DisclosureTrigger className="inline-flex h-auto min-h-0 w-fit max-w-full justify-start gap-1 px-0 py-0 text-start font-normal [&_code]:wrap-anywhere">
                    <code>{folder}</code>
                  </DisclosureTrigger>
                  <DisclosureContent className="p-0">
                    <code className="clew-plugin-full-origin mt-1 block wrap-anywhere text-muted">
                      {location}
                    </code>
                  </DisclosureContent>
                </Disclosure>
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
                <Disclosure
                  data-testid="external-source-lock"
                  className="min-w-0"
                >
                  <DisclosureTrigger className="inline-flex h-auto min-h-0 w-fit max-w-full justify-start gap-1 px-0 py-0 text-start font-normal [&_code]:wrap-anywhere">
                    <code>
                      {lock.slice(0, 16)}…{lock.slice(-8)}
                    </code>
                  </DisclosureTrigger>
                  <DisclosureContent className="p-0">
                    <code className="clew-plugin-full-origin mt-1 block wrap-anywhere text-muted">
                      {lock}
                    </code>
                  </DisclosureContent>
                </Disclosure>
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
                  <p className="cba-settings-row-description clew-plugin-endpoint wrap-anywhere">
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
              <p className="cba-settings-row-description clew-plugin-external-empty m-3">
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
  repair,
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
  repair: boolean;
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
      title={st(
        repair ? "修复插件包" : updating ? "更新外部插件" : "安装外部插件",
      )}
      intro={st(
        repair
          ? "内容与已登记的版本一致。请核对来源，原有设置将保留。"
          : updating
            ? "将替换同名插件，版本未必更高。更新后请重新检查服务连接和工具授权。"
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
            <div className="clew-plugin-external-head flex flex-wrap items-center justify-between gap-2">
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
            {st(
              "安装时不会运行插件脚本。首次安装默认启用可用的 HTTP 工具，本地服务需另行确认启动。",
            )}
          </p>
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              type="button"
              variant="primary"
              className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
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
                  : repair
                    ? "确认并修复"
                    : updating
                      ? "确认并更新"
                      : "确认并安装",
              )}
            </Button>
          </div>
        </>
      ) : preview?.kind === "registry" ? (
        <section
          className="cba-settings-area"
          data-testid="external-registry-entries"
        >
          <h3>{st("索引中的插件")}</h3>
          {preview.diagnostics?.map((message) => (
            <p key={message} role="status" className="cba-settings-footnote">
              {message}
            </p>
          ))}
          {preview.entries.length ? (
            <SegmentedControl
              className="cba-settings-card cba-settings-group grid w-full gap-0 bg-raised p-0"
              aria-label={st("索引中的插件")}
              aria-orientation="vertical"
              value={selected ?? ""}
              disabled={pending}
              onValueChange={setSelected}
              options={preview.entries.map((entry) => ({
                value: entry.id,
                label: (
                  <>
                    <strong className="min-w-0 wrap-anywhere">
                      {entry.name}
                    </strong>
                    {selected === entry.id ? (
                      <CircleDot aria-hidden="true" size={16} />
                    ) : (
                      <Circle aria-hidden="true" size={16} />
                    )}
                  </>
                ),
                className:
                  "h-auto min-h-12 w-full justify-between rounded-none border-0 border-b border-subtle px-4 py-2 text-start whitespace-normal last:border-b-0 aria-checked:bg-active aria-checked:text-primary",
              }))}
            />
          ) : (
            <p className="cba-settings-footnote">{st("索引中没有插件。")}</p>
          )}
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              type="button"
              variant="primary"
              className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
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
            </Button>
          </div>
        </section>
      ) : (
        <form
          onSubmit={submit}
          className="cba-settings-area clew-plugin-external-input grid gap-2"
        >
          <h3>{st("选择来源")}</h3>
          <div
            className="clew-plugin-filters flex w-fit max-w-full flex-wrap items-center gap-[3px] rounded-[10px] border border-subtle bg-surface p-0.5"
            aria-label={st("选择来源")}
          >
            {(
              [
                ["github", "GitHub 仓库"],
                ["registry", "GitHub 索引"],
                ["local", "本地目录"],
              ] as const
            ).map(([id, label]) => (
              <Button
                key={id}
                type="button"
                variant="ghost"
                className="h-auto rounded-control border-0 px-3 py-1.5 text-muted aria-pressed:bg-raised aria-pressed:text-primary"
                aria-pressed={kind === id}
                disabled={pending}
                onClick={() => {
                  setKind(id);
                  setValue("");
                }}
              >
                {st(label)}
              </Button>
            ))}
          </div>
          {kind === "local" ? (
            <p className="cba-settings-footnote">
              {st(
                "请选择包含 plugin.json 的目录。安装时复制受支持的插件内容。",
              )}
            </p>
          ) : (
            <label className="clew-plugin-external-url grid gap-2">
              <span>
                {st(kind === "github" ? "GitHub 仓库 URL" : "GitHub 索引 URL")}
              </span>
              <Input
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
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              type="submit"
              variant="primary"
              className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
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
            </Button>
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
  workspace_check_required: "请在此设备上连接 Google Workspace。",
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
    <dl className="clew-plugin-portable-diff m-0 mt-1 grid min-w-0 gap-1 wrap-anywhere [&_small]:text-muted [&_dt]:m-0 [&_dd]:m-0">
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
  reviewUpdate,
  ...feedback
}: LocalFeedback & {
  mode: "import" | "export";
  preview?: ImportPreview;
  pending: boolean;
  back: () => void;
  choose: () => void;
  apply: () => void;
  save: () => void;
  reviewUpdate?: (row: ImportPreview["changes"][number]) => void;
}) {
  const [operation, setOperation] = useState<"choose" | "apply" | "save">();
  const copy = {
    add: "新增",
    update: "更新",
    skip: "跳过",
    conflict: "冲突",
    needs_review_update: "待确认更新",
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
          <div className="cba-settings-card clew-plugin-external-facts m-0 grid gap-2 px-3 py-3 [&>p]:wrap-anywhere">
            <p className="cba-settings-row-description">
              {st("保存插件及其来源、版本、开启状态、选项和已允许的工具。")}
            </p>
          </div>
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              variant="primary"
              className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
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
            </Button>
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
                  {row.kind === "needs_review_update" && (
                    <div className="clew-plugin-actions flex flex-wrap gap-2">
                      <Button
                        disabled={pending}
                        onClick={() => reviewUpdate?.(row)}
                      >
                        {st("检查并确认更新")}
                      </Button>
                      <span className="cba-settings-row-description">
                        {st("不更新则保留现状")}
                      </span>
                    </div>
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
                  warning={
                    row.kind === "conflict" ||
                    row.kind === "needs_review_update"
                  }
                />
              </div>
            ))}
            {!preview.changes.length && (
              <p className="cba-settings-row-description clew-plugin-external-empty m-3">
                {st("没有需要应用的更改。")}
              </p>
            )}
          </div>
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              variant="secondary"
              className="cba-settings-secondary aria-busy:cursor-progress"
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
            </Button>
            <Button
              variant="primary"
              className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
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
            </Button>
          </div>
        </section>
      ) : (
        <section className="cba-settings-area">
          <div className="cba-settings-card cba-settings-row">
            <p className="cba-settings-row-description">
              {st("读取文件后先核对差异，不会立即更改本机设置。")}
            </p>
            <Button
              variant="secondary"
              className="cba-settings-secondary aria-busy:cursor-progress"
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
            </Button>
          </div>
        </section>
      )}
      <OperationFeedback {...feedback} />
    </ExternalPane>
  );
}
