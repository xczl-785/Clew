import {
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { Item } from "./session";
import { projectTurnWork, elapsedLabel } from "./activity";
import { useI18n } from "./i18n";
import { ChevronRight } from "lucide-react";
import { Disclosure, DisclosureTrigger, DisclosureContent, cn } from "./ui";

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
  const ref = useRef<HTMLDivElement>(null);
  const manual = useRef<boolean | null>(null);
  const [open, setOpen] = useState(active);
  const id = useId();
  const pendingAnchor = useRef<{
    timeline: HTMLElement;
    height: number;
  } | null>(null);
  useLayoutEffect(() => {
    const anchor = pendingAnchor.current;
    if (anchor && scope.current) {
      anchor.timeline.scrollTop += scope.current.offsetHeight - anchor.height;
      pendingAnchor.current = null;
    }
  }, [open]);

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
    if (timeline && above)
      pendingAnchor.current = { timeline, height: priorHeight };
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
        <ChevronRight
          className="turn-work-chevron shrink-0 group-data-[state=open]:rotate-90"
          size={12}
          strokeWidth={1.6}
          aria-hidden="true"
        />
      )}
      {count > 0 && (
        <small className="mx-[3px] whitespace-nowrap text-[11px] font-normal">
          {t(
            `${count} 项操作`,
            `${count} ${count === 1 ? "operation" : "operations"}`,
            `${count} 項操作`,
          )}
        </small>
      )}
      <span
        className="turn-work-rule ms-1 h-px min-w-3 flex-1 bg-workbench-rule"
        aria-hidden="true"
      />
    </>
  );
  return (
    <div ref={scope} className="turn-work-scope">
      {collapsible ? (
        <Disclosure
          ref={ref}
          className="turn-work my-3 min-w-0 [.transcript_&]:mt-[18px] [.transcript_&]:mb-4"
          data-active={active ? "true" : undefined}
          open={open}
          onOpenChange={(next) => {
            manual.current = next;
            setOpen(next);
          }}
        >
          <DisclosureTrigger
            asChild
            className="flex min-h-[30px] w-full items-center gap-[7px] border-0 bg-transparent p-0 py-1 text-xs font-normal leading-[18px] text-muted hover:bg-transparent hover:text-primary focus-visible:outline-2 focus-visible:outline-offset-[3px] focus-visible:outline-workbench-focus"
            aria-controls={[
              ...(initialContent ? [id + "-first"] : []),
              ...tail.flatMap((g, i) => (g.collapsible ? [id + "-" + i] : [])),
            ].join(" ")}
          >
            <button type="button">{title}</button>
          </DisclosureTrigger>
          {initialContent && (
            <DisclosureContent
              forceMount
              id={id + "-first"}
              className="turn-work-content min-w-0 border-0 p-0 data-[state=closed]:hidden"
            >
              {initialContent}
            </DisclosureContent>
          )}
        </Disclosure>
      ) : active || elapsedMs !== undefined ? (
        <div className="turn-work-static mt-[18px] mb-4 flex min-h-[30px] items-center gap-[7px] py-1 text-xs leading-[18px] text-muted">
          {title}
        </div>
      ) : null}
      {tail.map((group, i) =>
        group.collapsible ? (
          <div
            key={group.id}
            id={id + "-" + i}
            className={cn("turn-work-continuation", open ? "block" : "hidden")}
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
