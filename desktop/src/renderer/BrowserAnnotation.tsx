import { useEffect, useRef, useState } from "react";
import type { BrowserAnnotationRefusal, BrowserPreviewEvent } from "../shared";
import { useI18n } from "./i18n";
import { MousePointer2 } from "lucide-react";
import { Button } from "./ui";

/** The workbench binds the native source once; it owns draft attachment relations. */
export type AnnotationDelivery = {
  bind: (browser: string) => void;
  finish: () => void;
};

export function useBrowserAnnotation(
  id: string,
  eligible: boolean,
  delivery?: AnnotationDelivery,
) {
  const t = useI18n();
  const [active, setActive] = useState(false);
  const [editing, setEditing] = useState(false);
  const [problem, setProblem] = useState("");
  const current = useRef(delivery);
  current.current = delivery;
  const pending = useRef(false);
  const toggle = useRef(() => {});
  const explain = (reason: BrowserAnnotationRefusal) => {
    if (reason === "private_traffic")
      return t(
        "此页流量受保护，不能采集批注。",
        "This page has protected traffic and cannot be annotated.",
        "此頁流量受保護，無法擷取批註。",
      );
    if (reason === "element_restricted")
      return t(
        "这个元素不适合采集，请试试其他元素。",
        "This element cannot be collected. Try another.",
        "這個元素不適合擷取，請試試其他元素。",
      );
    if (reason === "viewport_too_small")
      return t(
        "面板空间不足，请放大后重试。",
        "Enlarge the panel and try again.",
        "面板空間不足，請放大後重試。",
      );
    if (reason === "busy")
      return t(
        "有网页操作尚未结束，请稍后重试。",
        "Another page action is in progress.",
        "有網頁操作尚未結束，請稍後重試。",
      );
    return t(
      "当前页面暂时无法批注，请确认页面已显示并加载完毕。",
      "Show the page and wait for it to finish loading before annotating.",
      "目前網頁暫時無法批註，請確認網頁已顯示並載入完畢。",
    );
  };
  toggle.current = () => {
    if (!eligible || !current.current || pending.current || editing) return;
    pending.current = true;
    setProblem("");
    void window.clew
      .browserAnnotation(id, active ? "stop" : "start", 1)
      .then((result) => {
        if (!result.ok) setProblem(explain(result.reason));
      })
      .catch(() => setProblem(explain("busy")))
      .finally(() => {
        pending.current = false;
      });
  };
  useEffect(() => {
    current.current?.bind(id);
    return window.clew.onBrowserPreview((event: BrowserPreviewEvent) => {
      if (event.id !== id) return;
      if (event.kind === "annotation-shortcut") toggle.current();
      if (event.kind === "annotation") setActive(event.active);
      if (event.kind === "annotation-drafts") {
        setActive(event.active);
        setEditing(event.editing);
      }
      if (event.kind === "annotation-finish") current.current?.finish();
      if (event.kind === "annotation-pick" && event.reason)
        setProblem(explain(event.reason));
    });
  }, [id, t]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.isComposing || !event.isTrusted) return;
      if (event.ctrlKey && event.shiftKey && event.code === "Period") {
        event.preventDefault();
        toggle.current();
      } else if (active && !editing && event.key === "Escape") {
        event.preventDefault();
        void window.clew.browserAnnotation(id, "stop");
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [id, active, editing]);
  const pickButton = (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      className="browser-ask-clew gap-[5px] rounded-full border-workbench-rule px-[7px] text-workbench-text aria-pressed:border-accent aria-pressed:bg-active aria-pressed:[&_svg]:text-accent"
      aria-label={t("询问 Clew", "Ask Clew", "詢問 Clew")}
      aria-pressed={active || editing}
      disabled={!eligible || !delivery || editing}
      title={t(
        "点选网页元素 · Ctrl+Shift+.",
        "Pick a page element · Ctrl+Shift+.",
        "點選網頁元素 · Ctrl+Shift+.",
      )}
      onClick={() => toggle.current()}
    >
      <MousePointer2 aria-hidden="true" size={16} />
      <span>{t("批注", "Annotate", "批註")}</span>
    </Button>
  );
  const panel = problem ? (
    <div className="browser-preview-status" role="alert">
      {problem}
    </div>
  ) : null;
  return { pickButton, drawerButton: null, panel };
}
