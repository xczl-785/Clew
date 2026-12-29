import { useId, useLayoutEffect, useRef } from "react";
import type { ContextMeasurement } from "./session";
import { useLanguage, translate } from "./i18n";

/** Ariadne web/components/ConversationComposer.tsx#ConversationContextGauge.
 * Adapts Clew's scoped measurement to the source ring, not provider usage. */
export function ConversationContextGauge({
  sample,
  onFocusLost,
}: {
  sample?: ContextMeasurement;
  onFocusLost: () => void;
}) {
  const locale = useLanguage().locale;
  const format = new Intl.NumberFormat(locale).format;
  const detail = useId();
  const focused = useRef(false);
  useLayoutEffect(() => {
    if (!sample && focused.current) {
      focused.current = false;
      if (document.activeElement === document.body) onFocusLost();
    }
  }, [sample, onFocusLost]);
  if (!sample) return null;
  const percent = Math.min(
    100,
    Math.round((sample.tokens / sample.capacity) * 100),
  );
  const numbers = `${percent}% · ${(sample.tokens / 1000).toFixed(1)}k / ${(sample.capacity / 1000).toFixed(1)}k`;
  const description = translate(
    `最近输入容量估计 ${numbers}`,
    `Last estimated input ${numbers}`,
    `最近輸入容量估計 ${numbers}`,
  );
  return (
    <span
      className="conversation-context-gauge group/gauge relative me-2 inline-flex size-4 shrink-0 cursor-help items-center rounded-full focus-visible:outline-2 focus-visible:outline-focus focus-visible:outline-offset-[3px]"
      role="img"
      tabIndex={0}
      data-testid="composer-context"
      aria-label={description}
      aria-describedby={detail}
      onFocus={() => {
        focused.current = true;
      }}
      onBlur={() => {
        focused.current = false;
      }}
    >
      <svg
        width="16"
        height="16"
        viewBox="0 0 20 20"
        fill="none"
        aria-hidden="true"
      >
        <circle
          cx="10"
          cy="10"
          r="7"
          stroke="var(--ui-subtle)"
          strokeWidth="2"
        />
        <circle
          cx="10"
          cy="10"
          r="7"
          stroke="var(--ui-muted)"
          strokeWidth="2"
          pathLength="100"
          strokeDasharray={`${percent} 100`}
          strokeLinecap="round"
          transform="rotate(-90 10 10)"
        />
      </svg>
      <span
        className="conversation-context-tooltip pointer-events-none absolute right-[-35px] bottom-[calc(100%+12px)] z-tooltip hidden w-max max-w-[250px] rounded-lg border border-solid border-subtle bg-raised px-2.5 py-2 text-xs leading-[1.6] text-primary shadow-float group-hover/gauge:block group-focus/gauge:block"
        data-testid="composer-context-tooltip"
        aria-hidden="true"
      >
        {description}
      </span>
      <span
        id={detail}
        className="compose-sr sr-only"
        data-testid="composer-context-measurement"
      >
        {translate(
          `最近一次模型输入估算，不是会话累计用量。 估算输入 ${format(sample.tokens)} token。有效输入容量 ${format(sample.capacity)} token。`,
          `The last request's input estimate, not cumulative usage. Estimated input: ${format(sample.tokens)} tokens. Usable input capacity: ${format(sample.capacity)} tokens. `,
          `最近一次模型輸入估算，不是對話累計用量。估算輸入 ${format(sample.tokens)} token。有效輸入容量 ${format(sample.capacity)} token。`,
        )}
        {sample.tokens > sample.capacity
          ? translate(
              `估算超出 ${format(sample.tokens - sample.capacity)} token。`,
              `Estimated overage: ${format(sample.tokens - sample.capacity)} tokens. `,
              `估算超出 ${format(sample.tokens - sample.capacity)} token。`,
            )
          : ""}
        {sample.compactionLimit !== undefined
          ? translate(
              `自动压缩阈值 ${format(sample.compactionLimit)} token。`,
              `Automatic compaction threshold: ${format(sample.compactionLimit)} tokens. `,
              `自動壓縮門檻 ${format(sample.compactionLimit)} token。`,
            )
          : ""}
        {sample.source === "hybrid"
          ? translate(
              "混合估算（结合已记录的输入用量）。",
              "Hybrid estimate using recorded input usage.",
              "混合估算（結合已記錄的輸入用量）。",
            )
          : translate(
              "输入 token 估算。",
              "Estimated input tokens.",
              "輸入 token 估算。",
            )}
      </span>
    </span>
  );
}
