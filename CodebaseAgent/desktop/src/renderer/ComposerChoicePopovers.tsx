import React, {
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import type { Settings } from "../shared";
import {
  accountCredentialProblem,
  launchableCredential,
} from "../model-credential";
import { Icon } from "./parts";
import { reasoningLabel } from "./composer-reasoning";
import "./composer-choice-popovers.css";

type Profile = Settings["profiles"][number];
export type PermissionMode = "ask" | "auto" | "full_access";
const PERMISSIONS = [
  { id: "ask", title: "需要时询问", detail: "需要审批时询问你。" },
  { id: "auto", title: "自动审核", detail: "将审批请求交给自动审核。" },
  {
    id: "full_access",
    title: "完全访问",
    detail: "无需逐次确认；禁用的操作仍受限制。",
  },
] as const;
export const knownPermission = (value: string): value is PermissionMode =>
  PERMISSIONS.some((p) => p.id === value);
const reason = (p: Profile) =>
  accountCredentialProblem(p.credentialStatus) ??
  (p.credentialStatus === "env_missing"
    ? "缺少所需的环境凭据"
    : "桌面未能确认凭据");
const normalize = (s: string) => s.trim().toLocaleLowerCase();
// The host focuses an empty shell while settings load; only replace that focus.
function useFocusWhenReady<T extends HTMLElement>(ref: RefObject<T | null>) {
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && document.activeElement === el.closest('[role="dialog"]'))
      el.focus({ preventScroll: true });
  }, [ref]);
}

type Choice = { id: string; label: string; detail?: string };
type ServiceGroup = { label: string; choices: Choice[] };
export function LaunchModelChoices({
  label,
  profiles,
  labels,
  selected,
  defaultProfile,
  waiting,
  loaded,
  feedback,
  onChoose,
}: {
  label: string;
  profiles: Profile[];
  labels: Map<string, string>;
  selected?: string;
  defaultProfile?: string | null;
  waiting: boolean;
  loaded: boolean;
  feedback: React.ReactNode;
  onChoose: (id?: string) => void;
}) {
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  const results = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  useFocusWhenReady(search);
  const composing = useRef(false);
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState<string>();
  const [expanded, setExpanded] = useState(false);
  const needle = normalize(query);
  const match = useMemo(() => {
    const services = new Map<string, ServiceGroup>();
    const unavailable: Choice[] = [];
    for (const p of profiles) {
      const title = labels.get(p.id) || p.model;
      const serviceLabel =
        p.serviceLabel?.trim() ||
        (p.backend === "custom"
          ? "自定义服务"
          : p.backend?.replace(/ SDK$/, "")) ||
        "其他服务";
      if (
        needle &&
        ![title, p.id, p.model, serviceLabel, p.service, p.backend].some(
          (text) => text && normalize(text).includes(needle),
        )
      )
        continue;
      const choice = { id: p.id, label: title };
      if (!launchableCredential(p.credentialStatus)) {
        unavailable.push({ ...choice, detail: reason(p) });
        continue;
      }
      const key = p.service ?? serviceLabel;
      let group = services.get(key);
      if (!group) {
        group = { label: serviceLabel, choices: [] };
        services.set(key, group);
      }
      if (choice.id === selected) group.choices.unshift(choice);
      else group.choices.push(choice);
    }
    const groups = [...services.entries()];
    const selectedGroup = groups.findIndex(
      ([, group]) => group.choices[0].id === selected,
    );
    if (selectedGroup > 0) groups.unshift(groups.splice(selectedGroup, 1)[0]);
    const defaultChoice =
      (profiles.length || selected) && (loaded || selected) && !needle
        ? {
            id: "",
            label: "使用共享默认",
            detail: defaultProfile ? labels.get(defaultProfile) : "未设置",
          }
        : undefined;
    const available = groups.flatMap(([, group]) => group.choices);
    if (defaultChoice) available.unshift(defaultChoice);
    return { available, unavailable, groups, defaultChoice };
  }, [profiles, labels, needle, selected, defaultProfile, loaded]);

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
        onChoose(active.id || undefined);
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

  const renderOption = (choice: Choice) => {
    const index = itemIndices.get(choice.id);
    const checked = (selected ?? "") === choice.id;
    return (
      <div
        id={id + "-option-" + index}
        key={choice.id}
        role="option"
        aria-selected={checked}
        aria-disabled={waiting || undefined}
        className="compose-choice-row"
        data-at={activeIndex === index || undefined}
        data-testid="composer-profile-option"
        data-value={choice.id}
        onClick={() => {
          if (!waiting) onChoose(choice.id || undefined);
        }}
      >
        <span className="compose-choice-copy">
          <b title={choice.label}>{choice.label}</b>
          {choice.detail && (
            <small title={choice.detail}>{choice.detail}</small>
          )}
        </span>
        {checked && <Icon n="check" size={15} />}
      </div>
    );
  };

  return (
    <section className="compose-model-choices">
      <label className="compose-choice-search">
        <Icon n="search" size={15} />
        <input
          type="search"
          ref={search}
          data-compose-autofocus
          aria-label="搜索模型"
          aria-describedby={id + "-scope"}
          data-testid="composer-model-search"
          placeholder="搜索模型或服务…"
          value={query}
          onCompositionStart={() => (composing.current = true)}
          onCompositionEnd={() => (composing.current = false)}
          onChange={(e) => {
            const next = e.currentTarget.value;
            setQuery(next);
            setExpanded(!!normalize(next));
            setCursor(undefined);
            if (results.current) results.current.scrollTop = 0;
          }}
          onKeyDown={(e) => keys(e, true)}
        />
      </label>
      <p className="compose-model-scope" id={id + "-scope"}>
        本对话{label}生效 · 不改共享默认
      </p>
      <div
        ref={results}
        className="compose-model-results"
        data-testid="composer-model-results"
      >
        {feedback}
        {loaded && stale && (
          <p className="compose-choice-stale" role="status">
            原选项 {selectedProfile ? labels.get(selectedProfile.id) : selected}{" "}
            已无法选择；可重新选择或使用共享默认。
          </p>
        )}
        <div
          ref={list}
          role="listbox"
          aria-label={label}
          aria-activedescendant={
            active ? id + "-option-" + activeIndex : undefined
          }
          className="compose-choice-list"
          data-testid="composer-start-profile"
          tabIndex={items.length ? 0 : -1}
          onKeyDown={(e) => keys(e, false)}
        >
          {match.defaultChoice && renderOption(match.defaultChoice)}
          {match.groups.map(([key, group]) => (
            <div key={key} role="group" aria-label={group.label}>
              <div
                className="compose-choice-service"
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
          <p className="compose-choice-empty" role="status">
            没有匹配的可选模型。
          </p>
        )}
        {!!match.unavailable.length && (
          <div
            className="compose-choice-unavailable"
            data-testid="composer-unavailable-profiles"
            data-expanded={expanded}
          >
            <button
              type="button"
              className="compose-choice-unavailable-trigger"
              data-testid="composer-unavailable-trigger"
              aria-expanded={expanded}
              aria-controls={id + "-pending"}
              onClick={() => setExpanded((previous) => !previous)}
            >
              <Icon n="right" size={13} />
              凭据待确认（{match.unavailable.length}）
            </button>
            <div
              id={id + "-pending"}
              role="list"
              aria-label="凭据待确认的模型"
              hidden={!expanded}
              className="compose-choice-unavailable-list"
            >
              {expanded &&
                match.unavailable.map((c) => (
                  <div
                    className="compose-choice-row"
                    role="listitem"
                    key={c.id}
                    data-testid="composer-unavailable-profile"
                    data-value={c.id}
                  >
                    <span className="compose-choice-copy">
                      <b title={c.label}>{c.label}</b>
                      <small title={c.detail}>{c.detail}</small>
                    </span>
                  </div>
                ))}
            </div>
          </div>
        )}
        {loaded && !profiles.length && (
          <p className="compose-choice-empty">
            未找到可选模型。可在下方「管理模型与接入」里添加。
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
      className="compose-effort-options"
      role="group"
      aria-label="共享推理配置"
      data-testid="composer-effort"
      data-compose-arrow-scope
    >
      {options.map((level) => (
        <button
          type="button"
          data-compose-menu-item
          data-testid="composer-effort-option"
          data-value={level}
          ref={current === level ? selected : undefined}
          data-compose-autofocus={current === level || undefined}
          aria-pressed={current === level}
          className="compose-choice-row"
          title={level}
          aria-disabled={waiting || undefined}
          key={level}
          onClick={() => {
            if (!waiting && current !== level) onChoose(level);
          }}
        >
          <span className="compose-choice-copy">
            <b>{reasoningLabel(level)}</b>
          </span>
          {current === level && <Icon n="check" size={15} />}
        </button>
      ))}
    </div>
  );
}

export function PermissionChoices({
  current,
  waiting,
  onChoose,
}: {
  current: PermissionMode;
  waiting: boolean;
  onChoose: (mode: PermissionMode) => void;
}) {
  const selected = useRef<HTMLButtonElement>(null);
  useFocusWhenReady(selected);
  return (
    <div
      className="compose-permission-options"
      role="group"
      aria-label="新会话默认权限"
      data-testid="composer-default-permission"
      data-compose-arrow-scope
    >
      {PERMISSIONS.map(({ id, title, detail }) => (
        <button
          type="button"
          data-compose-menu-item
          data-testid="composer-permission-option"
          data-value={id}
          ref={current === id ? selected : undefined}
          data-compose-autofocus={current === id || undefined}
          aria-pressed={current === id}
          aria-disabled={waiting || undefined}
          className="compose-choice-row"
          key={id}
          onClick={() => {
            if (!waiting && current !== id) onChoose(id);
          }}
        >
          <span className="compose-choice-copy">
            <b>{title}</b>
            <small>{detail}</small>
          </span>
          {current === id && <Icon n="check" size={15} />}
        </button>
      ))}
    </div>
  );
}
