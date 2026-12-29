import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

import {
  FIND_ROW,
  findWorkOwner,
  cycleFind,
  normalizeFind,
  retainFind,
  sameKeys,
  scanConversation,
  type VisibleHit,
} from "./conversation-find-model";
import { Search, ChevronUp, ChevronDown, X } from "lucide-react";
import { Input, IconButton } from "./ui";
import { useExecutionText } from "./execution-copy";
import { useI18n } from "./i18n";

const HIGHLIGHT = "cba-thread-find";
type ScrollArea = { current: HTMLDivElement | null };

export function scrollToFindHit(timeline: HTMLDivElement, hit: VisibleHit) {
  const owner = findWorkOwner(hit.row);
  if (owner?.dataset.state === "closed") {
    owner
      .querySelector<HTMLButtonElement>(
        ':scope > [data-ui="disclosure-trigger"]',
      )
      ?.click();
    requestAnimationFrame(() => {
      if (hit.row.isConnected && owner.dataset.state === "open")
        scrollToFindHit(timeline, hit);
    });
    return;
  }
  const block = hit.range.startContainer.parentElement?.closest(
    "pre,.markdown-table",
  );
  if (block instanceof HTMLElement && block.scrollWidth > block.clientWidth) {
    const rect = hit.range.getBoundingClientRect(),
      parent = block.getBoundingClientRect();
    if (rect.left < parent.left || rect.right > parent.right)
      block.scrollLeft += rect.left - parent.left - 24;
  }
  const rect = hit.range.getBoundingClientRect();
  const area = timeline.getBoundingClientRect();
  // Do not scroll the application window or move keyboard focus out of find.
  timeline.scrollTop += rect.top - area.top - Math.min(area.height * 0.34, 140);
}

export function useConversationFind(
  timeline: ScrollArea,
  enabled: boolean,
  blocked: boolean,
  pin: () => void,
  prepare: () => void,
) {
  const [open, setOpen] = useState(false),
    [query, setQuery] = useState(""),
    [keys, setKeys] = useState<string[]>([]),
    [current, setCurrent] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null),
    toggle = useRef<HTMLButtonElement>(null);
  const pinned = useRef(false);
  const anchor = useRef<string | null>(null),
    cache = useRef<VisibleHit[]>([]);
  const previousText = useRef("");
  const origin = useRef<HTMLElement | null>(null);
  const frameRequest = useRef(0);
  const actions = useRef({ pin, prepare });
  actions.current = { pin, prepare };
  useEffect(() => () => cancelAnimationFrame(frameRequest.current), []);

  const paint = useCallback((hit: VisibleHit | undefined) => {
    if (!CSS.highlights) return;
    if (hit) CSS.highlights.set(HIGHLIGHT, new Highlight(hit.range));
    else CSS.highlights.delete(HIGHLIGHT);
  }, []);

  const navigate = useCallback(
    (hit: VisibleHit) => {
      if (!timeline.current) return;
      pinned.current = true;
      actions.current.pin();
      scrollToFindHit(timeline.current, hit);
    },
    [timeline],
  );

  const close = useCallback(() => {
    setOpen(false);
    paint(undefined);
    pinned.current = false;
    setQuery("");
    const prior = origin.current;
    origin.current = null;
    cancelAnimationFrame(frameRequest.current);
    frameRequest.current = requestAnimationFrame(() => {
      if (
        prior?.isConnected &&
        !prior.closest("[hidden]") &&
        prior.getClientRects().length
      )
        prior.focus({ preventScroll: true });
      else toggle.current?.focus({ preventScroll: true });
    });
  }, [paint]);

  const show = useCallback(() => {
    if (!input.current && document.activeElement instanceof HTMLElement)
      origin.current = document.activeElement;
    actions.current.prepare();
    setOpen(true);
    cancelAnimationFrame(frameRequest.current);
    frameRequest.current = requestAnimationFrame(() => {
      input.current?.focus({ preventScroll: true });
      input.current?.select();
    });
  }, []);

  useEffect(() => {
    if (!enabled || blocked) return;
    const shortcuts = (event: KeyboardEvent) => {
      if (
        event.isComposing ||
        event.keyCode === 229 ||
        event.defaultPrevented ||
        event.shiftKey ||
        event.altKey ||
        !(event.metaKey || event.ctrlKey) ||
        event.key.toLowerCase() !== "f" ||
        document.querySelector(
          'dialog[open], [data-ui="dialog-content"][data-state="open"]',
        )
      )
        return;
      event.preventDefault();
      show();
    };
    window.addEventListener("keydown", shortcuts);
    return () => window.removeEventListener("keydown", shortcuts);
  }, [show, enabled, blocked]);

  // Selected rows and matching text are based on a scan of actual visible presentation.
  // Re-scan on memoized Markdown/stream changes, without following a growing preview.
  useLayoutEffect(() => {
    const surface = timeline.current;
    const text = normalizeFind(query);
    if (!enabled || !open || !surface || !text) {
      previousText.current = "";
      anchor.current = null;
      cache.current = [];
      setKeys((old) => (old.length ? [] : old));
      setCurrent(null);
      paint(undefined);
      return;
    }
    let raf = 0;
    const rows = new WeakMap<HTMLElement, Range | null>();
    const update = () => {
      raf = 0;
      const matches = scanConversation(surface, text, rows);
      cache.current = matches;
      const nextKeys = matches.map(({ id }) => id);
      const chosenBefore = anchor.current;
      const changed = previousText.current !== text;
      const id = retainFind(nextKeys, changed ? null : anchor.current);
      previousText.current = text;
      const hit = matches.find((m) => m.id === id);
      anchor.current = id;
      setKeys((old) => (sameKeys(old, nextKeys) ? old : nextKeys));
      setCurrent(id);
      paint(hit);
      if (hit && (changed || id !== chosenBefore)) navigate(hit);
    };
    update();
    const observer = new MutationObserver((records) => {
      for (const { target } of records) {
        const el = target instanceof Element ? target : target.parentElement;
        const row = el?.closest<HTMLElement>(FIND_ROW);
        if (row) rows.delete(row);
        else if (el instanceof HTMLElement && el.matches(".turn-work"))
          for (const child of (
            el.closest(".turn-work-scope") ?? el
          ).querySelectorAll<HTMLElement>(FIND_ROW))
            rows.delete(child);
      }
      if (!raf) raf = window.requestAnimationFrame(update);
    });
    observer.observe(surface, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["open", "data-state"],
    });
    return () => {
      observer.disconnect();
      window.cancelAnimationFrame(raf);
      paint(undefined);
    };
  }, [open, query, timeline, navigate, paint, enabled]);

  const step = (delta: 1 | -1) => {
    const id = cycleFind(
      cache.current.map((h) => h.id),
      anchor.current,
      delta,
    );
    const hit = cache.current.find((h) => h.id === id && h.row.isConnected);
    if (!hit) return;
    anchor.current = hit.id;
    setCurrent(hit.id);
    paint(hit);
    navigate(hit);
    input.current?.focus({ preventScroll: true });
  };

  return {
    open: enabled && open,
    query,
    setQuery,
    input,
    toggle,
    show,
    close,
    step,
    current,
    keys,
    pinned,
  };
}

type Find = ReturnType<typeof useConversationFind>;
export function ConversationFindBar({
  find,
  older,
  historyBusy,
  load,
  latest,
}: {
  find: Find;
  older: boolean;
  historyBusy: boolean;
  load: () => void;
  latest: () => void;
}) {
  const tx = useExecutionText();
  const t = useI18n();
  const activeIndex = find.current ? find.keys.indexOf(find.current) + 1 : 0;
  const hasQuery = !!normalizeFind(find.query);
  return (
    <section
      className="thread-find shrink-0 border-b border-solid border-subtle bg-raised px-[15px] pt-2 pb-1.5 [@media(max-width:750px)]:px-2.5 [@media(max-width:750px)]:pt-[5px] [@media(max-width:750px)]:pb-[3px]"
      id="thread-find-bar"
      aria-label={tx("在当前对话查找")}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229)
          return;
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          find.close();
        }
      }}
    >
      <div className="thread-find-top mx-auto flex w-full max-w-[710px] items-center gap-[5px] [@media(max-width:750px)]:gap-1">
        <label className="flex min-w-[65px] flex-1 items-center gap-1.5 rounded-control border border-solid border-control bg-canvas px-2 py-[3px] text-muted focus-within:outline-2 focus-within:outline-offset-1 focus-within:outline-focus">
          <Search size={15} aria-hidden="true" />
          <Input
            className="h-auto border-0 bg-canvas p-0 text-sm outline-none focus-visible:ring-0 focus-visible:outline-none"
            ref={find.input}
            data-testid="thread-find-input"
            aria-label={tx("查找当前对话")}
            placeholder={tx("查找当前对话")}
            maxLength={512}
            enterKeyHint="search"
            value={find.query}
            onChange={(e) => find.setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229)
                return;
              if (["Enter", "ArrowUp", "ArrowDown"].includes(e.key)) {
                e.preventDefault();
                find.step(
                  e.key === "ArrowUp" || (e.shiftKey && e.key === "Enter")
                    ? -1
                    : 1,
                );
              }
            }}
          />
        </label>
        <output
          data-testid="thread-find-count"
          aria-live="polite"
          aria-atomic="true"
          className="thread-find-count min-w-[47px] whitespace-nowrap text-center text-xs tabular-nums text-muted"
        >
          {!hasQuery
            ? ""
            : find.keys.length
              ? t(
                  `${activeIndex} / ${find.keys.length} 条`,
                  `${activeIndex} / ${find.keys.length}`,
                  `${activeIndex} / ${find.keys.length} 條`,
                )
              : tx("无匹配")}
        </output>
        <IconButton
          type="button"
          className="ib thread-find-up h-7 w-7 [@media(max-width:750px)]:h-[26px] [@media(max-width:750px)]:w-6"
          aria-label={tx("上一条匹配")}
          title={tx("上一条匹配（Shift + Enter）")}
          data-testid="thread-find-prev"
          disabled={!find.keys.length}
          onClick={() => find.step(-1)}
        >
          <ChevronUp size={15} aria-hidden="true" />
        </IconButton>
        <IconButton
          type="button"
          className="ib h-7 w-7 [@media(max-width:750px)]:h-[26px] [@media(max-width:750px)]:w-6"
          aria-label={tx("下一条匹配")}
          title={tx("下一条匹配（Enter）")}
          data-testid="thread-find-next"
          disabled={!find.keys.length}
          onClick={() => find.step(1)}
        >
          <ChevronDown size={15} aria-hidden="true" />
        </IconButton>
        <IconButton
          type="button"
          className="ib h-7 w-7 [@media(max-width:750px)]:h-[26px] [@media(max-width:750px)]:w-6"
          data-testid="thread-find-close"
          aria-label={tx("关闭当前对话查找")}
          title={tx("关闭（Esc）")}
          onClick={find.close}
        >
          <X size={15} aria-hidden="true" />
        </IconButton>
      </div>
      <div className="thread-find-foot mx-auto flex min-h-[23px] w-full max-w-[710px] flex-wrap items-center gap-[5px] text-[11px] text-muted [@media(max-width:750px)]:leading-[1.3]">
        <span
          className="flex-1 [@media(max-width:750px)]:min-w-[138px]"
          data-testid="thread-find-scope"
        >
          {tx("仅搜当前已显示内容；工具只搜标题。")}
        </span>
        {older && (
          <button
            type="button"
            className="link whitespace-nowrap text-[11px] text-muted hover:text-primary"
            data-testid="thread-find-load-more"
            disabled={historyBusy}
            onClick={() => {
              load();
              find.input.current?.focus({ preventScroll: true });
            }}
          >
            {historyBusy ? tx("正在读取…") : tx("查更早记录")}
          </button>
        )}
        <button
          type="button"
          className="link whitespace-nowrap text-[11px] text-muted hover:text-primary"
          data-testid="thread-jump-latest"
          onClick={latest}
        >
          {tx("回到最新")}
        </button>
      </div>
    </section>
  );
}
