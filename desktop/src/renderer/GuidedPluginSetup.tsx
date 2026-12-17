import { useState, type ReactNode } from "react";
import type { GuidedCliSetup, PluginSettings } from "../shared";
import { PluginStatusBadge } from "./PluginStatusBadge";
import { CopyText } from "./rich";
import { settingsText as st } from "./settings-locales";

type Badge = [text: string, tone?: "positive" | "warning"];
const states: Record<GuidedCliSetup["state"], [Badge, Badge, Badge]> = {
  notChecked: [["尚未检测"], ["待检测"], ["未连接"]],
  cliMissing: [["未找到 CLI", "warning"], ["待授权"], ["未连接"]],
  needsAuthorization: [
    ["已安装", "positive"],
    ["待授权", "warning"],
    ["未连接"],
  ],
  scopeInsufficient: [
    ["已安装", "positive"],
    ["读取权限不足", "warning"],
    ["未连接"],
  ],
  ready: [
    ["已安装", "positive"],
    ["已授权", "positive"],
    ["本机检查通过", "positive"],
  ],
  unavailable: [["待确认"], ["待确认"], ["检测未通过", "warning"]],
};

function OfficialGuide({
  url,
  children,
}: {
  url: string;
  children: ReactNode;
}) {
  const [error, setError] = useState(false);
  return (
    <>
      <button
        className="clew-plugin-guide-link"
        type="button"
        title={url}
        onClick={() => {
          setError(false);
          void window.clew.openWebLink(url).catch(() => setError(true));
        }}
      >
        {children}
      </button>
      {error && (
        <span className="clew-plugin-guide-copy">
          <span role="status">{st("无法打开文档。")}</span>
          <CopyText text={url} label={st("复制文档地址")} compact />
        </span>
      )}
    </>
  );
}

export function GuidedPluginSetup({
  plugin,
  setup,
  projectId,
  pending,
  checking,
  onCheck,
}: {
  plugin: PluginSettings["items"][number];
  setup: GuidedCliSetup;
  projectId?: string;
  pending: boolean;
  checking: boolean;
  onCheck: () => void;
}) {
  const inactive = !plugin.installed || !plugin.enabled;
  const canCheck = projectId && !inactive && !pending;
  const [cli, auth, connection] = states[setup.state];
  const writeStates = Object.values(setup.writeState);
  const readsReady = setup.state === "ready" && plugin.mcpStatus === "ready";
  const needsWriteScope =
    readsReady && writeStates.includes("scopeInsufficient");
  const needsWriteCheck = readsReady && writeStates.includes("recheck");
  const writeIncomplete = needsWriteScope || needsWriteCheck;
  const authChanged = setup.diagnostic === "guided_auth_changed";
  const authState: Badge = authChanged
    ? ["本机授权已变化", "warning"]
    : writeIncomplete
      ? ["读取已授权", "positive"]
      : auth;
  const nextAction = !plugin.installed
    ? "安装插件后，可在这里检测。"
    : !plugin.enabled
      ? "启用插件后，可在这里检测。"
      : !projectId
        ? "打开一个项目后可检测。"
        : authChanged
          ? "本机 CLI 授权发生变化。确认当前账号后重新检测。"
          : setup.state === "cliMissing"
            ? "先完成第一步，再回来检测。"
            : setup.state === "needsAuthorization" ||
                setup.state === "scopeInsufficient"
              ? "完成第二步的本机授权后，再回来检测。"
              : setup.state === "unavailable"
                ? "未能完成本机检查。确认原生 CLI 能在终端运行，再回来检测。"
                : setup.state === "ready" && plugin.mcpStatus === "ready"
                  ? "已核对本机授权。检测不会读取文件或邮件。"
                  : "仅检查本机 CLI 和所选服务的授权。不会安装 CLI 或代你登录。";
  const checkState: Badge = checking
    ? ["检测中…"]
    : inactive
      ? [plugin.installed ? "已停用" : "未连接"]
      : setup.state === "ready" && plugin.mcpStatus !== "ready"
        ? plugin.mcpStatus === "error"
          ? ["检测未通过", "warning"]
          : ["未连接"]
        : writeIncomplete
          ? ["读取检查通过", "positive"]
          : connection;
  const steps = [
    {
      title: "安装本机 CLI",
      state: cli,
      body: (
        <>
          <p className="cba-settings-row-description">
            {st("按系统选择 Google 官方原生安装方式：")}{" "}
            <code>{setup.cli}</code>
          </p>
          <OfficialGuide url={setup.installUrl}>
            {st("查看官方安装指南")}
          </OfficialGuide>
        </>
      ),
    },
    {
      title: "完成本机授权",
      state: authState,
      body: (
        <>
          <p className="cba-settings-row-description">
            {st(
              "使用自己的 Google Cloud 项目和账号，为所选服务完成本机授权。CLI 可能申请比 Clew 默认启用更广的权限。",
            )}
          </p>
          <OfficialGuide url={setup.setupUrl}>
            {st("查看个人项目设置指南")}
          </OfficialGuide>
          <div className="clew-plugin-guide-command">
            <code>{setup.loginCommand}</code>
            <CopyText
              text={setup.loginCommand}
              label={st("复制授权命令")}
              compact
            />
          </div>
        </>
      ),
    },
    {
      title: "检测并连接",
      state: checkState,
      body: (
        <>
          <p className="cba-settings-row-description">{st(nextAction)}</p>
          {!inactive && writeIncomplete && (
            <p
              className="cba-settings-row-description"
              role="status"
              data-testid="guided-write-scope"
            >
              {st(
                needsWriteScope
                  ? "读取仍可用。写入待授权，处理入口在对应开关旁。"
                  : "读取仍可用。写入待检测，处理入口在对应开关旁。",
              )}
            </p>
          )}
          <button
            type="button"
            className={
              !readsReady && !inactive
                ? "cba-settings-primary"
                : "cba-settings-secondary"
            }
            aria-busy={checking}
            onClick={onCheck}
            disabled={!canCheck}
          >
            {st(checking ? "检测中…" : "重新检测")}
          </button>
        </>
      ),
    },
  ];
  return (
    <section
      className="cba-settings-area clew-plugin-guide"
      data-testid="plugin-guided-setup"
      aria-label={st("连接向导")}
    >
      <h3>{st("连接向导")}</h3>
      <ol className="cba-settings-card cba-settings-group clew-plugin-guide-steps">
        {steps.map(({ title, state: [text, tone], body }, i) => (
          <li className="cba-settings-row clew-plugin-guide-step" key={title}>
            <span className="clew-plugin-guide-index" aria-hidden="true">
              {i + 1}
            </span>
            <div className="cba-settings-row-copy clew-plugin-guide-step-content">
              <h4 className="cba-settings-row-title">{st(title)}</h4>
              {body}
            </div>
            <span role="status" className="clew-plugin-guide-status">
              <PluginStatusBadge
                text={text}
                positive={tone === "positive"}
                warning={tone === "warning"}
              />
            </span>
          </li>
        ))}
      </ol>
    </section>
  );
}
