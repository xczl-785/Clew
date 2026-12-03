import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { Item } from "./session";
import {
  groupActivity,
  activityHintLabel,
  elapsedLabel,
  type ActivityHint,
} from "./activity";
import { useI18n } from "./i18n";
import "./activity.css";

/** Keep only adjacent, explicitly scoped work together. User follow-ups, delivered
 * answers and actionable/error facts stay in the timeline in their original order. */
export function ActivityRows({
  items,
  render,
  activeTurnKey,
}: {
  items: Item[];
  render: (item: Item, hideElapsed?: boolean) => ReactNode;
  activeTurnKey?: string;
}) {
  const groups = groupActivity(items);
  const elapsed = new Map<string, number>();
  const lastWork = new Map<string, string>();
  for (const item of items)
    if (
      item.kind === "assistant" &&
      item.turnKey &&
      item.elapsedMs !== undefined
    )
      elapsed.set(item.turnKey, item.elapsedMs);
  for (const group of groups)
    if (group.activity && group.turnKey) lastWork.set(group.turnKey, group.id);
  return groups.map((group) =>
    group.activity ? (
      <WorkGroup
        key={group.id}
        active={group.turnKey === activeTurnKey}
        count={group.items.filter((item) => item.kind === "tool").length}
        elapsedMs={
          group.turnKey && lastWork.get(group.turnKey) === group.id
            ? elapsed.get(group.turnKey)
            : undefined
        }
      >
        {group.items.map((item) => render(item))}
      </WorkGroup>
    ) : (
      <div key={group.id}>
        {group.items.map((item) =>
          render(
            item,
            !!item.turnKey &&
              lastWork.has(item.turnKey) &&
              elapsed.has(item.turnKey),
          ),
        )}
      </div>
    ),
  );
}

function WorkGroup({
  active,
  count,
  elapsedMs,
  children,
}: {
  active: boolean;
  count: number;
  elapsedMs?: number;
  children: ReactNode;
}) {
  const t = useI18n();
  const ref = useRef<HTMLDetailsElement>(null);
  const manual = useRef<boolean | null>(null);
  const [open, setOpen] = useState(active);
  useLayoutEffect(() => {
    const box = ref.current;
    if (!box || manual.current !== null || open === active) return;
    const timeline = box.closest<HTMLElement>(".timeline");
    const selection = box.ownerDocument.getSelection();
    const selecting =
      !!selection &&
      !selection.isCollapsed &&
      (box.contains(selection.anchorNode) || box.contains(selection.focusNode));
    const focused = box.contains(box.ownerDocument.activeElement);
    const area = timeline?.getBoundingClientRect();
    const rect = box.getBoundingClientRect();
    const reading =
      !!timeline &&
      !!area &&
      timeline.scrollHeight - timeline.scrollTop - timeline.clientHeight >=
        80 &&
      rect.bottom > area.top &&
      rect.top < area.bottom;
    // Finishing should not remove text currently being read/selected or a focused
    // command. Explicit disclosure choices also survive subsequent live events.
    if (!active && (selecting || focused || reading)) {
      manual.current = true;
      return;
    }
    const above = !!area && rect.bottom <= area.top;
    const priorHeight = box.offsetHeight;
    box.open = active;
    if (timeline && above) timeline.scrollTop += box.offsetHeight - priorHeight;
    setOpen(active);
  }, [active, open]);
  return (
    <details
      ref={ref}
      className="turn-work"
      data-active={active ? "true" : undefined}
      open={open}
      onToggle={(event) => {
        // Find may reveal a folded group without activating its summary.
        const next = event.currentTarget.open;
        if (next !== open) {
          manual.current = next;
          setOpen(next);
        }
      }}
    >
      <summary
        onClick={(event) => {
          event.preventDefault();
          manual.current = !open;
          setOpen(!open);
        }}
      >
        <span>
          {active
            ? t("正在处理", "Working", "正在處理")
            : elapsedMs !== undefined
              ? elapsedLabel(elapsedMs, t)
              : t("工作过程", "Work process", "工作過程")}
        </span>
        <svg
          className="turn-work-chevron"
          width="12"
          height="12"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.6"
          aria-hidden="true"
        >
          <path d="m9 5 7 7-7 7" />
        </svg>
        {count > 0 && (
          <small>
            {t(
              `${count} 项操作`,
              `${count} ${count === 1 ? "operation" : "operations"}`,
              `${count} 項操作`,
            )}
          </small>
        )}
        <span className="turn-work-rule" aria-hidden="true" />
      </summary>
      <div className="turn-work-content">{children}</div>
    </details>
  );
}

export function RuntimeActivityHint({ hint }: { hint: ActivityHint }) {
  const t = useI18n();
  return (
    <p className="activity-runtime-hint" role="status">
      {activityHintLabel(hint, t)}
    </p>
  );
}
