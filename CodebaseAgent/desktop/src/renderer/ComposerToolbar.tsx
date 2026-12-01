import React, {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import type { Project, Settings } from "../shared";
import { accountCredentialProblem } from "../model-credential";
import { Icon } from "./parts";
import { formatReference } from "./Extensions";
import {
  EffortChoices,
  knownPermission,
  LaunchModelChoices,
  PermissionChoices,
} from "./ComposerChoicePopovers";
import {
  reasoningLabel,
  reasoningOptions,
  reasoningValue,
} from "./composer-reasoning";
import type { ConnectionModel, ContextMeasurement } from "./session";
import { ConversationContextGauge } from "./ContextMeter";
import "./composer-toolbar.css";

type Popup = "add" | "project" | "model" | "reasoning" | "permission";
type Profile = Settings["profiles"][number];
type Props = {
  project: Project;
  projects: Project[];
  sharedSettings?: Settings;
  onManageModels: () => void;
  onModelSetupState: (state: "first" | "credential" | null) => void;
  contextMeasurement?: ContextMeasurement;
  showContext?: boolean;
  fresh: boolean;
  locked: boolean;
  connected: boolean;
  activeModel?: ConnectionModel;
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
  resumeTyping: () => void;
  phase: ReactNode;
  actions: ReactNode;
};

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
  kind,
  fixedModel,
  close,
  children,
}: {
  area: RefObject<HTMLDivElement | null>;
  anchor: HTMLButtonElement;
  align: "start" | "end";
  title: string;
  id: string;
  kind: Popup;
  fixedModel: boolean;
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
        width = Math.min(
          kind === "model" ? 320 : kind === "reasoning" ? 230 : 304,
          innerWidth - gutter * 2,
        ),
        left = Math.min(
          Math.max(gutter, align === "end" ? a.right - width : a.left),
          innerWidth - width - gutter,
        );
      const available = Math.max(1, a.top - gutter - 5);
      const limit = kind === "model" ? 370 : 397;
      const height = Math.min(limit, available);
      setGeometry({
        left,
        width,
        bottom: Math.max(gutter, innerHeight - a.top + 5),
        maxHeight: fixedModel ? height : Math.max(48, height),
        height: fixedModel ? height : undefined,
      });
    };
    const outside = (e: PointerEvent) => {
      if (
        e.target instanceof Node &&
        !panel.contains(e.target) &&
        !anchor.contains(e.target)
      ) {
        onClose.current(false);
        requestAnimationFrame(() => {
          if (document.activeElement === document.body && anchor.isConnected)
            anchor.focus({ preventScroll: true });
        });
      }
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
  }, [anchor, align, area, kind, fixedModel]);

  const keyboardTargets = () =>
    [
      ...(root.current?.querySelectorAll<HTMLElement>(
        'button:not(:disabled),input:not(:disabled),summary,a[href],[tabindex="0"]',
      ) ?? []),
    ].filter((el) => el.tabIndex >= 0 && el.getClientRects().length);
  const laidOut = Boolean(geometry);
  useLayoutEffect(() => {
    if (laidOut)
      (
        root.current?.querySelector<HTMLElement>("[data-compose-autofocus]") ||
        keyboardTargets()[0] ||
        root.current
      )?.focus({ preventScroll: true });
  }, [laidOut]);

  return createPortal(
    <div
      id={id}
      ref={root}
      className={
        "compose-popup" + (fixedModel ? " compose-popup-fixed-model" : "")
      }
      role="dialog"
      data-popup-kind={kind}
      aria-labelledby={id + "-title"}
      tabIndex={-1}
      style={geometry ?? { visibility: "hidden" }}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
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
          const scope =
            document.activeElement?.closest("[data-compose-arrow-scope]") ||
            root.current;
          const options = targets.filter(
            (el) =>
              scope?.contains(el) && el.hasAttribute("data-compose-menu-item"),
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
      <header className={fixedModel ? "compose-sr" : undefined}>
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
  sharedSettings,
  onManageModels,
  onModelSetupState,
  contextMeasurement,
  showContext = true,
  fresh,
  locked,
  connected,
  activeModel,
  waiting,
  opening,
  profile,
  setProfile,
  onProject,
  onOpenProject,
  onSkills,
  beginReference,
  onReferenceError,
  resumeTyping,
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
  const initialSettings = useRef(false);
  const mounted = useRef(true);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      seq.current++;
    };
  }, []);
  useLayoutEffect(() => {
    if (!sharedSettings || occupied.current) return;
    // Settings already has a scoped, confirmed result; do not call IPC again.
    // In-flight composer reads predate this result and must not overwrite it.
    seq.current++;
    setSettings(sharedSettings);
    setReading(false);
    setProblem("");
  }, [sharedSettings]);
  const readSettings = useCallback(async () => {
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
  }, [project.id]);
  useEffect(() => {
    if (!locked && !connected && !initialSettings.current) {
      initialSettings.current = true;
      if (!sharedSettings) void readSettings();
    }
  }, [locked, connected, readSettings, sharedSettings]);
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
  const profileEntries = useMemo(() => settings?.profiles || [], [settings]);
  const modelLabels = useMemo(
    () => profileLabels(profileEntries),
    [profileEntries],
  );
  const sharedProfile = !connected
    ? profileEntries.find((p) => p.id === (profile || settings?.defaultProfile))
    : undefined;
  const effortOptions = reasoningOptions(sharedProfile);
  const effort = reasoningValue(
    connected ? activeModel?.reasoning : sharedProfile?.reasoning,
  );
  const effortLabel =
    connected && effort === "service_default"
      ? "服务默认"
      : reasoningLabel(effort);
  const activeEffortDetail =
    effort === "service_default"
      ? "服务默认（未指定档位）"
      : effort === "enabled"
        ? "开启（未指定档位）"
        : effortLabel;
  const modelLabel = connected
    ? activeModel?.name || "模型"
    : (profile && (modelLabels.get(profile) || profile)) ||
      (settings?.defaultProfile && modelLabels.get(settings.defaultProfile)) ||
      "模型";
  useEffect(() => {
    onModelSetupState(
      locked || connected || !settings
        ? null
        : settings.diagnostic === "no_visible_profile" ||
            settings.profiles.length === 0
          ? "first"
          : sharedProfile?.credentialStatus === "env_missing" ||
              accountCredentialProblem(sharedProfile?.credentialStatus)
            ? "credential"
            : null,
    );
  }, [locked, connected, settings, sharedProfile, onModelSetupState]);
  const launchLabel = fresh ? "首次发送时" : "下次续写时";
  const menu =
    locked ||
    ((opened?.type === "project" || opened?.type === "permission") && !fresh)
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
        if (
          (!connected && (name === "model" || name === "reasoning")) ||
          name === "permission"
        )
          void readSettings();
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
  const panelSetup = ((!connected &&
    (menu?.type === "model" || menu?.type === "reasoning")) ||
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
      {reading && (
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
          {fresh && (
            <button
              {...trigger("permission", "新会话默认权限")}
              className="compose-control compose-permission-control"
            >
              <span>默认权限</span>
              <Icon n="down" size={12} />
            </button>
          )}
          {phase}
        </div>
      )}
      <span className="grow" />
      {!locked && (
        <div className="compose-config">
          <ConversationContextGauge
            sample={showContext ? contextMeasurement : undefined}
            onFocusLost={resumeTyping}
          />
          <button
            {...trigger("model", "模型配置")}
            className="compose-control compose-model-control"
            title={
              connected
                ? activeModel
                  ? `最近采用的模型：${activeModel.name}`
                  : "会话尚未报告采用的模型"
                : `选择${launchLabel}使用的模型；不更改共享默认`
            }
          >
            <span className="compose-model-full">{modelLabel}</span>
            <span className="compose-model-compact" aria-hidden="true">
              模型
            </span>
            <Icon n="down" size={12} />
          </button>
          <button
            {...trigger("reasoning", "思考等级")}
            className="compose-control compose-reasoning-control"
            title={
              sharedProfile && !connected
                ? `共享思考配置：${effortLabel}，不是当前轮实际等级`
                : connected
                  ? `最近采用的思考配置：${activeEffortDetail}`
                  : "查看共享思考配置"
            }
          >
            <span>
              思考
              {(activeModel || sharedProfile) && effort && (
                <span className="compose-reasoning-value"> {effortLabel}</span>
              )}
            </span>
            <Icon n="down" size={12} />
          </button>
        </div>
      )}
      <div className="compose-submit">{actions}</div>
      {menu && (
        <AnchoredPopup
          key={menu.type}
          area={area}
          anchor={menu.anchor}
          align={["model", "reasoning"].includes(menu.type) ? "end" : "start"}
          title={
            {
              add: "添加到消息",
              project: "本地项目",
              model: "模型配置",
              reasoning: "思考等级",
              permission: "新会话默认权限",
            }[menu.type]
          }
          id={id}
          kind={menu.type}
          fixedModel={menu.type === "model" && !connected}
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
          {(menu.type !== "model" || connected) && panelSetup}
          {menu.type === "model" && (
            <div className="compose-popup-form">
              {connected && (
                <>
                  {activeModel ? (
                    <div className="compose-popup-scope">
                      <strong>{activeModel.name}</strong>
                      {activeModel.model !== activeModel.name && (
                        <p>{activeModel.model}</p>
                      )}
                    </div>
                  ) : (
                    <p>此会话尚未报告采用的模型。</p>
                  )}
                  <p>此对话已连接，修改共享设置也不会立刻替换该连接。</p>
                </>
              )}
              {!connected && (
                <LaunchModelChoices
                  loaded={!!settings}
                  feedback={panelSetup}
                  label={launchLabel}
                  profiles={profileEntries}
                  labels={modelLabels}
                  selected={profile}
                  defaultProfile={settings?.defaultProfile}
                  waiting={waiting || saving || reading}
                  onChoose={(id) => {
                    setProfile(id);
                    close();
                    resumeTyping();
                  }}
                />
              )}
              <button
                type="button"
                className="compose-model-settings-link"
                data-testid="composer-manage-models"
                onClick={() => {
                  close();
                  onManageModels();
                }}
              >
                管理模型与接入
              </button>
            </div>
          )}
          {menu.type === "reasoning" && (
            <div className="compose-popup-form compose-reasoning-panel">
              {connected ? (
                <>
                  <p>
                    {effort
                      ? `最近采用：${activeEffortDetail}`
                      : "此会话尚未报告思考配置。"}
                  </p>
                  <p>可在「设置」调整共享配置；不改变正在执行的轮。</p>
                </>
              ) : sharedProfile ? (
                <>
                  <div
                    className="compose-popup-scope"
                    title={modelLabels.get(sharedProfile.id)}
                  >
                    共享配置 · {modelLabels.get(sharedProfile.id)}
                  </div>
                  {effortOptions.length ? (
                    <>
                      {!effortOptions.includes(effort) && (
                        <p>当前共享值：{effortLabel}</p>
                      )}
                      <EffortChoices
                        options={effortOptions}
                        current={effort}
                        waiting={reading || saving}
                        onChoose={(level) =>
                          void save((version) =>
                            window.cba.setReasoning(
                              project.id,
                              sharedProfile.id,
                              level,
                              version,
                            ),
                          )
                        }
                      />
                      <p className="compose-effort-scope">
                        与 CLI/TUI 共享，影响该模型后续轮；不改正在执行的轮。
                      </p>
                    </>
                  ) : (
                    <p>
                      当前共享值：{effortLabel}。此模型没有已声明的可调等级。
                    </p>
                  )}
                </>
              ) : (
                settings && (
                  <p>没有可用的模型配置可供调整。请先选择有效模型。</p>
                )
              )}
            </div>
          )}
          {menu.type === "permission" && (
            <div className="compose-popup-form">
              <p>
                与 CLI/TUI
                共享，只影响之后新建的会话，不改变当前连接或恢复的旧会话。
              </p>
              {settings && knownPermission(settings.permission) && (
                <PermissionChoices
                  current={settings.permission}
                  waiting={reading || saving || waiting}
                  onChoose={(mode) =>
                    void save((version) =>
                      window.cba.setPermission(project.id, mode, version),
                    )
                  }
                />
              )}
            </div>
          )}
        </AnchoredPopup>
      )}
    </div>
  );
}
