import { useEffect, useRef, useState } from "react";
import type { BrowserAnnotationRefusal, BrowserPreviewEvent } from "../shared";
import { useI18n } from "./i18n";
import {
  annotationImage,
  annotationText,
  type BrowserAnnotationDraft,
} from "./browser-annotation-delivery";

export type AnnotationDelivery = (
  text: string,
  file: File | undefined,
  valid: () => boolean,
) => Promise<boolean>;

export function useBrowserAnnotation(
  id: string,
  eligible: boolean,
  deliver?: AnnotationDelivery,
) {
  const t = useI18n();
  const [active, setActive] = useState(false);
  const [drafts, setDrafts] = useState<BrowserAnnotationDraft[]>([]);
  const [open, setOpen] = useState(false);
  const [problem, setProblem] = useState("");
  const [queued, setQueued] = useState(false);
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const sending = useRef(false);
  const toggle = useRef<() => void>(() => {});
  const visit = useRef(0);
  const explain = (reason: BrowserAnnotationRefusal) => {
    switch (reason) {
      case "loading":
        return t(
          "网页仍在加载，请稍后再点。",
          "The page is still loading.",
          "網頁仍在載入，請稍後再點。",
        );
      case "not_presented":
        return t(
          "请先显示此网页，再试一次批注。",
          "Show this page in the panel, then try annotating again.",
          "請先顯示此網頁，再試一次批註。",
        );
      case "viewport_too_small":
        return t(
          "面板空间不足以显示批注输入框。请放大面板后重试。",
          "The panel is too small for the annotation editor. Enlarge it and try again.",
          "面板空間不足以顯示批註輸入框。請放大面板後重試。",
        );
      case "editor_unavailable":
        return t(
          "未能打开批注输入框，请重试。",
          "Could not open the annotation editor. Try again.",
          "未能開啟批註輸入框，請重試。",
        );
      case "private_traffic":
        return t(
          "此页流量受保护，不能采集批注。",
          "This page has protected traffic and cannot be annotated.",
          "此頁流量受保護，無法擷取批註。",
        );
      case "document_unverified":
        return t(
          "当前网页版本无法核实，不能点选。",
          "This page version cannot be verified for picking.",
          "目前網頁版本無法核實，不能點選。",
        );
      case "busy":
        return t(
          "有网页操作尚未结束，请稍后再点。",
          "Another page action is in progress.",
          "有網頁操作尚未結束，請稍後再點。",
        );
      case "element_restricted":
        return t(
          "这个元素不适合采集，请试试其他元素。",
          "This element cannot be collected. Try another.",
          "這個元素不適合擷取，請試試其他元素。",
        );
    }
  };
  const stopped = () => {
    visit.current++;
    setActive(false);
    void window.clew.browserAnnotation?.(id, "stop").catch(() => {});
  };
  toggle.current = () => {
    if (!eligible || pending.current || busy || !deliver) return;
    if (active) {
      stopped();
      return;
    }
    const number = [1, 2, 3, 4, 5].find(
      (i) => !drafts.some((d) => d.number === i),
    );
    if (!number) {
      setOpen(true);
      return;
    }
    const rev = ++visit.current;
    pending.current = true;
    setProblem("");
    setQueued(false);
    void window.clew
      .browserAnnotation(id, "start", number)
      .then((result) => {
        if (visit.current !== rev) return;
        if (!result.ok) setProblem(explain(result.reason));
        setActive(result.ok);
      })
      .catch(() => {
        if (visit.current === rev)
          setProblem(
            t("无法开启点选。", "Could not start picking.", "無法開啟點選。"),
          );
      })
      .finally(() => {
        pending.current = false;
      });
  };
  useEffect(() => {
    const listener = (event: BrowserPreviewEvent) => {
      if (event.id !== id) return;
      if (event.kind === "annotation-shortcut") toggle.current();
      if (event.kind === "annotation") {
        setActive(event.active);
        if (event.active) setProblem("");
        if (event.reset) {
          ++visit.current;
          setDrafts([]);
          setOpen(false);
          setProblem("");
          setQueued(false);
        }
      }
      if (event.kind === "annotation-pick") {
        const selection = event.selection;
        if (!selection || !selection.note) {
          setProblem(explain(event.reason ?? "element_restricted"));
          return;
        }
        const note = selection.note;
        setDrafts((old) =>
          [
            ...old.filter((d) => d.number !== selection.number),
            { ...selection, note },
          ].sort((a, b) => a.number - b.number),
        );
      }
    };
    const off = window.clew.onBrowserPreview(listener);
    return () => {
      off();
      ++visit.current;
      void window.clew.browserAnnotation?.(id, "stop").catch(() => {});
    };
  }, [id, t]);
  useEffect(() => {
    if (eligible) return;
    stopped();
    setDrafts([]);
    setOpen(false);
  }, [id, eligible]);
  const keyAction = useRef<(event: KeyboardEvent) => void>(() => {});
  keyAction.current = (event) => {
    if (!eligible || event.isComposing || !event.isTrusted) return;
    if (active && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      stopped();
    } else if (
      active &&
      (event.key === "ArrowUp" || event.key === "ArrowDown")
    ) {
      // The trusted toolbar may still own keyboard focus after clicking it.
      event.preventDefault();
      event.stopPropagation();
      void window.clew
        .browserAnnotation(id, event.key === "ArrowUp" ? "parent" : "child")
        .catch(() => {});
    } else if (event.ctrlKey && event.shiftKey && event.code === "Period") {
      event.preventDefault();
      toggle.current();
    }
  };
  useEffect(() => {
    const key = (event: KeyboardEvent) => keyAction.current(event);
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);
  async function send(selected: BrowserAnnotationDraft[]) {
    if (
      !deliver ||
      busy ||
      sending.current ||
      !selected.length ||
      selected.some((d) => !d.note.trim())
    )
      return;
    const rev = visit.current;
    sending.current = true;
    setBusy(true);
    setProblem("");
    try {
      const file = await annotationImage(selected);
      if (visit.current !== rev) return;
      const ok = await deliver(
        annotationText(selected),
        file,
        () => visit.current === rev,
      );
      if (visit.current !== rev) return;
      if (!ok) throw Error("annotation_delivery");
      setDrafts((old) =>
        old.filter((d) => !selected.some((s) => s.number === d.number)),
      );
      for (const draft of selected)
        void window.clew
          .browserAnnotation(id, "remove", draft.number)
          .catch(() => {});
      if (selected.length === drafts.length) setOpen(false);
      setQueued(true);
    } catch {
      if (visit.current === rev)
        setProblem(
          t(
            "没有提交发送，批注仍保留。",
            "Could not submit the annotations. Your drafts are still here.",
            "沒有提交傳送，批註仍保留。",
          ),
        );
    } finally {
      sending.current = false;
      setBusy(false);
    }
  }
  const hint = t(
    "点选网页元素 · ↑ 父级 / ↓ 子级 · Esc 退出 · Ctrl+Shift+.",
    "Point at an element · ↑ parent / ↓ child · Esc to exit · Ctrl+Shift+.",
    "點選網頁元素 · ↑ 父層 / ↓ 子層 · Esc 退出 · Ctrl+Shift+.",
  );
  const pickButton = (
    <button
      type="button"
      className="browser-ask-clew"
      aria-label={t("询问 Clew", "Ask Clew", "詢問 Clew")}
      aria-pressed={active}
      title={
        eligible && deliver
          ? hint
          : t(
              "页面加载完毕后可点选批注。",
              "Pick an element after the page is ready.",
              "頁面載入完畢後可點選批註。",
            )
      }
      disabled={!eligible || !deliver || busy}
      onClick={() => toggle.current()}
    >
      <svg
        aria-hidden="true"
        width="16"
        height="16"
        viewBox="0 0 16 16"
        fill="none"
        stroke="currentColor"
      >
        <path d="M3 2l10 6-5 1-2 5z" />
      </svg>
      <span>{t("批注", "Annotate", "批註")}</span>
    </button>
  );
  const noImages = drafts.filter((d) => d.imageUnavailable).length;
  const sendLabel = t(
    `发送 ${drafts.length} 条`,
    `Send ${drafts.length}`,
    `傳送 ${drafts.length} 條`,
  );
  const textOnly = t("无图", "No image", "無圖");
  const drawerButton = (
    <div className="browser-annotation-buttons">
      {queued && (
        <span
          className="browser-annotation-accepted"
          role="status"
          title={t(
            "已提交发送队列",
            "Submitted to the send queue",
            "已提交傳送佇列",
          )}
        >
          ✓
        </span>
      )}
      {!!drafts.length && (
        <button
          type="button"
          className="browser-annotation-send"
          disabled={busy || active || !deliver}
          onClick={() => void send(drafts)}
          title={sendLabel}
          aria-label={sendLabel}
        >
          <span>{sendLabel}</span>
          {!!noImages && (
            <small>
              {noImages} {textOnly}
            </small>
          )}
        </button>
      )}
      <button
        type="button"
        className="browser-annotation-drawer-button"
        aria-label={t("批注草稿", "Annotation drafts", "批註草稿")}
        title={t("管理批注", "Manage annotations", "管理批註")}
        aria-expanded={open}
        disabled={!drafts.length || active || busy}
        onClick={() => setOpen(!open)}
      >
        <svg
          aria-hidden="true"
          width="16"
          height="16"
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
        >
          <path d="M2 3h12v8H7l-3 3v-3H2z" />
          <path d="M4 6h8M4 8h5" />
        </svg>
      </button>
    </div>
  );
  const panel = (
    <>
      {problem && (
        <div className="browser-preview-status" role="alert">
          {problem}
        </div>
      )}
      {open && !!drafts.length && (
        <div
          className="browser-annotation-drafts"
          aria-label={t("批注列表", "Annotation list", "批註清單")}
        >
          {drafts.map((d) => (
            <section key={d.number}>
              <b>#{d.number}</b>
              <span className="browser-annotation-note">{d.note}</span>
              {d.imageUnavailable && <small>{textOnly}</small>}
              <button
                type="button"
                disabled={busy || active}
                onClick={() => {
                  setProblem("");
                  void window.clew
                    .browserAnnotation(id, "edit", d.number, d.note)
                    .then((result) => {
                      if (!result.ok) setProblem(explain(result.reason));
                    })
                    .catch(() => setProblem(explain("busy")));
                }}
              >
                {t("编辑", "Edit", "編輯")}
              </button>
              <button
                type="button"
                disabled={busy || active}
                onClick={() => {
                  void window.clew
                    .browserAnnotation(id, "remove", d.number)
                    .then((result) => {
                      if (result.ok)
                        setDrafts((old) =>
                          old.filter((row) => row.number !== d.number),
                        );
                    })
                    .catch(() => setProblem(explain("busy")));
                }}
              >
                {t("删除", "Delete", "刪除")}
              </button>
            </section>
          ))}
        </div>
      )}
    </>
  );
  return { pickButton, drawerButton, panel };
}
