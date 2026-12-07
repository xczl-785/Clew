import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useConversationFind } from "./conversation-find";

type TranscriptAnchor = {
  top: number;
  height: number;
  element?: HTMLElement;
  offset?: number;
};

function transcriptSelection(box: HTMLElement) {
  const selection = box.ownerDocument.getSelection();
  return (
    !!selection &&
    !selection.isCollapsed &&
    (box.contains(selection.anchorNode) || box.contains(selection.focusNode))
  );
}

function captureTranscriptAnchor(box: HTMLElement): TranscriptAnchor {
  const viewport = box.getBoundingClientRect();
  const isVisible = (row: HTMLElement) => {
    const bounds = row.getBoundingClientRect();
    return bounds.bottom > viewport.top && bounds.top < viewport.bottom;
  };
  const match = box.querySelector<HTMLElement>(
    '[data-conversation-find-active="true"]',
  );
  const element =
    match && isVisible(match)
      ? match
      : Array.from(
          box.querySelectorAll<HTMLElement>("[data-transcript-entry]"),
        ).find(isVisible);
  return {
    top: box.scrollTop,
    height: box.scrollHeight,
    element,
    offset: element
      ? element.getBoundingClientRect().top - viewport.top
      : undefined,
  };
}

/** Owns only the mounted timeline's position and find/selection lifecycle. */
export function useTranscriptViewport({
  viewKey,
  empty,
  count,
  preview,
  process,
  activePhase,
  historyBusy,
  hasOlderPage,
  prev,
  findBlocked,
  prepareFind,
}: {
  viewKey?: string;
  empty: boolean;
  count: number;
  preview: string;
  process: string;
  activePhase: string | null;
  historyBusy: boolean;
  hasOlderPage: boolean;
  prev: () => void;
  findBlocked: boolean;
  prepareFind: () => void;
}) {
  const [visible, setVisible] = useState(64);
  const near = useRef(true);
  const sc = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const pinnedFirst = useRef<number | null>(null);
  const beforeLoad = useRef<TranscriptAnchor | null>(null);
  const normalFirst = Math.max(0, count - visible);
  const baseFirst = Math.min(normalFirst, pinnedFirst.current ?? normalFirst);
  const find = useConversationFind(
    sc,
    !empty,
    findBlocked,
    () => {
      near.current = false;
      pinnedFirst.current = baseFirst;
    },
    prepareFind,
  );
  const jumpLatest = () => {
    beforeLoad.current = null;
    find.pinned.current = false;
    near.current = true;
    pinnedFirst.current = null;
    if (sc.current) sc.current.scrollTop = sc.current.scrollHeight;
  };
  const older = baseFirst > 0 || hasOlderPage;
  const loadOlder = () => {
    if (historyBusy || !older) return;
    if (sc.current) beforeLoad.current = captureTranscriptAnchor(sc.current);
    near.current = false;
    pinnedFirst.current = baseFirst;
    setVisible((value) => Math.max(value + 64, count - baseFirst + 64));
    if (baseFirst === 0) prev();
  };
  useLayoutEffect(() => {
    const box = sc.current;
    if (!box) return;
    const anchor = beforeLoad.current;
    if (anchor && !historyBusy) {
      beforeLoad.current = null;
      const { top, height, element, offset } = anchor;
      // The whole-height delta can include streaming appended *after* the
      // viewport while an earlier page was loading. Use the same surviving
      // visible entry first; retain height compensation only as fallback.
      if (element && box.contains(element) && offset !== undefined)
        box.scrollTop +=
          element.getBoundingClientRect().top -
          box.getBoundingClientRect().top -
          offset;
      else box.scrollTop = top + (box.scrollHeight - height);
    } else if (near.current && !transcriptSelection(box)) {
      box.scrollTop = box.scrollHeight;
    }
  }, [count, preview, process, activePhase, visible, historyBusy, viewKey]);
  useEffect(() => {
    const box = content.current;
    const timeline = sc.current;
    if (!box || !timeline) return;
    // Markdown and the dock can resize without changing the event log.
    const resize = new ResizeObserver(() => {
      if (near.current && !transcriptSelection(timeline))
        timeline.scrollTop = timeline.scrollHeight;
    });
    resize.observe(box);
    resize.observe(timeline);
    return () => resize.disconnect();
  }, [empty]);
  useEffect(() => {
    const timeline = sc.current;
    if (!timeline) return;
    const preserveSelection = () => {
      if (transcriptSelection(timeline)) pinnedFirst.current ??= baseFirst;
      else if (near.current && !find.pinned.current) pinnedFirst.current = null;
    };
    timeline.ownerDocument.addEventListener(
      "selectionchange",
      preserveSelection,
    );
    return () =>
      timeline.ownerDocument.removeEventListener(
        "selectionchange",
        preserveSelection,
      );
  }, [baseFirst, empty, find.pinned]);
  const onTimelineScroll = (a: HTMLDivElement) => {
    if (beforeLoad.current && historyBusy)
      beforeLoad.current = captureTranscriptAnchor(a);
    const atTail =
      !find.pinned.current &&
      a.scrollHeight - a.scrollTop - a.clientHeight < 80;
    near.current = atTail;
    pinnedFirst.current =
      atTail && !transcriptSelection(a)
        ? null
        : (pinnedFirst.current ?? baseFirst);
  };
  return {
    sc,
    content,
    baseFirst,
    find,
    older,
    loadOlder,
    jumpLatest,
    onTimelineScroll,
  };
}
