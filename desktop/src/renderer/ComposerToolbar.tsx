import { composerCopy } from "./composer-copy";
import { tr, translate } from "./i18n";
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
import type {
  PermissionMode,
  Project,
  Settings,
  WorkingModel,
  WorkingReasoning,
} from "../shared";
import {
  accountCredentialProblem,
  launchableCredential,
} from "../model-credential";
import {
  Plus,
  Folder,
  ChevronDown,
  ShieldAlert,
  ShieldCheck,
  ShieldQuestion,
  Image,
  FileText,
  Layers,
  Check,
} from "lucide-react";
import { Button, cn } from "./ui";
import { formatReference } from "./Extensions";
import {
  EffortChoices,
  knownPermission,
  LaunchModelChoices,
  PermissionChoices,
  permissionModeLabel,
} from "./ComposerChoicePopovers";
import {
  reasoningLabel,
  reasoningOptions,
  reasoningValue,
} from "./composer-reasoning";
import type { ConnectionModel, ContextMeasurement } from "./session";
import { ConversationContextGauge } from "./ContextMeter";
const control =
  "compose-control h-8 min-w-8 gap-1 rounded-control px-2 text-sm font-normal leading-[18px] text-muted hover:text-primary aria-expanded:bg-hover aria-expanded:text-primary [&>svg]:shrink-0 [&>span]:truncate aria-expanded:[&>svg:last-child:not(:first-child)]:rotate-180";
const popupNote =
  "m-0 wrap-anywhere px-2 py-1 text-xs leading-[18px] text-muted";
const popupProblem =
  "mx-1 mt-1 mb-0 rounded-control bg-danger-tint px-2 py-1 text-xs leading-[18px] text-danger wrap-anywhere";
const popupRows = "compose-popup-rows grid";
const popupRow =
  "grid h-auto min-h-[38px] w-full grid-cols-[16px_minmax(0,1fr)_auto] gap-2 rounded-control px-2 py-1.5 text-start font-normal aria-current:bg-active [&>svg]:text-muted [&_b]:block [&_b]:truncate [&_b]:text-sm [&_b]:font-medium [&_b]:leading-[18px] [&_small]:block [&_small]:truncate [&_small]:text-xs [&_small]:leading-[18px] [&_small]:text-muted focus-visible:ring-inset";
const popupForm =
  "compose-popup-form grid gap-[9px] px-2 pt-1 pb-2 [&>p]:m-0 [&>p]:text-xs [&>p]:leading-[18px] [&>p]:text-muted [&>p]:wrap-anywhere";

type Popup = "add" | "project" | "model" | "reasoning" | "permission";
type Props = {
  project: Project;
  projects: Project[];
  sharedSettings?: Settings;
  onManageModels: () => void;
  onModelSetupState: (state: "first" | "credential" | null) => void;
  onColdModel: (projection: {
    projectId: string;
    model: WorkingModel | undefined;
  }) => void;
  contextMeasurement?: ContextMeasurement;
  showContext?: boolean;
  fresh: boolean;
  locked: boolean;
  connected: boolean;
  activeModel?: ConnectionModel;
  waiting: boolean;
  opening: boolean;
  workingModel?: WorkingModel;
  staleReasoningRequest?: string;
  running: boolean;
  permissionMode?: PermissionMode;
  permissionThread: boolean;
  permissionLive: boolean;
  permissionAutoAvailable?: boolean;
  permissionPending: boolean;
  permissionReadFailed: boolean;
  retryPermission: () => void;
  choosePermission: (mode: PermissionMode) => Promise<void>;
  selectModel: (
    id: string,
    revision: string,
    reasoning?: WorkingReasoning,
  ) => Promise<string | undefined>;
  onProject: (id: string) => void;
  onOpenProject: () => void;
  onSkills: () => void;
  onImages?: () => void;
  imagesDisabled?: boolean;
  /** Snapshot caret/text at chooser launch, then return a scoped inserter. */
  beginReference: () => (text: string) => void;
  onReferenceError: (error: string) => void;
  resumeTyping: () => void;
  phase: ReactNode;
  actions: ReactNode;
};

function displayProjectPath(path: string) {
  return path
    .replace(/^\\\\\?\\UNC\\(?=[^\\]+\\[^\\]+)/i, "\\\\")
    .replace(/^\\\\\?\\(?=[a-z]:\\)/i, "");
}

function settingIssue(e: unknown, read: boolean) {
  const code = e instanceof Error ? e.message : String(e);
  if (/\b(?:stale_version|version_conflict)\b/.test(code))
    return composerCopy(
      "共享配置已由其他客户端更新。已保留草稿；请核对最新值后重试。",
    );
  if (/\bundeclared_effort\b/.test(code))
    return composerCopy("该模型的可选等级已变化。请核对最新配置。");
  if (/\bbusy\b/.test(code))
    return composerCopy("共享配置正在保存，稍后可以重试。");
  return read
    ? composerCopy("暂时无法读取本机配置。你仍可保留草稿或重试。")
    : composerCopy("未能保存共享配置；没有更改本对话。");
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
      className={cn(
        "compose-popup fixed z-popover box-border min-w-0 content-start overflow-auto overscroll-contain rounded-[11px] border border-solid border-subtle bg-raised p-[7px] text-primary shadow-float [scrollbar-width:thin] [body:has(#root>.cba-settings-page)_&]:hidden",
        fixedModel
          ? "compose-popup-fixed-model flex min-h-0 flex-col overflow-hidden"
          : "grid",
        kind === "reasoning" && "p-1.5",
      )}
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
      <header
        className={
          fixedModel
            ? "compose-sr sr-only"
            : cn(
                "px-2 pt-1.5 pb-1 text-sm leading-[19px]",
                kind === "reasoning" && "px-[7px] pt-[3px] pb-px",
              )
        }
      >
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
  onColdModel,
  contextMeasurement,
  showContext = true,
  fresh,
  locked,
  connected,
  activeModel,
  waiting,
  opening,
  workingModel,
  staleReasoningRequest,
  running,
  permissionMode,
  permissionThread,
  permissionLive,
  permissionAutoAvailable,
  permissionPending,
  permissionReadFailed,
  retryPermission,
  choosePermission,
  selectModel,
  onProject,
  onOpenProject,
  onSkills,
  onImages,
  imagesDisabled,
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
  const readSettings = useCallback(
    async (clearProblem = true) => {
      if (occupied.current) return;
      const revision = ++seq.current;
      setReading(true);
      if (clearProblem) setProblem("");
      try {
        const next = await window.clew.settings(project.id);
        if (revision === seq.current) setSettings(next);
      } catch (e) {
        if (revision === seq.current) {
          setSettings(null);
          setProblem(settingIssue(e, true));
        }
      } finally {
        if (revision === seq.current) setReading(false);
      }
    },
    [project.id],
  );
  useEffect(() => {
    if (!locked && !initialSettings.current) {
      initialSettings.current = true;
      if (!sharedSettings) void readSettings();
    }
  }, [locked, connected, readSettings, sharedSettings]);
  useEffect(() => {
    if (staleReasoningRequest && !locked) void readSettings();
  }, [staleReasoningRequest, locked, readSettings]);
  const close = (focus = false) => {
    const anchor = opened?.anchor;
    show(undefined);
    if (focus && anchor?.isConnected) anchor.focus({ preventScroll: true });
  };
  const profileEntries = useMemo(() => settings?.profiles || [], [settings]);
  const choice =
    workingModel ?? (!connected && fresh ? settings?.workingModel : undefined);
  // The composer and its toolbar use the same confirmed cold selection.
  // An attached session's older projection cannot authorize a future turn.
  useLayoutEffect(() => {
    onColdModel({
      projectId: project.id,
      model: locked || connected ? undefined : (choice ?? undefined),
    });
  }, [choice, connected, locked, onColdModel, project.id]);
  const sharedProfile = profileEntries.find((p) => p.id === choice?.profile);
  const projectedOptions = reasoningOptions(sharedProfile);
  const onlyDefault =
    projectedOptions.length === 1 && projectedOptions[0] === "service_default";
  const recoveringEffort = !!staleReasoningRequest && !!sharedProfile;
  const effortOptions =
    recoveringEffort && projectedOptions.length === 0
      ? ["service_default"]
      : onlyDefault && reasoningValue(choice?.reasoning) === "service_default"
        ? []
        : projectedOptions;
  const shown = activeModel ?? choice;
  const effort = reasoningValue(shown?.reasoning);
  const effortLabel =
    effort === "service_default"
      ? composerCopy("服务默认")
      : reasoningLabel(effort);
  const activeEffort = reasoningValue(activeModel?.reasoning);
  const activeEffortDetail =
    activeEffort === "service_default"
      ? composerCopy("服务默认（未指定档位）")
      : activeEffort === "enabled"
        ? composerCopy("开启（未指定档位）")
        : reasoningLabel(activeEffort);
  const modelLabel = shown?.name || composerCopy("模型");
  const currentPermission =
    permissionMode ??
    (!permissionThread && !permissionLive && settings
      ? knownPermission(settings.permission)
        ? settings.permission
        : "ask"
      : undefined);
  const permissionLabel = permissionModeLabel(currentPermission);
  const permissionTitle = permissionThread
    ? composerCopy("会话权限")
    : composerCopy("新会话权限");
  const autoAvailable =
    permissionAutoAvailable ??
    launchableCredential(sharedProfile?.credentialStatus);
  const applyPermission = async (mode: PermissionMode) => {
    if (occupied.current || waiting || permissionPending) return;
    occupied.current = true;
    setSaving(true);
    setProblem("");
    try {
      await choosePermission(mode);
      if (mounted.current) close(true);
    } catch (error) {
      if (!mounted.current || /\bconfirmation_cancelled\b/.test(String(error)))
        return;
      const code = String(error);
      setProblem(
        /\bapproval_pending\b/.test(code)
          ? composerCopy("请先处理当前审批请求。")
          : /\b(?:auto_reviewer_unavailable|permission_reviewer_unavailable)\b/.test(
                code,
              )
            ? composerCopy("当前模型没有可用的自动审核器。")
            : /\b(?:stale_version|version_conflict|stale_permission_mode)\b/.test(
                  code,
                )
              ? composerCopy("会话权限已变化。请核对当前权限后重试。")
              : composerCopy("未能更改会话权限。"),
      );
    } finally {
      if (mounted.current) setSaving(false);
      occupied.current = false;
    }
  };
  const applyChoice = async (id: string, reasoning?: WorkingReasoning) => {
    if (!settings || occupied.current || reading || running || waiting) return;
    occupied.current = true;
    setSaving(true);
    setProblem("");
    let reload = false;
    try {
      const warning = await selectModel(id, settings.version, reasoning);
      if (warning) setProblem(warning);
      else {
        close();
        resumeTyping();
      }
    } catch (error) {
      const detail = String(error);
      reload = /version_conflict/.test(detail);
      setProblem(
        /version_conflict/.test(detail)
          ? composerCopy("模型配置已变化，请重选。")
          : /turn_busy/.test(detail)
            ? composerCopy("请等本轮结束再切换。")
            : /thread_(?:already_)?active/.test(detail)
              ? composerCopy("其他客户端正在使用此会话，无法切换。")
              : /model_selection_restored/.test(detail)
                ? composerCopy("当前对话无法使用所选模型，已保留原模型。")
                : /model_selection_restore_failed/.test(detail)
                  ? composerCopy("未能恢复原连接。记录仍在，可尝试重新选择。")
                  : composerCopy("未能切换。草稿和对话记录仍在。"),
      );
    } finally {
      setSaving(false);
      occupied.current = false;
      if (reload) void readSettings(false);
    }
  };
  useEffect(() => {
    onModelSetupState(
      locked || connected || !settings
        ? null
        : settings.diagnostic === "no_visible_profile" ||
            settings.profiles.length === 0
          ? "first"
          : sharedProfile?.credentialStatus === "env_missing" ||
              accountCredentialProblem(sharedProfile?.credentialStatus, tr)
            ? "credential"
            : null,
    );
  }, [locked, connected, settings, sharedProfile, onModelSetupState]);
  const launchLabel = composerCopy("选择模型");
  const menu =
    locked || (opened?.type === "project" && !fresh) ? undefined : opened;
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
        setProblem("");
        if (name === "permission" && (permissionLive || permissionThread))
          retryPermission();
        if (
          !settings &&
          !reading &&
          (name === "model" || name === "reasoning" || name === "permission")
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
      const path = await window.clew.chooseReference(project.id);
      if (path && mounted.current) {
        insert(formatReference(path));
        inserted = true;
      }
    } catch {
      if (mounted.current)
        onReferenceError(
          composerCopy("未能引用该文件，请确认它位于当前项目内。"),
        );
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
    menu?.type === "reasoning" ||
    menu?.type === "permission") && (
    <>
      {problem && (
        <div className={popupProblem} role="alert">
          <span>{problem}</span>
          {!settings && (
            <Button
              variant="ghost"
              size="sm"
              className="ms-1 min-h-7 text-danger underline"
              type="button"
              onClick={() => void readSettings()}
              disabled={reading || saving}
            >
              {composerCopy("重新读取")}
            </Button>
          )}
        </div>
      )}
      {reading && menu?.type !== "permission" && (
        <p className={popupNote} role="status">
          {composerCopy("正在读取本机配置…")}
        </p>
      )}
      {saving && (
        <p className={popupNote} role="status">
          {menu?.type === "permission"
            ? composerCopy("正在更改权限…")
            : composerCopy("正在保存共享配置…")}
        </p>
      )}
    </>
  );

  return (
    <div
      className="compose-bar composer-toolbar flex min-w-0 flex-wrap items-center gap-1"
      ref={area}
    >
      <span className="compose-sr sr-only" id="compose-hint" hidden={locked}>
        {composerCopy("Shift + Enter 换行")}
      </span>
      {!locked && (
        <div className="compose-tools flex min-w-max flex-[0_1_auto] items-center gap-1 [&_.compose-phase]:inline-flex [&_.compose-phase]:items-center [&_.compose-phase]:gap-1 [&_.compose-phase]:flex-[0_1_auto] [&_.compose-phase]:min-w-0 [&_.compose-phase]:text-xs [&_.compose-phase]:leading-[18px] [&_.compose-phase]:text-muted [&_.compose-phase]:truncate @max-[420px]/compose-width:[&_.compose-phase]:max-w-[16cqw] @max-[290px]/compose-width:[&_.compose-phase]:max-w-8">
          <Button
            {...trigger("add", composerCopy("添加到消息"))}
            variant="ghost"
            className={cn(control, "w-8 p-0")}
            disabled={referenceBusy}
            aria-busy={referenceBusy || undefined}
          >
            <Plus aria-hidden="true" size={16} />
          </Button>
          {fresh && (
            <Button
              {...trigger("project", composerCopy("选择本地项目"))}
              variant="ghost"
              className={cn(
                control,
                "compose-project-control max-w-[158px] @max-[420px]/compose-width:w-8 @max-[420px]/compose-width:px-0 @max-[420px]/compose-width:[&>span]:hidden @max-[420px]/compose-width:[&>svg:last-child]:hidden",
              )}
              disabled={waiting}
              title={composerCopy("选择本地项目") + " · " + project.name}
            >
              <Folder aria-hidden="true" size={15} />
              <span>{project.name}</span>
              <ChevronDown aria-hidden="true" size={12} />
            </Button>
          )}
          <Button
            {...trigger(
              "permission",
              permissionLabel
                ? permissionTitle + " · " + permissionLabel
                : permissionTitle,
            )}
            variant="ghost"
            className={cn(
              control,
              "compose-permission-control shrink-0 data-[permission=full_access]:[&>span]:text-warn data-[permission=full_access]:[&_.compose-permission-icon]:text-warn @max-[365px]/compose-width:w-8 @max-[365px]/compose-width:px-0 @max-[365px]/compose-width:[&>span]:hidden @max-[420px]/compose-width:[&>svg:not(.compose-permission-icon)]:hidden",
            )}
            data-permission={currentPermission}
            disabled={permissionPending || waiting}
          >
            {currentPermission === "full_access" ? (
              <ShieldAlert
                size={16}
                aria-hidden="true"
                className="compose-permission-icon hidden @max-[365px]/compose-width:block"
              />
            ) : currentPermission === "auto" ? (
              <ShieldCheck
                size={16}
                aria-hidden="true"
                className="compose-permission-icon hidden @max-[365px]/compose-width:block"
              />
            ) : (
              <ShieldQuestion
                size={16}
                aria-hidden="true"
                className="compose-permission-icon hidden @max-[365px]/compose-width:block"
              />
            )}
            <span>{permissionLabel ?? composerCopy("权限")}</span>
            <ChevronDown aria-hidden="true" size={12} />
          </Button>
          {phase}
        </div>
      )}
      <span className="grow" />
      {!locked && (
        <div className="compose-config flex min-w-0 shrink-0 items-center gap-0">
          <ConversationContextGauge
            sample={showContext ? contextMeasurement : undefined}
            onFocusLost={resumeTyping}
          />
          <Button
            {...trigger("model", composerCopy("模型配置"))}
            variant="ghost"
            className={cn(
              control,
              "compose-model-control max-w-[min(185px,38cqw)] px-1.5 @max-[420px]/compose-width:[&>svg]:hidden",
            )}
            title={
              activeModel
                ? translate(
                    `最近采用的模型：${activeModel.name}`,
                    `Last used model: ${activeModel.name}`,
                    `最近採用的模型：${activeModel.name}`,
                  )
                : choice
                  ? translate(
                      `工作模型：${choice.name}`,
                      `Working model: ${choice.name}`,
                      `工作模型：${choice.name}`,
                    )
                  : composerCopy("选择模型")
            }
          >
            <span className="compose-model-full font-medium text-primary @max-[420px]/compose-width:hidden">
              {modelLabel}
            </span>
            <span
              className="compose-model-compact hidden @max-[420px]/compose-width:inline"
              aria-hidden="true"
            >
              {composerCopy("模型")}
            </span>
            <ChevronDown aria-hidden="true" size={12} />
          </Button>
          <Button
            {...trigger("reasoning", composerCopy("思考等级"))}
            variant="ghost"
            className={cn(
              control,
              "compose-reasoning-control max-w-[min(134px,30cqw)] px-1.5 @max-[420px]/compose-width:[&>svg]:hidden",
            )}
            title={
              activeModel
                ? translate(
                    `最近采用的思考配置：${activeEffortDetail}`,
                    `Last used reasoning: ${activeEffortDetail}`,
                    `最近採用的思考設定：${activeEffortDetail}`,
                  )
                : choice
                  ? translate(
                      `工作模型的思考等级：${effortLabel}`,
                      `Working reasoning level: ${effortLabel}`,
                      `工作模型的思考等級：${effortLabel}`,
                    )
                  : composerCopy("选择思考等级")
            }
          >
            <span>
              {composerCopy("思考")}
              {shown && effort && (
                <span className="compose-reasoning-value text-primary">
                  {" "}
                  {effortLabel}
                </span>
              )}
            </span>
            <ChevronDown aria-hidden="true" size={12} />
          </Button>
        </div>
      )}
      <div className="compose-submit flex min-w-0 shrink-0 items-center gap-1 @max-[290px]/compose-width:ms-auto">
        {actions}
      </div>
      {menu && (
        <AnchoredPopup
          key={menu.type}
          area={area}
          anchor={menu.anchor}
          align={["model", "reasoning"].includes(menu.type) ? "end" : "start"}
          title={
            {
              add: composerCopy("添加到消息"),
              project: composerCopy("本地项目"),
              model: composerCopy("模型配置"),
              reasoning: composerCopy("思考等级"),
              permission: permissionTitle,
            }[menu.type]
          }
          id={id}
          kind={menu.type}
          fixedModel={menu.type === "model" && !running}
          close={close}
        >
          {menu.type === "add" && (
            <div className={popupRows}>
              {onImages && (
                <Button
                  variant="ghost"
                  className={popupRow}
                  data-compose-menu-item
                  type="button"
                  data-testid="composer-images-pick"
                  disabled={imagesDisabled}
                  onClick={() => {
                    close(false);
                    onImages();
                  }}
                >
                  <Image aria-hidden="true" size={16} />
                  <span>
                    <b>{translate("添加图片", "Add images", "新增圖片")}</b>
                    <small>
                      {translate(
                        "仅发送到当前这一轮",
                        "Sent only with this turn",
                        "僅傳送至這一輪",
                      )}
                    </small>
                  </span>
                </Button>
              )}
              <Button
                variant="ghost"
                className={popupRow}
                data-compose-menu-item
                type="button"
                data-testid="composer-reference"
                onClick={() => void pickReference()}
              >
                <FileText aria-hidden="true" size={16} />
                <span>
                  <b>{composerCopy("引用项目文件")}</b>
                  <small>{composerCopy("在光标处插入路径，不上传文件")}</small>
                </span>
              </Button>
              <Button
                variant="ghost"
                className={popupRow}
                data-compose-menu-item
                type="button"
                data-testid="composer-skills"
                onClick={() => {
                  close(true);
                  onSkills();
                }}
              >
                <Layers aria-hidden="true" size={16} />
                <span>
                  <b>{composerCopy("查看技能")}</b>
                  <small>{composerCopy("查看当前项目可用的技能")}</small>
                </span>
              </Button>
            </div>
          )}
          {menu.type === "project" && (
            <>
              <p className={popupNote}>
                {composerCopy("选择已有目录或工作树。当前草稿留在原项目。")}
              </p>
              <div className={popupRows}>
                {projects.map((p) => {
                  const displayPath = displayProjectPath(p.path);
                  return (
                    <Button
                      variant="ghost"
                      className={popupRow}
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
                      <Folder aria-hidden="true" size={16} />
                      <span>
                        <b>{p.name}</b>
                        <small title={displayPath}>{displayPath}</small>
                      </span>
                      {p.id === project.id && (
                        <Check aria-hidden="true" size={15} />
                      )}
                    </Button>
                  );
                })}
                <Button
                  variant="ghost"
                  className={popupRow}
                  data-compose-menu-item
                  type="button"
                  data-testid="composer-open-project"
                  disabled={opening}
                  onClick={() => {
                    close(true);
                    onOpenProject();
                  }}
                >
                  <Plus aria-hidden="true" size={16} />
                  <span>
                    <b>{composerCopy("打开文件夹…")}</b>
                  </span>
                </Button>
              </div>
            </>
          )}
          {(menu.type !== "model" || running) && panelSetup}
          {menu.type === "model" && (
            <div
              className={cn(
                popupForm,
                menu.type === "model" &&
                  !running &&
                  "flex min-h-0 flex-1 flex-col px-0.5 pt-0 pb-px",
              )}
            >
              {running ? (
                <>
                  {activeModel && (
                    <div className="compose-popup-scope m-0 text-xs font-semibold leading-[18px] text-primary wrap-anywhere">
                      <strong>{activeModel.name}</strong>
                    </div>
                  )}
                  <p>{composerCopy("请等本轮结束再切换。")}</p>
                </>
              ) : (
                <LaunchModelChoices
                  loaded={!!settings}
                  feedback={panelSetup}
                  label={launchLabel}
                  profiles={profileEntries}
                  selected={choice?.profile}
                  waiting={waiting || saving || reading}
                  onChoose={(id) => void applyChoice(id)}
                />
              )}
              <Button
                type="button"
                variant="ghost"
                className="compose-model-settings-link h-auto min-h-7 w-full shrink-0 justify-start rounded-none border-0 border-t border-solid border-subtle px-2 py-1 text-xs font-normal text-muted hover:text-primary"
                data-testid="composer-manage-models"
                onClick={() => {
                  close();
                  onManageModels();
                }}
              >
                {composerCopy("管理模型与接入")}
              </Button>
            </div>
          )}
          {menu.type === "reasoning" && (
            <div
              className={cn(
                popupForm,
                "compose-reasoning-panel gap-1 px-1 pt-0.5 pb-1",
              )}
            >
              {activeModel && activeEffort && (
                <p>
                  {translate("最近采用：", "Last used: ", "最近採用：")}
                  {activeEffortDetail}
                </p>
              )}
              {running ? (
                <p>{composerCopy("请等本轮结束再切换。")}</p>
              ) : sharedProfile ? (
                <>
                  <div className="compose-popup-scope truncate px-[3px] text-[11px] font-medium text-muted">
                    {choice?.name}
                  </div>
                  {effortOptions.length ? (
                    <EffortChoices
                      options={effortOptions}
                      current={reasoningValue(choice?.reasoning)}
                      waiting={waiting || reading || saving}
                      onChoose={(level) => {
                        const policy = sharedProfile.reasoningChoices?.find(
                          (option) => option.value === level,
                        );
                        if (policy)
                          void applyChoice(sharedProfile.id, {
                            mode: policy.mode,
                            effort: policy.effort,
                          });
                        else if (
                          recoveringEffort &&
                          level === "service_default"
                        )
                          void applyChoice(sharedProfile.id, {
                            mode: "service_default",
                          });
                      }}
                    />
                  ) : (
                    <p>{composerCopy("此模型没有已声明的可调等级。")}</p>
                  )}
                </>
              ) : settings ? (
                <p>{composerCopy("请先选择工作模型。")}</p>
              ) : null}
            </div>
          )}
          {menu.type === "permission" && (
            <div className={popupForm}>
              {permissionReadFailed ? (
                <div className={popupProblem} role="alert">
                  <span>{composerCopy("暂时无法读取会话权限。")}</span>
                  <Button
                    variant="ghost"
                    size="sm"
                    className="ms-1 min-h-7 text-danger underline"
                    type="button"
                    onClick={retryPermission}
                  >
                    {composerCopy("重新读取")}
                  </Button>
                </div>
              ) : currentPermission ? (
                <PermissionChoices
                  current={currentPermission}
                  waiting={saving || waiting || permissionPending}
                  autoAvailable={autoAvailable}
                  title={permissionTitle}
                  onChoose={(mode) => void applyPermission(mode)}
                />
              ) : (
                <p className={popupNote} role="status">
                  {composerCopy("正在读取权限…")}
                </p>
              )}
            </div>
          )}
        </AnchoredPopup>
      )}
    </div>
  );
}
