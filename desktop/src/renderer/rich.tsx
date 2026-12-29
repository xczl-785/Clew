import React, {
  memo,
  useDeferredValue,
  useEffect,
  useRef,
  useState,
} from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { Button } from "./ui";
import { Check, Copy } from "lucide-react";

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
  area.className = "clip-proxy fixed -left-[10000px] top-0";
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
    <Button
      type="button"
      variant="ghost"
      size="sm"
      className={
        "copy-text h-auto gap-1 rounded-[4px] border-0 px-1 py-0.5 font-normal text-muted hover:text-primary focus-visible:bg-hover focus-visible:text-primary group-hover/source:opacity-100 group-focus-within/source:opacity-100" +
        (compact ? " compact" : "")
      }
      onClick={() => void copy()}
      title={hint}
      aria-label={hint}
      data-copy-state={state}
    >
      {state === "copied" ? (
        <Check size={14} strokeWidth={1.6} aria-hidden="true" />
      ) : (
        <Copy size={14} strokeWidth={1.6} aria-hidden="true" />
      )}
      {!compact && <span>{hint}</span>}
      {compact && state !== "idle" && <span role="status">{hint}</span>}
    </Button>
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
    <span className="source-link group/source inline [&_.copy-text]:align-middle [&_.copy-text]:opacity-0 hover:[&_.copy-text]:opacity-100 focus-within:[&_.copy-text]:opacity-100 [@media(hover:none)]:[&_.copy-text]:opacity-100">
      <Button
        type="button"
        variant="ghost"
        className="markdown-link inline h-auto whitespace-normal rounded-none border-0 bg-transparent p-0 text-accent underline underline-offset-2 [font:inherit] hover:bg-transparent"
        title={url}
        onClick={() => {
          error(false);
          void window.clew.openWebLink(url).catch(() => error(true));
        }}
      >
        {children}
      </Button>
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
    <span className="markdown-alt text-muted">
      [图片{alt ? "：" + alt : ""}]
    </span>
  ),
  // No form controls or active task checkboxes from generated content.
  input: ({ checked }) => (
    <span aria-label={checked ? "已完成" : "未完成"}>
      {checked ? "☑" : "☐"}{" "}
    </span>
  ),
  table: ({ children }) => (
    <div className="markdown-table max-w-full overflow-auto [&_table]:w-full [&_table]:border-collapse [&_:is(td,th)]:border [&_:is(td,th)]:border-solid [&_:is(td,th)]:border-subtle [&_:is(td,th)]:px-2 [&_:is(td,th)]:py-[3px] [&_:is(th,td)]:align-top [&_:is(th,td)]:[overflow-wrap:anywhere] [&_:is(th,td):first-child]:min-w-[min(10em,45vw)] [&_:is(th,td):first-child]:text-start [&_:is(code,.markdown-link)]:whitespace-normal [&_:is(code,.markdown-link)]:[overflow-wrap:anywhere]">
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
      <section className="code-block my-[0.55em] overflow-hidden rounded-[8px] border border-solid border-subtle bg-raised [&>header]:flex [&>header]:items-center [&>header]:justify-between [&>header]:border-b [&>header]:border-solid [&>header]:border-subtle [&>header]:px-2.5 [&>header]:py-1 [&>header]:font-mono [&>header]:text-xs [&>header]:text-muted [&>pre]:m-0 [&>pre]:rounded-none [&>pre]:border-0 [&>pre]:overflow-auto">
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
    <div className="rich leading-[1.65] [overflow-wrap:anywhere] [&_p]:whitespace-pre-wrap [&_:is(p+p,h3+p,pre+p,p+pre,ul+p)]:mt-[0.75em] [&_ul]:my-[7px] [&_ul]:ps-[22px] [&_code:not(pre_code)]:rounded-[4px] [&_code:not(pre_code)]:bg-message [&_code:not(pre_code)]:px-1 [&_code:not(pre_code)]:py-0.5 [&_code:not(pre_code)]:text-[0.9em] [&_pre]:my-[9px] [&_pre]:max-w-full [&_pre]:overflow-auto [&_pre]:whitespace-pre [&_pre]:rounded-control [&_pre]:bg-message [&_pre]:px-3 [&_pre]:py-2.5 [&_pre]:text-xs [&_pre]:leading-[1.55] [&_blockquote]:my-[0.5em] [&_blockquote]:border-s-[3px] [&_blockquote]:border-solid [&_blockquote]:border-control [&_blockquote]:ps-2.5 [&_blockquote]:text-muted [&_:is(h1,h2,h3,h4)]:mt-[0.7em] [&_:is(h1,h2,h3,h4)]:mb-[0.25em] [&_:is(h1,h2,h3,h4)]:text-[1.08em] [.transcript_&]:text-base [.transcript_&]:leading-[22px] [.transcript_&_:is(h1,h2,h3,h4)]:text-lg [.transcript_&_:is(h1,h2,h3,h4)]:font-semibold [.process_&]:text-sm [.process_&]:leading-[21px] [.assistant_&_:is(h1,h2,h3,h4)]:mt-[1.2em] [.assistant_&_:is(h1,h2,h3,h4)]:mb-[0.5em] [.assistant_&>:first-child]:mt-0 [.assistant_&_:is(ul,ol)]:my-[0.65em] [.assistant_&_:is(ul,ol)]:ps-[1.4em] [.assistant_&_li+li]:mt-[0.3em]">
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
          className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
          type="button"
          onClick={() => show((s) => s + 16000)}
        >
          继续显示（另有 {text.length - limit} 字符）
        </button>
      )}
    </div>
  );
});
