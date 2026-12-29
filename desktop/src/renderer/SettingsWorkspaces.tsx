import { tr, useI18n } from "./i18n";
import { useEffect, useRef, useState } from "react";
import type { DesktopSources, Project } from "../shared";
import { copyFromGesture } from "./rich";
import { ChevronRight } from "lucide-react";
import { Button, Disclosure, DisclosureTrigger, DisclosureContent } from "./ui";

export function formatDisplayPath(raw: string): string {
  if (raw.startsWith("\\\\?\\UNC\\")) return "\\\\" + raw.slice(8);
  if (raw.startsWith("\\\\?\\")) return raw.slice(4);
  return raw;
}

export function CopyPath({
  path,
  label,
  id,
}: {
  path: string;
  label: string;
  id: string;
}) {
  const displayPath = formatDisplayPath(path);
  const [status, setStatus] = useState("");
  const reset = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(reset.current), []);
  async function copy() {
    let message: string;
    try {
      await copyFromGesture(displayPath);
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
      <Button
        type="button"
        className="cba-settings-secondary cba-settings-copy-path min-w-[68px]"
        data-testid={id}
        aria-label={label}
        title={status ? tr(status) : label}
        onClick={() => void copy()}
      >
        {status === "已复制" ? tr("已复制") : tr("复制路径")}
      </Button>
      <span className="cba-settings-sr sr-only" role="status">
        {tr(status)}
      </span>
    </>
  );
}

export function ConfigurationSources() {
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
  const paths = [
    {
      id: "shared-config",
      title: tr("共享配置"),
      description: tr("模型、权限与通用配置（与终端共用）。"),
      path: result?.sharedConfig
        ? formatDisplayPath(result.sharedConfig)
        : undefined,
    },
    {
      id: "desktop-state",
      title: tr("桌面偏好"),
      description: tr("外观、快捷键偏好与未发送草稿。"),
      path: result?.desktopState
        ? formatDisplayPath(result.desktopState)
        : undefined,
    },
  ];
  return (
    <section
      className="cba-settings-area cba-settings-locations @container/cba-settings-locations"
      aria-labelledby="settings-config-sources-title"
      data-testid="settings-config-sources"
    >
      <Disclosure className="cba-settings-advanced grid gap-[9px]">
        <DisclosureTrigger asChild id="settings-config-sources-title">
          <Button
            variant="ghost"
            className="group w-fit justify-start gap-1.5 px-0 text-sm font-medium text-muted hover:text-primary"
          >
            <ChevronRight
              aria-hidden="true"
              size={15}
              className="group-data-[state=open]:rotate-90"
            />
            {tr("本地数据与配置路径")}
          </Button>
        </DisclosureTrigger>
        <DisclosureContent className="p-0">
          <div className="cba-settings-card cba-settings-group cba-settings-source-list [&_:is(dl,dd)]:m-0 [&_:is(dl,dd)]:min-w-0">
            {paths.map(({ id, title, description, path }) => (
              <dl
                className="cba-settings-row cba-settings-path-row grid-cols-[minmax(0,37%)_minmax(0,1fr)] gap-x-4 @max-[660px]/cba-settings-locations:grid-cols-1 @max-[660px]/cba-settings-locations:gap-y-[5px]"
                key={id}
              >
                <dt className="cba-settings-row-copy">
                  <span className="cba-settings-row-title">{tr(title)}</span>
                  <span className="cba-settings-row-description">
                    {tr(description)}
                  </span>
                </dt>
                <dd className="cba-settings-path-value grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-2 text-right @max-[660px]/cba-settings-locations:text-left @max-[280px]/cba-settings-locations:grid-cols-1 [&_button]:min-h-7 [&_button]:px-2 [&_button]:py-[3px] [&_button]:whitespace-nowrap">
                  {path ? (
                    <>
                      <code
                        className="cba-settings-path m-0 block min-w-0 select-text text-left font-mono text-[length:var(--desktop-code-font,12px)] leading-[1.45] text-muted wrap-anywhere"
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
          </div>
          {result === null && (
            <div className="cba-settings-error" role="alert">
              <p>{tr("未能读取配置位置。")}</p>
              <Button
                type="button"
                className="cba-settings-secondary"
                onClick={() => setRetry((attempt) => attempt + 1)}
              >
                {tr("重新读取")}
              </Button>
            </div>
          )}
        </DisclosureContent>
      </Disclosure>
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
        className="cba-settings-area cba-settings-locations @container/cba-settings-locations"
        aria-labelledby="cba-settings-folder"
      >
        <div className="cba-settings-group-head cba-settings-heading-with-action">
          <div>
            <h3 id="cba-settings-folder">{tr("已登记的文件夹")}</h3>
            <p>{tr("改名只影响本机显示，不会重命名实际目录。")}</p>
          </div>
          <Button
            type="button"
            className="cba-settings-secondary"
            data-testid="settings-open-workspace"
            ref={picker}
            disabled={disabled}
            onClick={open}
          >
            {opening ? tr("正在打开…") : tr("打开文件夹…")}
          </Button>
        </div>
        {openProblem && (
          <div className="cba-settings-error" role="alert">
            {openProblem}
          </div>
        )}
        {projects.length > 0 ? (
          <>
            <ul
              className="cba-settings-card cba-settings-group cba-settings-workspace-list m-0 list-none"
              data-testid="settings-workspace-list"
            >
              {projects.map((project) => {
                const current = currentId === project.id;
                return (
                  <li
                    className="cba-settings-row cba-settings-path-row cba-settings-workspace-row grid-cols-[minmax(0,37%)_minmax(0,1fr)] gap-x-4 @max-[660px]/cba-settings-locations:grid-cols-1 @max-[660px]/cba-settings-locations:gap-y-[5px]"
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
                        <span className="cba-settings-current text-xs text-muted">
                          {tr("当前工作区")}
                        </span>
                      )}
                    </div>
                    <div className="cba-settings-path-value grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-2 text-right @max-[660px]/cba-settings-locations:text-left @max-[280px]/cba-settings-locations:grid-cols-1 [&_button]:min-h-7 [&_button]:px-2 [&_button]:py-[3px] [&_button]:whitespace-nowrap">
                      <code
                        className="cba-settings-path m-0 block min-w-0 select-text text-left font-mono text-[length:var(--desktop-code-font,12px)] leading-[1.45] text-muted wrap-anywhere"
                        data-testid="settings-workspace-path"
                      >
                        {formatDisplayPath(project.path)}
                      </code>
                      <div className="cba-settings-workspace-actions flex min-w-[118px] items-center justify-end gap-1.5 @max-[280px]/cba-settings-locations:flex-wrap @max-[280px]/cba-settings-locations:justify-start">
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
                          <Button
                            type="button"
                            className="cba-settings-secondary"
                            data-testid="project-rename"
                            disabled={disabled}
                            aria-label={tr("修改桌面显示名称")}
                            title={tr("修改桌面显示名称")}
                            onClick={rename}
                          >
                            {tr("改名")}
                          </Button>
                        )}
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          </>
        ) : (
          <div className="cba-settings-empty">
            <p>{tr("尚未登记本机工作区。打开一个现有文件夹即可开始。")}</p>
          </div>
        )}
      </section>
    </>
  );
}
