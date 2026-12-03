import {
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { Item } from "./session";
import {
  projectTurnWork,
  activityHintLabel,
  elapsedLabel,
  type ActivityHint,
} from "./activity";
import { useI18n } from "./i18n";
import "./activity.css";

export function ActivityRows({
  items,
  first,
  render,
  activeTurnKey,
}: {
  items: Item[];
  first: number;
  render: (item: Item, hideElapsed?: boolean) => ReactNode;
  activeTurnKey?: string;
}) {
  const rows = useMemo(() => projectTurnWork(items, first), [items, first]);
  const elapsedInHeader = new Set(
    rows.flatMap((row) =>
      row.turnKey && row.elapsedMs !== undefined ? [row.turnKey] : [],
    ),
  );
  return rows.map((row) => {
    const renderItems = (items: Item[]) =>
      items.map((item) =>
        render(item, !!item.turnKey && elapsedInHeader.has(item.turnKey)),
      );
    if (!row.turnKey)
      return (
        <div key={row.groups[0].id}>{renderItems(row.groups[0].items)}</div>
      );
    const firstGroup = row.groups[0];
    return (
      <WorkGroup
        key={row.turnKey}
        active={row.turnKey === activeTurnKey}
        count={row.count}
        elapsedMs={row.elapsedMs}
        collapsible={row.groups.some((g) => g.activity)}
        initialContent={
          firstGroup.activity ? renderItems(firstGroup.items) : null
        }
        tail={row.groups.slice(firstGroup.activity ? 1 : 0).map((g) => ({
          id: g.id,
          collapsible: g.activity,
          children: renderItems(g.items),
        }))}
      />
    );
  });
}

function WorkGroup({
  active,
  count,
  elapsedMs,
  collapsible,
  initialContent,
  tail,
}: {
  active: boolean;
  count: number;
  elapsedMs?: number;
  collapsible: boolean;
  initialContent: ReactNode;
  tail: { id: string; collapsible: boolean; children: ReactNode }[];
}) {
  const t = useI18n();
  const scope = useRef<HTMLDivElement>(null);
  const ref = useRef<HTMLDetailsElement>(null);
  const manual = useRef<boolean | null>(null);
  const [open, setOpen] = useState(active);
  const id = useId();

  useLayoutEffect(() => {
    const box = ref.current;
    const wrapper = scope.current;
    if (!box || !wrapper || manual.current !== null || open === active) return;
    const timeline = box.closest<HTMLElement>(".timeline");
    const selection = box.ownerDocument.getSelection();
    const area = timeline?.getBoundingClientRect();
    const readingBack =
      !!timeline &&
      timeline.scrollHeight - timeline.scrollTop - timeline.clientHeight >= 80;
    const controlled = [
      box,
      ...wrapper.querySelectorAll(":scope > .turn-work-continuation"),
    ];
    const keepOpen = controlled.some((piece) => {
      const r = piece.getBoundingClientRect();
      return (
        piece.contains(box.ownerDocument.activeElement) ||
        (!!selection &&
          !selection.isCollapsed &&
          (piece.contains(selection.anchorNode) ||
            piece.contains(selection.focusNode))) ||
        (readingBack && !!area && r.bottom > area.top && r.top < area.bottom)
      );
    });
    if (!active && keepOpen) {
      manual.current = true;
      return;
    }
    const above = !!area && wrapper.getBoundingClientRect().bottom <= area.top;
    const priorHeight = wrapper.offsetHeight;
    box.open = active;
    if (timeline && above)
      timeline.scrollTop += wrapper.offsetHeight - priorHeight;
    setOpen(active);
  }, [active, open]);

  const label = active
    ? t("正在处理", "Working", "正在處理")
    : elapsedMs !== undefined
      ? elapsedLabel(elapsedMs, t)
      : t("工作过程", "Work process", "工作過程");
  const title = (
    <>
      <span>{label}</span>
      {collapsible && (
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
      )}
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
    </>
  );
  return (
    <div ref={scope} className="turn-work-scope">
      {collapsible ? (
        <details
          ref={ref}
          className="turn-work"
          data-active={active ? "true" : undefined}
          open={open}
          onToggle={(event) => {
            const next = event.currentTarget.open;
            if (next !== open) {
              manual.current = next;
              setOpen(next);
            }
          }}
        >
          <summary
            aria-controls={[
              ...(initialContent ? [id + "-first"] : []),
              ...tail.flatMap((g, i) => (g.collapsible ? [id + "-" + i] : [])),
            ].join(" ")}
            onClick={(event) => {
              event.preventDefault();
              manual.current = !open;
              setOpen(!open);
            }}
          >
            {title}
          </summary>
          {initialContent && (
            <div id={id + "-first"} className="turn-work-content">
              {initialContent}
            </div>
          )}
        </details>
      ) : active || elapsedMs !== undefined ? (
        <div className="turn-work-static">{title}</div>
      ) : null}
      {tail.map((group, i) =>
        group.collapsible ? (
          <div
            key={group.id}
            id={id + "-" + i}
            className="turn-work-continuation"
          >
            {group.children}
          </div>
        ) : (
          <div key={group.id}>{group.children}</div>
        ),
      )}
    </div>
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
