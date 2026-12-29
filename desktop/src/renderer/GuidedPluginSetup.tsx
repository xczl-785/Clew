import { Button } from "./ui";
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
      <Button
        variant="ghost"
        className="clew-plugin-guide-link inline h-auto whitespace-normal justify-start rounded-none border-0 bg-transparent p-0 text-left font-normal text-accent hover:bg-transparent hover:underline"
        type="button"
        title={url}
        onClick={() => {
          setError(false);
          void window.clew.openWebLink(url).catch(() => setError(true));
        }}
      >
        {children}
      </Button>
      {error && (
        <span className="clew-plugin-guide-copy flex max-w-full min-w-0 items-center gap-2 [&_button]:shrink-0">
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
  pending,
  checking,
  onCheck,
}: {
  plugin: PluginSettings["items"][number];
  setup: GuidedCliSetup;
  pending: boolean;
  checking: boolean;
  onCheck: () => void;
}) {
  const inactive = !plugin.installed || !plugin.enabled;
  const canCheck = !inactive && !pending;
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
      : authChanged
        ? "登录状态已变更。确认账号后重新检测。"
        : setup.state === "cliMissing"
          ? "先完成第一步，再回来检测。"
          : setup.state === "needsAuthorization" ||
              setup.state === "scopeInsufficient"
            ? "完成第二步的本机授权后，再回来检测。"
            : setup.state === "unavailable"
              ? "确认命令能在终端运行，再重新检测。"
              : setup.state === "ready" && plugin.mcpStatus === "ready"
                ? "可以使用已开启的 Google Workspace 工具。"
                : "完成前两步后，在这里检查本机工具和登录状态。";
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
          <div className="clew-plugin-guide-command mt-1 flex max-w-full min-w-0 items-center gap-2 rounded-control bg-surface px-2 py-1 wrap-anywhere [&_code]:min-w-0 [&_button]:shrink-0">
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
          <Button
            type="button"
            variant={!readsReady && !inactive ? "primary" : "secondary"}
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
          </Button>
        </>
      ),
    },
  ];
  return (
    <section
      className="cba-settings-area clew-plugin-guide [&_.clew-plugin-guide-step.cba-settings-row]:grid-cols-[min-content_minmax(0,1fr)_auto] [&_.clew-plugin-guide-step.cba-settings-row]:items-start [&_.clew-plugin-guide-step.cba-settings-row]:gap-3 [@media(max-width:670px)]:[&_.clew-plugin-guide-step.cba-settings-row]:grid-cols-[min-content_minmax(0,1fr)] [@media(max-width:670px)]:[&_.clew-plugin-guide-status]:col-start-2"
      data-testid="plugin-guided-setup"
      aria-label={st("连接向导")}
    >
      <h3>{st("连接向导")}</h3>
      <ol className="cba-settings-card cba-settings-group clew-plugin-guide-steps m-0 list-none">
        {steps.map(({ title, state: [text, tone], body }, i) => (
          <li className="cba-settings-row clew-plugin-guide-step" key={title}>
            <span
              className="clew-plugin-guide-index inline-grid size-6 shrink-0 place-items-center rounded-full bg-surface text-xs font-semibold text-muted"
              aria-hidden="true"
            >
              {i + 1}
            </span>
            <div className="cba-settings-row-copy clew-plugin-guide-step-content grid justify-items-start gap-1 [&_h4]:m-0">
              <h4 className="cba-settings-row-title">{st(title)}</h4>
              {body}
            </div>
            <span role="status" className="clew-plugin-guide-status mt-0.5">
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
