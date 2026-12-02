import {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type TextareaHTMLAttributes,
} from "react";
import { useI18n } from "./i18n";
import "./composer-paste.css";
import { pasteSummary, shouldFoldPaste } from "./composer-paste";
/** Raw text is always owned by the composer. Folding never serializes tokens,
 * replaces content, intercepts paste or remounts the native undo buffer. */
export const ComposerTextArea = forwardRef<
  HTMLTextAreaElement,
  TextareaHTMLAttributes<HTMLTextAreaElement>
>(function ComposerTextArea(props, ref) {
  const t = useI18n(),
    editor = useRef<HTMLTextAreaElement>(null);
  const [summary, setSummary] = useState({ characters: 0, lines: 0 });
  const [folded, setFolded] = useState(false);
  const range = useRef({ start: 0, end: 0 });
  useImperativeHandle(ref, () => editor.current!, []);
  useEffect(() => {
    if (!props.value) setFolded(false);
  }, [props.value]);
  function expand() {
    setFolded(false);
    requestAnimationFrame(() => {
      editor.current?.focus();
      editor.current?.setSelectionRange(range.current.start, range.current.end);
    });
  }
  return (
    <div className="composer-raw-editor" data-folded={folded || undefined}>
      <textarea
        {...props}
        ref={editor}
        data-paste-folded={folded || undefined}
        onPointerDown={(event) => {
          if (folded) setFolded(false);
          props.onPointerDown?.(event);
        }}
        onInput={(event) => {
          if (folded) setFolded(false);
          props.onInput?.(event);
        }}
        onPaste={(event) => {
          props.onPaste?.(event);
          const fragment = event.clipboardData.getData("text/plain");
          const input = event.currentTarget;
          // A textarea has one native selection/undo buffer. Fold only a standalone
          // pasted block; mixed text remains fully editable rather than hiding it
          // behind synthetic tokens or breaking native undo offsets.
          const replacesWhole =
            input.selectionStart === 0 &&
            input.selectionEnd === input.value.length;
          if (
            event.defaultPrevented ||
            !replacesWhole ||
            !shouldFoldPaste(fragment)
          )
            return;
          setSummary(pasteSummary(fragment));
          requestAnimationFrame(() => {
            const input = editor.current;
            if (!input || !input.value) return;
            range.current = {
              start: input.selectionStart,
              end: input.selectionEnd,
            };
            setFolded(true);
          });
        }}
      />
      {folded && (
        <button
          type="button"
          className="composer-folded-paste"
          data-testid="composer-folded-paste"
          onClick={expand}
          aria-label={t(
            "展开并编辑完整粘贴内容",
            "Expand and edit the full pasted text",
            "展開並編輯完整貼上內容",
          )}
        >
          <strong>{t("已粘贴长文本", "Pasted text", "已貼上長文字")}</strong>
          <span>
            {summary.characters}{" "}
            {t(
              "字符 · 展开编辑",
              "characters · Expand to edit",
              "字元 · 展開編輯",
            )}
          </span>
        </button>
      )}
    </div>
  );
});
