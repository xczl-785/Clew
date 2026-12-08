import React, {
  memo,
  useDeferredValue,
  useEffect,
  useRef,
  useState,
} from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import "./rich.css";

/** Never fall back to opening arbitrary URLs, embedded content, or URLs with userinfo. */
export function webURL(raw: string | undefined): string | null {
  if (
    !raw ||
    raw.length > 2048 ||
    /[\u0000-\u0020\u007f\\]/u.test(raw) ||
    !/^https?:\/\//i.test(raw)
  )
    return null;
  try {
    const u = new URL(raw);
    return ["http:", "https:"].includes(u.protocol) &&
      !u.username &&
      !u.password
      ? u.href
      : null;
  } catch {
    return null;
  }
}

/** A click can write one string. No read-clipboard API is imported or exposed. */
export async function copyFromGesture(value: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(value);
    return;
  } catch {
    /* local/file renderer may not have Async Clipboard */
  }
  const focus = document.activeElement;
  const area = document.createElement("textarea");
  area.className = "clip-proxy";
  area.readOnly = true;
  area.value = value;
  document.body.append(area);
  try {
    area.select();
    if (!document.execCommand("copy")) throw new Error("copy_unavailable");
  } finally {
    area.remove();
    if (focus instanceof HTMLElement) focus.focus({ preventScroll: true });
  }
}

export function CopyText({
  text,
  label,
  compact = false,
}: {
  text: string;
  label: string;
  compact?: boolean;
}) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    let ok = false;
    try {
      await copyFromGesture(text);
      ok = true;
    } catch {
      /* feedback below */
    }
    clearTimeout(timer.current);
    setState(ok ? "copied" : "failed");
    timer.current = setTimeout(() => setState("idle"), 2400);
  };
  const hint =
    state === "copied"
      ? "已复制"
      : state === "failed"
        ? "未能复制，可选中文字复制"
        : label;
  return (
    <button
      type="button"
      className={"copy-text" + (compact ? " compact" : "")}
      onClick={() => void copy()}
      title={hint}
      aria-label={hint}
      data-copy-state={state}
    >
      <svg
        width="14"
        height="14"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        aria-hidden="true"
      >
        {state === "copied" ? (
          <path d="m4 12 5 5 11-11" />
        ) : (
          <>
            <rect x="8" y="8" width="12" height="12" rx="2" />
            <path d="M15 5V4H4v11h1" />
          </>
        )}
      </svg>
      {!compact && <span>{hint}</span>}
      {compact && state !== "idle" && <span role="status">{hint}</span>}
    </button>
  );
}
function WebLink({
  url,
  children,
}: {
  url: string;
  children: React.ReactNode;
}) {
  const [bad, error] = useState(false);
  return (
    <span className="source-link">
      <button
        type="button"
        className="markdown-link"
        title={url}
        onClick={() => {
          error(false);
          void window.clew.openWebLink(url).catch(() => error(true));
        }}
      >
        {children}
      </button>
      <CopyText text={url} label="复制链接地址" compact />
      {bad && <span role="status"> 无法打开，可复制地址。</span>}
    </span>
  );
}

export function ManageSiwcUsage() {
  return <WebLink url="https://chatgpt.com/settings/usage">管理用量</WebLink>;
}
const renderers: Components = {
  a: ({ href, children }) => {
    const url = webURL(href);
    return url ? (
      <WebLink url={url}>{children}</WebLink>
    ) : (
      <span>{children}</span>
    );
  },
  img: ({ alt }) => (
    <span className="markdown-alt">[图片{alt ? "：" + alt : ""}]</span>
  ),
  // No form controls or active task checkboxes from generated content.
  input: ({ checked }) => (
    <span aria-label={checked ? "已完成" : "未完成"}>
      {checked ? "☑" : "☐"}{" "}
    </span>
  ),
  table: ({ children }) => (
    <div className="markdown-table">
      <table>{children}</table>
    </div>
  ),
  pre: ({ node, children }) => {
    const code = node?.children[0];
    const plain = (code?.type === "element" ? code.children : [])
      .map((n) => (n.type === "text" ? n.value : ""))
      .join("")
      .replace(/\n$/, "");
    const classes =
      code?.type === "element" ? code.properties?.className : null;
    const lang = Array.isArray(classes)
      ? String(classes.find((c) => String(c).startsWith("language-")) || "")
          .replace(/^language-/, "")
          .slice(0, 48)
      : "";
    return (
      <section className="code-block">
        <header>
          <span>{lang || "代码"}</span>
          <CopyText text={plain} label="复制所示代码" />
        </header>
        <pre>{children}</pre>
      </section>
    );
  },
};
const plugins = [remarkGfm];
export const Rich = memo(function Rich({
  text,
  onLocalLink,
}: {
  text: string;
  onLocalLink?: (
    href: string | undefined,
    children: React.ReactNode,
  ) => React.ReactNode;
}) {
  const [limit, show] = useState(16000);
  const page = useDeferredValue(text.slice(0, limit));
  return (
    <div className="rich">
      <Markdown
        remarkPlugins={plugins}
        skipHtml
        components={
          onLocalLink
            ? {
                ...renderers,
                a: ({ href, children }) => onLocalLink(href, children),
              }
            : renderers
        }
      >
        {page}
      </Markdown>
      {text.length > limit && (
        <button
          className="link"
          type="button"
          onClick={() => show((s) => s + 16000)}
        >
          继续显示（另有 {text.length - limit} 字符）
        </button>
      )}
    </div>
  );
});
