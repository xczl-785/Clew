import { tr, useI18n } from "./i18n";
import { useEffect, useRef, useState } from "react";
import type { DesktopSources, Project } from "../shared";
import { copyFromGesture } from "./rich";
import { GlobalRulesSettings } from "./GlobalRulesSettings";

function CopyPath({
  path,
  label,
  id,
}: {
  path: string;
  label: string;
  id: string;
}) {
  const [status, setStatus] = useState("");
  const reset = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(reset.current), []);
  async function copy() {
    let message: string;
    try {
      await copyFromGesture(path);
      message = "已复制";
    } catch {
      message = "未能复制，可选中路径文字复制";
    }
    clearTimeout(reset.current);
    setStatus(message);
    reset.current = setTimeout(() => setStatus(""), 2500);
  }
  return (
    <>
      <button
        type="button"
        className="cba-settings-secondary cba-settings-copy-path"
        data-testid={id}
        aria-label={label}
        title={status ? tr(status) : label}
        onClick={() => void copy()}
      >
        {status === "已复制" ? tr("已复制") : tr("复制路径")}
      </button>
      <span className="cba-settings-sr" role="status">
        {tr(status)}
      </span>
    </>
  );
}

function ConfigurationSources() {
  const t = useI18n();
  const [result, setResult] = useState<DesktopSources | null>();
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let current = true;
    setResult(undefined);
    async function read() {
      try {
        const value = await window.clew.desktopSources?.();
        if (current) setResult(value ?? null);
      } catch {
        if (current) setResult(null);
      }
    }
    void read();
    return () => {
      current = false;
    };
  }, [retry]);
  const platform =
    result?.platform === "darwin"
      ? "macOS"
      : result?.platform === "win32"
        ? "Windows"
        : result?.platform === "linux"
          ? "Linux"
          : undefined;
  const paths = [
    {
      id: "shared-config",
      title: tr("共享运行配置"),
      description: tr(
        "桌面默认使用此位置。CLI / TUI 未指定其他配置时通常共用。",
      ),
      path: result?.sharedConfig,
    },
    {
      id: "desktop-state",
      title: tr("桌面本机偏好"),
      description: tr(
        "外观、快捷键偏好和草稿等桌面状态。不作为 CLI / TUI 的运行配置。",
      ),
      path: result?.desktopState,
    },
  ];
  return (
    <section
      className="cba-settings-area cba-settings-locations"
      aria-labelledby="settings-config-sources-title"
      data-testid="settings-config-sources"
    >
      <div className="cba-settings-group-head">
        <h3 id="settings-config-sources-title">{tr("配置来源")}</h3>
        <p>{tr("只显示桌面报告的位置，不读取文件内容或检查文件是否存在。")}</p>
      </div>
      <div className="cba-settings-card cba-settings-group cba-settings-source-list">
        {paths.map(({ id, title, description, path }) => (
          <dl className="cba-settings-row cba-settings-path-row" key={id}>
            <dt className="cba-settings-row-copy">
              <span className="cba-settings-row-title">{tr(title)}</span>
              <span className="cba-settings-row-description">
                {tr(description)}
              </span>
            </dt>
            <dd className="cba-settings-path-value">
              {path ? (
                <>
                  <code
                    className="cba-settings-path"
                    data-testid={`settings-path-${id}`}
                  >
                    {path}
                  </code>
                  <CopyPath
                    path={path}
                    label={t(
                      `复制${title}路径`,
                      `Copy ${tr(title)} path`,
                      `複製${tr(title)}路徑`,
                    )}
                    id={`settings-copy-${id}`}
                  />
                </>
              ) : (
                <span
                  className="cba-settings-row-value"
                  data-testid={`settings-path-${id}`}
                >
                  {result === undefined
                    ? tr("正在读取位置…")
                    : tr("路径未报告")}
                </span>
              )}
            </dd>
          </dl>
        ))}
        <dl className="cba-settings-row cba-settings-path-row">
          <dt className="cba-settings-row-title">{tr("宿主平台")}</dt>
          <dd className="cba-settings-row-control cba-settings-row-value">
            {platform ??
              (result === undefined ? tr("正在读取…") : tr("未报告"))}
          </dd>
        </dl>
      </div>
      {result === null && (
        <div className="cba-settings-error" role="alert">
          <p>{tr("未能读取配置位置。")}</p>
          <button
            type="button"
            className="cba-settings-secondary"
            onClick={() => setRetry((attempt) => attempt + 1)}
          >
            重新读取
          </button>
        </div>
      )}
      <p className="cba-settings-footnote">
        {t(
          "CLI 的 --config 指向本次启动选用的文件；终端界面偏好也另行保存，不在此列出。",
          "CLI --config selects the configuration for that launch. Terminal preferences are stored separately and are not listed here.",
          "CLI 的 --config 指向此次啟動選用的檔案；終端介面偏好也另行儲存，不在此列出。",
        )}
      </p>
    </section>
  );
}

export function SettingsWorkspaces({
  projects,
  currentId,
  opening,
  disabled,
  openProblem,
  open,
  rename,
}: {
  projects: readonly Project[];
  currentId?: string;
  opening: boolean;
  disabled: boolean;
  openProblem: string;
  open: () => void;
  rename: () => void;
}) {
  const t = useI18n();
  const picker = useRef<HTMLButtonElement>(null);
  const wasOpening = useRef(false);
  useEffect(() => {
    if (
      !opening &&
      wasOpening.current &&
      document.activeElement === document.body
    )
      picker.current?.focus({ preventScroll: true });
    wasOpening.current = opening;
  }, [opening]);
  return (
    <>
      <section
        className="cba-settings-area cba-settings-locations"
        aria-labelledby="cba-settings-folder"
      >
        <div className="cba-settings-group-head cba-settings-heading-with-action">
          <div>
            <h3 id="cba-settings-folder">{tr("已登记的文件夹")}</h3>
            <p>{tr("改名只影响本机显示，不会重命名实际目录。")}</p>
          </div>
          <button
            type="button"
            className="cba-settings-secondary"
            data-testid="settings-open-workspace"
            ref={picker}
            disabled={disabled}
            onClick={open}
          >
            {opening ? tr("正在打开…") : tr("打开文件夹…")}
          </button>
        </div>
        {openProblem && (
          <div className="cba-settings-error" role="alert">
            {openProblem}
          </div>
        )}
        {projects.length > 0 ? (
          <>
            <ul
              className="cba-settings-card cba-settings-group cba-settings-workspace-list"
              data-testid="settings-workspace-list"
            >
              {projects.map((project) => {
                const current = currentId === project.id;
                return (
                  <li
                    className="cba-settings-row cba-settings-path-row cba-settings-workspace-row"
                    key={project.id}
                    data-testid="settings-workspace-row"
                    data-project-id={project.id}
                    data-current={current}
                  >
                    <div className="cba-settings-row-copy">
                      <strong className="cba-settings-row-title">
                        {project.name}
                      </strong>
                      {current && (
                        <span className="cba-settings-current">
                          {tr("当前工作区")}
                        </span>
                      )}
                    </div>
                    <div className="cba-settings-path-value">
                      <code
                        className="cba-settings-path"
                        data-testid="settings-workspace-path"
                      >
                        {project.path}
                      </code>
                      <div className="cba-settings-workspace-actions">
                        <CopyPath
                          path={project.path}
                          label={t(
                            `复制 ${project.name} 的路径`,
                            `Copy path for ${project.name}`,
                            `複製 ${project.name} 的路徑`,
                          )}
                          id="settings-copy-workspace-path"
                        />
                        {current && (
                          <button
                            type="button"
                            className="cba-settings-secondary"
                            data-testid="project-rename"
                            disabled={disabled}
                            aria-label={tr("修改桌面显示名称")}
                            title={tr("修改桌面显示名称")}
                            onClick={rename}
                          >
                            {tr("改名")}
                          </button>
                        )}
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
            <p className="cba-settings-footnote">
              {tr(
                "设置只显示登记的目录，不检查 Git 状态。可在工作台的「更改」查看当前工作区。",
              )}
            </p>
          </>
        ) : (
          <div className="cba-settings-empty">
            <p>{tr("尚未登记本机工作区。打开一个现有文件夹即可开始。")}</p>
          </div>
        )}
      </section>
      <ConfigurationSources />
      <GlobalRulesSettings />
    </>
  );
}
