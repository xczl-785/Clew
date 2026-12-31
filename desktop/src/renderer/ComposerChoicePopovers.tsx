import { composerCopy } from "./composer-copy";
import { tr, useLanguage } from "./i18n";
import React, {
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import type { PermissionMode, Settings } from "../shared";
import {
  accountCredentialProblem,
  launchableCredential,
} from "../model-credential";
import { Search, Check } from "lucide-react";
import { Button, Input, cn } from "./ui";
import {
  modelChoiceLabel,
  modelPickerChoices,
  normalizeModelSearch,
  type ModelChoice,
} from "./composer-model-choices";
import { reasoningLabel } from "./composer-reasoning";
const row =
  "compose-choice-row grid h-auto min-h-[34px] w-full min-w-0 grid-cols-[minmax(0,1fr)_16px] items-center gap-2 rounded-control px-2 py-[5px] text-left font-normal text-primary whitespace-normal hover:bg-hover aria-disabled:cursor-default aria-pressed:bg-active aria-selected:bg-active [@media(max-height:570px)]:min-h-8";
const copy =
  "compose-choice-copy min-w-0 [&>b]:block [&>b]:truncate [&>b]:text-sm [&>b]:font-[550] [&>b]:leading-[18px] [&>small]:block [&>small]:text-xs [&>small]:leading-[18px] [&>small]:text-muted [&>small]:wrap-anywhere";

type Profile = Settings["profiles"][number];
const PERMISSIONS = [
  {
    id: "ask",
    title: "需要时询问",
    detail: "普通命令受限免审，需要审批时询问你。",
  },
  {
    id: "auto",
    title: "自动审核",
    detail: "审批请求由模型审核，显式 prompt 仍需人工确认。",
  },
  {
    id: "full_access",
    title: "完全访问",
    detail: "关闭命令沙箱；显式 forbidden、prompt 仍拒绝。",
  },
] as const;
export const knownPermission = (value: string): value is PermissionMode =>
  PERMISSIONS.some((p) => p.id === value);
export const permissionModeLabel = (value: string | undefined) => {
  const title = PERMISSIONS.find((p) => p.id === value)?.title;
  return title ? composerCopy(title) : undefined;
};
const reason = (p: Profile) =>
  accountCredentialProblem(p.credentialStatus, tr) ??
  (p.credentialStatus === "env_missing"
    ? composerCopy("缺少所需的环境凭据")
    : composerCopy("桌面未能确认凭据"));
// The host focuses an empty shell while settings load; only replace that focus.
function useFocusWhenReady<T extends HTMLElement>(ref: RefObject<T | null>) {
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && document.activeElement === el.closest('[role="dialog"]'))
      el.focus({ preventScroll: true });
  }, [ref]);
}

export function LaunchModelChoices({
  label,
  profiles,
  selected,
  waiting,
  loaded,
  feedback,
  onChoose,
}: {
  label: string;
  profiles: Profile[];
  selected?: string;
  waiting: boolean;
  loaded: boolean;
  feedback: React.ReactNode;
  onChoose: (id: string) => void;
}) {
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  const results = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  useFocusWhenReady(search);
  const composing = useRef(false);
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState<string>();
  const needle = normalizeModelSearch(query);
  const locale = useLanguage().locale;
  const match = useMemo(
    () =>
      modelPickerChoices(
        profiles,
        (profile) =>
          profile.serviceLabel?.trim() ||
          (profile.backend === "custom"
            ? composerCopy("自定义服务")
            : profile.backend?.replace(/ SDK$/, "")) ||
          composerCopy("其他服务"),
        needle,
        selected,
      ),
    [profiles, needle, selected, locale],
  );

  const items = match.available;
  const itemIndices = new Map(items.map((choice, index) => [choice.id, index]));
  const choiceIndex = items.findIndex((c) => c.id === cursor);
  const activeIndex =
    choiceIndex >= 0
      ? choiceIndex
      : Math.max(
          0,
          items.findIndex((c) => c.id === (selected ?? "")),
        );
  const active = items[activeIndex];
  const selectedProfile = selected && profiles.find((p) => p.id === selected);
  const stale =
    selected &&
    (!selectedProfile ||
      !launchableCredential(selectedProfile.credentialStatus));

  const keys = (
    event: React.KeyboardEvent<HTMLInputElement | HTMLDivElement>,
    fromSearch: boolean,
  ) => {
    const { key, nativeEvent } = event;
    if (
      composing.current ||
      nativeEvent.isComposing ||
      nativeEvent.keyCode === 229
    ) {
      if (key === "Enter" || key === "Escape") event.stopPropagation();
      return;
    }
    if (key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat && !waiting && active && (!fromSearch || needle))
        onChoose(active.id);
      return;
    }
    if (
      !items.length ||
      (fromSearch
        ? key !== "ArrowDown" && key !== "ArrowUp"
        : !["ArrowDown", "ArrowUp", "Home", "End"].includes(key))
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    const index =
      key === "Home"
        ? 0
        : key === "End"
          ? items.length - 1
          : fromSearch
            ? key === "ArrowUp"
              ? items.length - 1
              : 0
            : Math.min(
                items.length - 1,
                Math.max(0, activeIndex + (key === "ArrowUp" ? -1 : 1)),
              );
    setCursor(items[index].id);
    list.current?.focus({ preventScroll: true });
    document
      .getElementById(id + "-option-" + index)
      ?.scrollIntoView({ block: "nearest" });
  };

  const renderOption = (choice: ModelChoice) => {
    const index = itemIndices.get(choice.id);
    const checked = (selected ?? "") === choice.id;
    return (
      <div
        id={id + "-option-" + index}
        key={choice.id}
        role="option"
        aria-selected={checked}
        aria-disabled={waiting || undefined}
        className={cn(
          row,
          "min-h-[31px] cursor-pointer px-1.5 py-1 group-focus/list:data-[at]:bg-hover",
        )}
        data-at={activeIndex === index || undefined}
        data-testid="composer-profile-option"
        data-value={choice.id}
        onClick={() => {
          if (!waiting) onChoose(choice.id);
        }}
      >
        <span
          className={cn(
            copy,
            "flex items-baseline gap-2 [&>b]:min-w-0 [&>b]:flex-auto [&>b]:font-medium [&>small]:max-w-[43%] [&>small]:flex-[0_1_auto] [&>small]:truncate [&>small]:text-end [&>small]:text-[11px]",
          )}
        >
          <b title={choice.label}>{choice.label}</b>
          {choice.detail && (
            <small title={choice.detail}>{choice.detail}</small>
          )}
        </span>
        {checked && <Check aria-hidden="true" size={15} />}
      </div>
    );
  };

  return (
    <section className="compose-model-choices flex min-h-0 min-w-0 flex-auto flex-col gap-1">
      <label className="compose-choice-search flex min-h-[31px] shrink-0 items-center gap-[7px] border-0 border-b border-solid border-subtle bg-transparent px-1.5 text-muted focus-within:border-focus [&>svg]:shrink-0">
        <Search aria-hidden="true" size={15} />
        <Input
          className="h-auto border-0 bg-transparent px-0 py-[3px] text-sm focus-visible:ring-0 focus-visible:ring-offset-0"
          type="search"
          ref={search}
          data-compose-autofocus
          aria-label={composerCopy("搜索模型")}
          aria-describedby={id + "-scope"}
          data-testid="composer-model-search"
          placeholder={composerCopy("搜索模型或服务…")}
          value={query}
          onCompositionStart={() => (composing.current = true)}
          onCompositionEnd={() => (composing.current = false)}
          onChange={(e) => {
            const next = e.currentTarget.value;
            setQuery(next);
            setCursor(undefined);
            if (results.current) results.current.scrollTop = 0;
          }}
          onKeyDown={(e) => keys(e, true)}
        />
      </label>
      <p
        className="compose-model-scope m-0 shrink-0 px-1.5 pb-[3px] text-[11px] leading-[17px] text-muted"
        id={id + "-scope"}
      >
        {composerCopy("选择工作模型 · 已在运行的轮不受影响")}
      </p>
      <div
        ref={results}
        className="compose-model-results flex min-h-0 min-w-0 flex-auto flex-col gap-[3px] overflow-y-auto overscroll-contain [scrollbar-width:thin] [&>*]:shrink-0"
        data-testid="composer-model-results"
      >
        {feedback}
        {loaded && stale && (
          <p
            className="compose-choice-stale m-0 rounded-control bg-warn-tint px-2 py-[5px] text-xs text-warn wrap-anywhere"
            role="status"
          >
            {composerCopy("原选项")}{" "}
            {selectedProfile && <>{modelChoiceLabel(selectedProfile)} </>}
            {composerCopy("已无法选择；可改选其他模型。")}
            {selectedProfile && <> {reason(selectedProfile)}</>}
          </p>
        )}
        <div
          ref={list}
          role="listbox"
          aria-label={label}
          aria-activedescendant={
            active ? id + "-option-" + activeIndex : undefined
          }
          className="compose-choice-list group/list min-w-0 rounded-control empty:hidden focus-visible:outline-2 focus-visible:outline-focus focus-visible:-outline-offset-1"
          data-testid="composer-start-profile"
          tabIndex={items.length ? 0 : -1}
          onKeyDown={(e) => keys(e, false)}
        >
          {match.groups.map((group) => (
            <div key={group.key} role="group" aria-label={group.label}>
              <div
                className="compose-choice-service truncate px-1.5 pt-1 pb-0.5 text-[11px] text-muted"
                title={group.label}
                aria-hidden="true"
              >
                {group.label}
              </div>
              {group.choices.map(renderOption)}
            </div>
          ))}
        </div>
        {loaded && !items.length && (
          <p
            className="compose-choice-empty m-0 px-2 py-[3px] text-xs text-muted"
            role="status"
          >
            {needle
              ? composerCopy("没有匹配的可选模型。")
              : composerCopy(
                  "未找到可选模型。可在下方「管理模型与接入」里添加。",
                )}
          </p>
        )}
      </div>
    </section>
  );
}

export function EffortChoices({
  options,
  current,
  waiting,
  onChoose,
}: {
  options: string[];
  current: string;
  waiting: boolean;
  onChoose: (level: string) => void;
}) {
  const selected = useRef<HTMLButtonElement>(null);
  useFocusWhenReady(selected);
  return (
    <div
      className="compose-effort-options grid gap-px"
      role="group"
      aria-label={composerCopy("思考等级")}
      data-testid="composer-effort"
      data-compose-arrow-scope
    >
      {options.map((level) => (
        <Button
          variant="ghost"
          type="button"
          data-compose-menu-item
          data-testid="composer-effort-option"
          data-value={level}
          ref={current === level ? selected : undefined}
          data-compose-autofocus={current === level || undefined}
          aria-pressed={current === level}
          className={cn(row, "min-h-[30px] py-[3px]")}
          title={level}
          aria-disabled={waiting || undefined}
          key={level}
          onClick={() => {
            if (!waiting && current !== level) onChoose(level);
          }}
        >
          <span className={copy}>
            <b>{reasoningLabel(level)}</b>
          </span>
          {current === level && <Check aria-hidden="true" size={15} />}
        </Button>
      ))}
    </div>
  );
}

export function PermissionChoices({
  current,
  waiting,
  autoAvailable,
  title,
  onChoose,
}: {
  current: PermissionMode;
  waiting: boolean;
  autoAvailable: boolean;
  title: string;
  onChoose: (mode: PermissionMode) => void;
}) {
  const selected = useRef<HTMLButtonElement>(null);
  useFocusWhenReady(selected);
  return (
    <div
      className="compose-permission-options grid gap-0.5"
      role="group"
      aria-label={title}
      data-testid="composer-default-permission"
      data-compose-arrow-scope
    >
      {PERMISSIONS.map(({ id, title, detail }) => (
        <Button
          variant="ghost"
          type="button"
          data-compose-menu-item
          data-testid="composer-permission-option"
          data-value={id}
          ref={current === id ? selected : undefined}
          data-compose-autofocus={current === id || undefined}
          aria-pressed={current === id}
          aria-disabled={
            waiting || (id === "auto" && !autoAvailable) || undefined
          }
          className={cn(
            row,
            "min-h-11 data-[value=full_access]:[&_b]:text-warn data-[value=full_access]:aria-[pressed=false]:hover:bg-warn-tint",
          )}
          key={id}
          onClick={() => {
            if (!waiting && current !== id && (id !== "auto" || autoAvailable))
              onChoose(id);
          }}
        >
          <span className={copy}>
            <b>{composerCopy(title)}</b>
            <small>
              {id === "auto" && !autoAvailable
                ? composerCopy("当前模型没有可用的自动审核器。")
                : composerCopy(detail)}
            </small>
          </span>
          {current === id && <Check aria-hidden="true" size={15} />}
        </Button>
      ))}
    </div>
  );
}
