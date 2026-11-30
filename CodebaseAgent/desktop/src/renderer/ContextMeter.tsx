import { useId, useLayoutEffect, useRef } from "react";
import type { ContextMeasurement } from "./session";
import "./context-meter.css";

const format = new Intl.NumberFormat("zh-CN").format;

/** Ariadne web/components/ConversationComposer.tsx#ConversationContextGauge.
 * Adapts CBA's scoped measurement to the source ring, not provider usage. */
export function ConversationContextGauge({
  sample,
  onFocusLost,
}: {
  sample?: ContextMeasurement;
  onFocusLost: () => void;
}) {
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
  const description = `最近输入容量估计 ${percent}% · ${(sample.tokens / 1000).toFixed(1)}k / ${(sample.capacity / 1000).toFixed(1)}k`;
  return (
    <span
      className="conversation-context-gauge"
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
        <circle cx="10" cy="10" r="7" stroke="#e4e4e7" strokeWidth="2" />
        <circle
          cx="10"
          cy="10"
          r="7"
          stroke="#85858d"
          strokeWidth="2"
          pathLength="100"
          strokeDasharray={`${percent} 100`}
          strokeLinecap="round"
          transform="rotate(-90 10 10)"
        />
      </svg>
      <span
        className="conversation-context-tooltip"
        data-testid="composer-context-tooltip"
        aria-hidden="true"
      >
        {description}
      </span>
      <span
        id={detail}
        className="compose-sr"
        data-testid="composer-context-measurement"
      >
        最近一次模型输入估算，不是会话累计用量。 估算输入{" "}
        {format(sample.tokens)} token。有效输入容量 {format(sample.capacity)}{" "}
        token。
        {sample.tokens > sample.capacity
          ? `估算超出 ${format(sample.tokens - sample.capacity)} token。`
          : ""}
        {sample.compactionLimit !== undefined
          ? `自动压缩阈值 ${format(sample.compactionLimit)} token。`
          : ""}
        {sample.source === "hybrid"
          ? "混合估算（结合已记录的输入用量）。"
          : "输入 token 估算。"}
      </span>
    </span>
  );
}
