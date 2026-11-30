import { useEffect, useRef, useState } from "react";
import type { DesktopSources, Project } from "../shared";
import { copyFromGesture } from "./rich";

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
        className="cba-settings-secondary"
        data-testid={id}
        aria-label={label}
        title={status || label}
        onClick={() => void copy()}
      >
        {status === "已复制" ? "已复制" : "复制路径"}
      </button>
      <span className="cba-settings-sr" role="status">
        {status}
      </span>
    </>
  );
}

function ConfigurationSources() {
  const [result, setResult] = useState<DesktopSources | null>();
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let current = true;
    setResult(undefined);
    async function read() {
      try {
        const value = await window.cba.desktopSources?.();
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
      title: "共享运行配置",
      description: "桌面默认使用此位置。CLI / TUI 未指定其他配置时通常共用。",
      path: result?.sharedConfig,
    },
    {
      id: "desktop-state",
      title: "桌面本机偏好",
      description:
        "外观、快捷键偏好和草稿等桌面状态。不作为 CLI / TUI 的运行配置。",
      path: result?.desktopState,
    },
  ];
  return (
    <section
      className="cba-settings-area"
      aria-labelledby="settings-config-sources-title"
      data-testid="settings-config-sources"
    >
      <div className="cba-settings-group-head">
        <h3 id="settings-config-sources-title">配置来源</h3>
        <p>显示此桌面报告的位置，不读取文件内容，也不检查文件是否存在。</p>
      </div>
      <div className="cba-settings-card cba-settings-group cba-settings-source-list">
        {paths.map(({ id, title, description, path }) => (
          <div className="cba-settings-row" key={id}>
            <dl className="cba-settings-row-copy">
              <dt className="cba-settings-row-title">{title}</dt>
              <dd className="cba-settings-source-detail">
                <p className="cba-settings-row-description">{description}</p>
                {path ? (
                  <code
                    className="cba-settings-path"
                    data-testid={`settings-path-${id}`}
                  >
                    {path}
                  </code>
                ) : (
                  <span
                    className="cba-settings-row-value"
                    data-testid={`settings-path-${id}`}
                  >
                    {result === undefined ? "正在读取位置…" : "路径未报告"}
                  </span>
                )}
              </dd>
            </dl>
            {path && (
              <div className="cba-settings-row-control">
                <CopyPath
                  path={path}
                  label={`复制${title}路径`}
                  id={`settings-copy-${id}`}
                />
              </div>
            )}
          </div>
        ))}
        <dl className="cba-settings-row">
          <dt className="cba-settings-row-title">宿主平台</dt>
          <dd className="cba-settings-row-control cba-settings-row-value">
            {platform ?? (result === undefined ? "正在读取…" : "未报告")}
          </dd>
        </dl>
      </div>
      {result === null && (
        <div className="cba-settings-error" role="alert">
          <p>未能读取配置位置。</p>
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
        CLI 的 <code>--config</code>{" "}
        指向本次启动选用的文件；终端界面偏好也另行保存，不在此列出。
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
        className="cba-settings-area"
        aria-labelledby="cba-settings-folder"
      >
        <div className="cba-settings-group-head cba-settings-workspace-head">
          <div>
            <h3 id="cba-settings-folder">已登记的文件夹</h3>
            <p>显示此桌面的工作区。修改显示名称不会重命名实际目录。</p>
          </div>
          <button
            type="button"
            className="cba-settings-secondary"
            data-testid="settings-open-workspace"
            ref={picker}
            disabled={disabled}
            onClick={open}
          >
            {opening ? "正在打开…" : "打开文件夹…"}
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
                    className="cba-settings-row cba-settings-workspace-row"
                    key={project.id}
                    data-testid="settings-workspace-row"
                    data-project-id={project.id}
                    data-current={current}
                  >
                    <div className="cba-settings-row-copy">
                      <div className="cba-settings-workspace-name">
                        <strong className="cba-settings-row-title">
                          {project.name}
                        </strong>
                        {current && (
                          <span className="cba-settings-current">
                            当前工作区
                          </span>
                        )}
                      </div>
                      <code
                        className="cba-settings-path"
                        data-testid="settings-workspace-path"
                      >
                        {project.path}
                      </code>
                    </div>
                    <div className="cba-settings-row-control cba-settings-workspace-actions">
                      <CopyPath
                        path={project.path}
                        label={`复制 ${project.name} 的路径`}
                        id="settings-copy-workspace-path"
                      />
                      {current && (
                        <button
                          type="button"
                          className="cba-settings-secondary"
                          data-testid="project-rename"
                          disabled={disabled}
                          onClick={rename}
                        >
                          修改桌面显示名称
                        </button>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
            <p className="cba-settings-footnote">
              设置不会扫描文件夹，也无法辨认目录种类。回到工作台，打开「更改」可检查所选工作区是否为
              Git 根目录。
            </p>
          </>
        ) : (
          <div className="cba-settings-card">
            <p>尚未登记本机工作区。打开一个现有文件夹即可开始。</p>
          </div>
        )}
      </section>
      <ConfigurationSources />
    </>
  );
}
