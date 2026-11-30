import React, {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import type { Project, Settings } from "../shared";
import { Icon } from "./parts";
import { formatReference } from "./Extensions";
import "./composer-toolbar.css";

type Popup = "add" | "project" | "model" | "permission";
type Permission = "ask" | "auto" | "full_access";
type Profile = Settings["profiles"][number];
type Props = {
  project: Project;
  projects: Project[];
  fresh: boolean;
  locked: boolean;
  connected: boolean;
  waiting: boolean;
  opening: boolean;
  profile?: string;
  setProfile: (id?: string) => void;
  onProject: (id: string) => void;
  onOpenProject: () => void;
  onSkills: () => void;
  /** Snapshot caret/text at chooser launch, then return a scoped inserter. */
  beginReference: () => (text: string) => void;
  onReferenceError: (error: string) => void;
  phase: ReactNode;
  actions: ReactNode;
};

const profilesReady = (p: Profile) =>
  p.credentialStatus === "not_required" || p.credentialStatus === "unverified";
const permissionNames: Record<Permission, string> = {
  ask: "需要时询问",
  auto: "自动审核",
  full_access: "完全访问",
};
const canEditPermission = (s: string): s is Permission =>
  Object.hasOwn(permissionNames, s);
function profileLabels(profiles: Profile[]) {
  const counts = new Map<string, number>();
  for (const p of profiles) {
    const label = p.displayName || p.model;
    counts.set(label, (counts.get(label) ?? 0) + 1);
  }
  return new Map(
    profiles.map((p) => {
      const label = p.displayName || p.model;
      return [p.id, counts.get(label) === 1 ? label : label + " · " + p.id];
    }),
  );
}
function configuredEffort(policy: unknown) {
  if (typeof policy === "string") return policy;
  if (typeof policy !== "object" || policy === null) return "";
  const p = policy as { mode?: string; effort?: unknown };
  if (p.mode === "off") return "none";
  return typeof p.effort === "string" ? p.effort : "";
}
function settingIssue(e: unknown, read: boolean) {
  const code = e instanceof Error ? e.message : String(e);
  if (/\b(?:stale_version|version_conflict)\b/.test(code))
    return "共享配置已由其他客户端更新。已保留草稿；请核对最新值后重试。";
  if (/\bundeclared_effort\b/.test(code))
    return "该模型的可选等级已变化。请核对最新配置。";
  if (/\bbusy\b/.test(code)) return "共享配置正在保存，稍后可以重试。";
  return read
    ? "暂时无法读取本机配置。你仍可保留草稿或重试。"
    : "未能保存共享配置；没有更改本对话。";
}

function AnchoredPopup({
  area,
  anchor,
  align,
  title,
  id,
  close,
  children,
}: {
  area: RefObject<HTMLDivElement | null>;
  anchor: HTMLButtonElement;
  align: "start" | "end";
  title: string;
  id: string;
  close: (focus?: boolean) => void;
  children: ReactNode;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [geometry, setGeometry] = useState<CSSProperties>();
  const onClose = useRef(close);
  onClose.current = close;
  useLayoutEffect(() => {
    const panel = root.current;
    if (!panel) return;
    const place = () => {
      const a = anchor.getBoundingClientRect(),
        gutter = 8,
        width = Math.min(304, innerWidth - gutter * 2),
        left = Math.min(
          Math.max(gutter, align === "end" ? a.right - width : a.left),
          innerWidth - width - gutter,
        );
      setGeometry({
        left,
        width,
        bottom: Math.max(gutter, innerHeight - a.top + 5),
        maxHeight: Math.max(48, Math.min(397, a.top - gutter - 5)),
      });
    };
    const outside = (e: PointerEvent) => {
      if (
        e.target instanceof Node &&
        !panel.contains(e.target) &&
        !anchor.contains(e.target)
      )
        onClose.current(false);
    };
    const focusExit = (e: FocusEvent) => {
      if (
        e.target instanceof Node &&
        !panel.contains(e.target) &&
        !anchor.contains(e.target)
      )
        onClose.current(false);
    };
    place();
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", focusExit);
    window.addEventListener("resize", place);
    const observe = new ResizeObserver(place);
    if (area.current) observe.observe(area.current);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", focusExit);
      window.removeEventListener("resize", place);
      observe.disconnect();
    };
  }, [anchor, align, area]);

  const keyboardTargets = () => [
    ...(root.current?.querySelectorAll<HTMLElement>(
      "button:not(:disabled),select:not(:disabled),a[href]",
    ) ?? []),
  ];
  const laidOut = Boolean(geometry);
  useLayoutEffect(() => {
    if (laidOut)
      (keyboardTargets()[0] || root.current)?.focus({ preventScroll: true });
  }, [laidOut]);

  return createPortal(
    <div
      id={id}
      ref={root}
      className="compose-popup"
      role="dialog"
      aria-labelledby={id + "-title"}
      tabIndex={-1}
      style={geometry ?? { visibility: "hidden" }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          close(true);
          return;
        }
        const targets = keyboardTargets(),
          i = targets.indexOf(document.activeElement as HTMLElement);
        if (e.key === "Tab" && i < 0 && !e.shiftKey && targets.length) {
          e.preventDefault();
          targets[0]?.focus();
          return;
        }
        if (
          e.key === "Tab" &&
          (i < 0 || (e.shiftKey ? i === 0 : i === targets.length - 1))
        ) {
          e.preventDefault();
          e.stopPropagation();
          close(true);
        } else if (
          ["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key) &&
          document.activeElement?.matches("[data-compose-menu-item]")
        ) {
          const options = targets.filter((el) =>
            el.hasAttribute("data-compose-menu-item"),
          );
          if (!options.length) return;
          const oi = options.indexOf(document.activeElement as HTMLElement),
            next =
              e.key === "Home"
                ? 0
                : e.key === "End"
                  ? options.length - 1
                  : (oi + options.length + (e.key === "ArrowDown" ? 1 : -1)) %
                    options.length;
          e.preventDefault();
          options[next]?.focus();
        }
      }}
    >
      <header>
        <strong id={id + "-title"}>{title}</strong>
      </header>
      {children}
    </div>,
    document.body,
  );
}

export function ComposerToolbar({
  project,
  projects,
  fresh,
  locked,
  connected,
  waiting,
  opening,
  profile,
  setProfile,
  onProject,
  onOpenProject,
  onSkills,
  beginReference,
  onReferenceError,
  phase,
  actions,
}: Props) {
  const id = useId();
  const area = useRef<HTMLDivElement>(null);
  const [opened, show] = useState<{
    type: Popup;
    anchor: HTMLButtonElement;
  }>();
  const [referenceBusy, chooseBusy] = useState(false);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [problem, setProblem] = useState("");
  const [reading, setReading] = useState(false);
  const [saving, setSaving] = useState(false);
  const seq = useRef(0);
  const occupied = useRef(false);
  const mounted = useRef(true);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      seq.current++;
    };
  }, []);
  const readSettings = async () => {
    if (occupied.current) return;
    const revision = ++seq.current;
    setReading(true);
    setProblem("");
    try {
      const next = await window.cba.settings(project.id);
      if (revision === seq.current) setSettings(next);
    } catch (e) {
      if (revision === seq.current) {
        setSettings(null);
        setProblem(settingIssue(e, true));
      }
    } finally {
      if (revision === seq.current) setReading(false);
    }
  };
  const save = async (write: (version: string) => Promise<Settings>) => {
    if (!settings || occupied.current || reading) return;
    occupied.current = true;
    const revision = ++seq.current;
    setSaving(true);
    setProblem("");
    try {
      const actual = await write(settings.version);
      if (revision === seq.current) setSettings(actual);
    } catch (e) {
      if (!/\bconfirmation_cancelled\b/.test(String(e))) {
        if (revision === seq.current) setProblem(settingIssue(e, false));
        // Never retry a write automatically, particularly a permission change.
        try {
          const latest = await window.cba.settings(project.id);
          if (revision === seq.current) setSettings(latest);
        } catch {
          if (revision === seq.current) setSettings(null);
        }
      }
    } finally {
      if (revision === seq.current) setSaving(false);
      occupied.current = false;
    }
  };
  const close = (focus = false) => {
    const anchor = opened?.anchor;
    show(undefined);
    if (focus && anchor?.isConnected) anchor.focus({ preventScroll: true });
  };
  const profileEntries = settings?.profiles || [];
  const modelLabels = profileLabels(profileEntries);
  const sharedProfile = profileEntries.find(
    (p) =>
      p.id ===
      (connected
        ? settings?.defaultProfile
        : profile || settings?.defaultProfile),
  );
  const effort = configuredEffort(sharedProfile?.reasoning);
  const launchLabel = fresh ? "首次发送时" : "下次续写时";
  const menu = locked
    ? undefined
    : opened?.type === "project" && !fresh
      ? undefined
      : opened?.type === "permission" && !fresh
        ? undefined
        : opened;
  const trigger = (name: Popup, label: string) => ({
    type: "button" as const,
    "data-testid": "composer-" + name,
    "aria-label": label,
    "aria-haspopup": "dialog" as const,
    "aria-expanded": menu?.type === name,
    "aria-controls": menu?.type === name ? id : undefined,
    title: label,
    onClick: (e: React.MouseEvent<HTMLButtonElement>) => {
      if (menu?.type === name) close(true);
      else {
        show({ type: name, anchor: e.currentTarget });
        if (name === "model" || name === "permission") void readSettings();
      }
    },
  });
  const pickReference = async () => {
    if (referenceBusy) return;
    const insert = beginReference();
    close(false);
    chooseBusy(true);
    let inserted = false;
    try {
      const path = await window.cba.chooseReference(project.id);
      if (path && mounted.current) {
        insert(formatReference(path));
        inserted = true;
      }
    } catch {
      if (mounted.current)
        onReferenceError("未能引用该文件，请确认它位于当前项目内。");
    } finally {
      if (mounted.current) {
        chooseBusy(false);
        if (!inserted)
          requestAnimationFrame(() => {
            if (document.activeElement !== document.body) return;
            area.current
              ?.querySelector<HTMLButtonElement>("[data-testid=composer-add]")
              ?.focus({ preventScroll: true });
          });
      }
    }
  };
  const panelSetup = (menu?.type === "model" ||
    menu?.type === "permission") && (
    <>
      {problem && (
        <div className="compose-popup-problem" role="alert">
          <span>{problem}</span>
          {!settings && (
            <button
              type="button"
              onClick={() => void readSettings()}
              disabled={reading || saving}
            >
              重新读取
            </button>
          )}
        </div>
      )}
      {reading && !settings && (
        <p className="compose-popup-note" role="status">
          正在读取本机配置…
        </p>
      )}
      {saving && (
        <p className="compose-popup-save" role="status">
          正在保存共享配置…
        </p>
      )}
    </>
  );

  return (
    <div className="compose-bar composer-toolbar" ref={area}>
      <span className="compose-sr" id="compose-hint" hidden={locked}>
        Shift + Enter 换行
      </span>
      {!locked && (
        <div className="compose-tools">
          <button
            {...trigger("add", "添加到消息")}
            className="ib compose-control"
            disabled={referenceBusy}
            aria-busy={referenceBusy || undefined}
          >
            <Icon n="plus" size={16} />
          </button>
          {fresh && (
            <button
              {...trigger("project", "选择本地项目")}
              className="compose-control compose-project-control"
              disabled={waiting}
              title={"选择本地项目 · " + project.name}
            >
              <Icon n="folder" size={15} />
              <span>{project.name}</span>
              <Icon n="down" size={12} />
            </button>
          )}
          {phase}
        </div>
      )}
      <span className="grow" />
      {!locked && (
        <div className="compose-config">
          <button
            {...trigger("model", "模型配置")}
            className="compose-control compose-model-control"
            title={
              connected
                ? "查看模型共享配置（不改变已连接会话）"
                : `选择${launchLabel}使用的模型；不更改共享默认`
            }
          >
            <Icon n="layers" size={15} />
            <span className="compose-model-full">
              {connected
                ? "模型配置"
                : (profile && (modelLabels.get(profile) || profile)) || "模型"}
            </span>
            <span className="compose-model-compact" aria-hidden="true">
              模型
            </span>
            <Icon n="down" size={12} />
          </button>
          {fresh && (
            <button
              {...trigger("permission", "新会话默认权限")}
              className="compose-control compose-permission-control"
            >
              <span>默认权限</span>
              <Icon n="down" size={12} />
            </button>
          )}
        </div>
      )}
      <div className="compose-submit">{actions}</div>
      {menu && (
        <AnchoredPopup
          key={menu.type}
          area={area}
          anchor={menu.anchor}
          align={
            menu.type === "model" || menu.type === "permission"
              ? "end"
              : "start"
          }
          title={
            {
              add: "添加到消息",
              project: "本地项目",
              model: "模型配置",
              permission: "新会话默认权限",
            }[menu.type]
          }
          id={id}
          close={close}
        >
          {menu.type === "add" && (
            <div className="compose-popup-rows">
              <button
                data-compose-menu-item
                type="button"
                data-testid="composer-reference"
                onClick={() => void pickReference()}
              >
                <Icon n="file" size={16} />
                <span>
                  <b>引用项目文件</b>
                  <small>在光标处插入路径，不上传文件</small>
                </span>
              </button>
              <button
                data-compose-menu-item
                type="button"
                data-testid="composer-skills"
                onClick={() => {
                  close(true);
                  onSkills();
                }}
              >
                <Icon n="layers" size={16} />
                <span>
                  <b>查看技能</b>
                  <small>查看当前项目可用的技能</small>
                </span>
              </button>
            </div>
          )}
          {menu.type === "project" && (
            <>
              <p className="compose-popup-note">
                选择已有目录或工作树。当前草稿留在原项目。
              </p>
              <div className="compose-popup-rows">
                {projects.map((p) => (
                  <button
                    data-compose-menu-item
                    type="button"
                    key={p.id}
                    aria-current={p.id === project.id ? "true" : undefined}
                    data-testid="composer-project-option"
                    onClick={() => {
                      close(p.id === project.id);
                      if (p.id !== project.id) onProject(p.id);
                    }}
                  >
                    <Icon n="folder" size={16} />
                    <span>
                      <b>{p.name}</b>
                      <small title={p.path}>{p.path}</small>
                    </span>
                    {p.id === project.id && <Icon n="check" size={15} />}
                  </button>
                ))}
                <button
                  data-compose-menu-item
                  type="button"
                  data-testid="composer-open-project"
                  disabled={opening}
                  onClick={() => {
                    close(true);
                    onOpenProject();
                  }}
                >
                  <Icon n="plus" size={16} />
                  <span>
                    <b>打开文件夹…</b>
                  </span>
                </button>
              </div>
            </>
          )}
          {panelSetup}
          {menu.type === "model" && (
            <div className="compose-popup-form">
              <p>
                {connected
                  ? "此对话已连接。下方共享配置不会立刻替换该连接。"
                  : `选择本对话${launchLabel}使用的模型，不改共享默认。`}
              </p>
              {!connected && (settings || profile) && (
                <label>
                  <span>{launchLabel}</span>
                  <select
                    aria-label={launchLabel}
                    data-testid="composer-start-profile"
                    value={profile || ""}
                    disabled={waiting || saving || reading}
                    onChange={(e) =>
                      setProfile(e.currentTarget.value || undefined)
                    }
                  >
                    <option value="">使用共享默认</option>
                    {profile && !modelLabels.has(profile) && (
                      <option value={profile} disabled>
                        先前选择已不可用
                      </option>
                    )}
                    {profileEntries.map((p) => (
                      <option
                        value={p.id}
                        key={p.id}
                        disabled={!profilesReady(p)}
                      >
                        {modelLabels.get(p.id)}
                        {!profilesReady(p) ? " · 凭据未确认" : ""}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {settings && !profileEntries.length && (
                <p>未找到可选模型。请先在 CBA CLI/TUI 配置可见模型。</p>
              )}
              {sharedProfile && (
                <div className="compose-popup-setting">
                  <div className="compose-popup-scope">
                    共享配置 · {modelLabels.get(sharedProfile.id)}
                  </div>
                  {Boolean(sharedProfile.reasoningLevels?.length) ? (
                    <label>
                      <span>推理等级</span>
                      <select
                        aria-label="共享推理配置"
                        data-testid="composer-effort"
                        value={effort}
                        disabled={reading || saving}
                        onChange={(e) => {
                          const level = e.currentTarget.value;
                          void save((version) =>
                            window.cba.setReasoning(
                              project.id,
                              sharedProfile.id,
                              level,
                              version,
                            ),
                          );
                        }}
                      >
                        {!sharedProfile.reasoningLevels?.includes(effort) && (
                          <option value={effort} disabled>
                            {effort || "服务默认"}
                          </option>
                        )}
                        {sharedProfile.reasoningLevels?.map((level) => (
                          <option key={level} value={level}>
                            {level === "none" ? "关闭" : level}
                          </option>
                        ))}
                      </select>
                    </label>
                  ) : (
                    <p>
                      推理配置：
                      {effort === "none" ? "关闭" : effort || "服务默认"}
                      。没有已声明的可调等级。
                    </p>
                  )}
                  <p>与 CLI/TUI 共享，不是当前轮的实际推理等级。</p>
                </div>
              )}
            </div>
          )}
          {menu.type === "permission" && (
            <div className="compose-popup-form">
              <p>
                与 CLI/TUI
                共享，只影响之后新建的会话，不改变当前连接或恢复的旧会话。
              </p>
              {settings && canEditPermission(settings.permission) && (
                <label>
                  <span>新会话默认</span>
                  <select
                    aria-label="新会话默认权限"
                    data-testid="composer-default-permission"
                    value={settings.permission}
                    disabled={reading || saving || waiting}
                    onChange={(e) => {
                      const mode = e.currentTarget.value;
                      if (canEditPermission(mode))
                        void save((version) =>
                          window.cba.setPermission(project.id, mode, version),
                        );
                    }}
                  >
                    {Object.entries(permissionNames).map(([mode, label]) => (
                      <option value={mode} key={mode}>
                        {label}
                      </option>
                    ))}
                  </select>
                </label>
              )}
            </div>
          )}
        </AnchoredPopup>
      )}
    </div>
  );
}
