import { useEffect, useRef, useState } from "react";
import type { BrowserPreviewEvent } from "../shared";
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
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const toggle = useRef<() => void>(() => {});
  const visit = useRef(0);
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
    void window.clew
      .browserAnnotation(id, "start", number)
      .then((ok) => {
        if (visit.current !== rev) return;
        if (!ok)
          setProblem(
            t(
              "当前页面还不能点选。",
              "This page cannot be picked right now.",
              "目前頁面還不能點選。",
            ),
          );
        setActive(ok);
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
        if (event.reset) {
          ++visit.current;
          setDrafts([]);
          setOpen(false);
          setProblem("");
        }
      }
      if (event.kind === "annotation-pick") {
        if (!event.selection) {
          setProblem(
            t(
              "该元素或页面不可取用。",
              "This element or page cannot be shared.",
              "該元素或頁面不可取用。",
            ),
          );
          return;
        }
        setDrafts((old) => [...old, { ...event.selection!, note: "" }]);
        setOpen(true);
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
      !selected.length ||
      selected.some((d) => !d.note.trim())
    )
      return;
    const rev = visit.current;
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
      if (selected.length === drafts.length) setOpen(false);
    } catch {
      if (visit.current === rev)
        setProblem(
          t(
            "无法加入当前对话，批注已保留。",
            "Could not add the annotations. Your drafts are still here.",
            "無法加入目前對話，批註已保留。",
          ),
        );
    } finally {
      setBusy(false);
    }
  }
  const hint = t(
    "点选网页元素以提问或请求修改 · Ctrl+Shift+.",
    "Point at a page element to ask a question or request a change · Ctrl+Shift+.",
    "點選網頁元素以提問或請求修改 · Ctrl+Shift+.",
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
  const drawerButton = (
    <button
      className="browser-annotation-drawer-button"
      type="button"
      aria-label={t("批注草稿", "Annotation drafts", "批註草稿")}
      title={t("批注草稿", "Annotation drafts", "批註草稿")}
      aria-expanded={open}
      disabled={!drafts.length}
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
      {!!drafts.length && <b>{drafts.length}</b>}
    </button>
  );
  const panel = (
    <>
      {active && (
        <div className="browser-preview-status" role="status">
          {t(
            "点选元素 · ↑ 父级 / ↓ 子级 · Esc 退出",
            "Pick an element · ↑ parent / ↓ child · Esc to exit",
            "點選元素 · ↑ 父層 / ↓ 子層 · Esc 退出",
          )}
        </div>
      )}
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
              <label>
                #{d.number} <code>{d.anchor.selector}</code>
                <textarea
                  maxLength={600}
                  value={d.note}
                  placeholder={t(
                    "写一句修改意见",
                    "Write a note",
                    "寫一句修改意見",
                  )}
                  onChange={(e) =>
                    setDrafts((old) =>
                      old.map((row) =>
                        row.number === d.number
                          ? { ...row, note: e.target.value }
                          : row,
                      ),
                    )
                  }
                />
              </label>
              {d.image && (
                <img
                  className="browser-annotation-thumb"
                  alt={t("带框截图", "Marked screenshot", "帶框截圖")}
                  src={"data:image/png;base64," + d.image}
                />
              )}
              {d.imageUnavailable && (
                <p>
                  {t(
                    "此页面不允许附图。加入对话时只附安全的文字。",
                    "This page cannot supply an image. Only safe text will be added.",
                    "此頁面不允許附圖。加入對話時只附安全的文字。",
                  )}
                </p>
              )}
              <div className="browser-annotation-actions">
                <button
                  type="button"
                  disabled={busy || !d.note.trim()}
                  onClick={() => void send([d])}
                >
                  {t("加入对话", "Add to chat", "加入對話")}
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    setDrafts((old) =>
                      old.filter((row) => row.number !== d.number),
                    )
                  }
                >
                  {t("删除", "Delete", "刪除")}
                </button>
              </div>
            </section>
          ))}
          <div className="browser-annotation-actions">
            <button
              type="button"
              disabled={busy || drafts.some((d) => !d.note.trim())}
              onClick={() => void send(drafts)}
            >
              {t("全部加入对话", "Add all to chat", "全部加入對話")}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setDrafts([]);
                setOpen(false);
              }}
            >
              {t("清空", "Clear", "清空")}
            </button>
          </div>
        </div>
      )}
    </>
  );
  return { pickButton, drawerButton, panel };
}
