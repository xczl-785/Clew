import type { ContextMeasurement } from "./session";
import "./context-meter.css";

const format = new Intl.NumberFormat("zh-CN").format;
const fraction = (sample: ContextMeasurement) =>
  Math.min(1, sample.tokens / sample.capacity);
const percent = (sample: ContextMeasurement) =>
  Math.round(fraction(sample) * 100);

export function ContextMeterGlyph({ sample }: { sample: ContextMeasurement }) {
  const overflow = sample.tokens > sample.capacity;
  return (
    <>
      <svg
        viewBox="0 0 20 20"
        width="16"
        height="16"
        aria-hidden="true"
        focusable="false"
      >
        <circle cx="10" cy="10" r="7" className="context-meter-track" />
        {sample.tokens > 0 && (
          <circle
            cx="10"
            cy="10"
            r="7"
            className="context-meter-arc"
            pathLength="100"
            strokeDasharray={`${fraction(sample) * 100} 100`}
            transform="rotate(-90 10 10)"
          />
        )}
      </svg>
      <span className="context-meter-value" aria-hidden="true">
        {overflow ? "已超" : percent(sample) + "%"}
      </span>
    </>
  );
}

export function contextMeterLabel(sample: ContextMeasurement) {
  return (
    "上下文容量 · 最近估算 " +
    (sample.tokens > sample.capacity ? "已超出容量" : percent(sample) + "%")
  );
}

export function ContextMeterDetails({
  sample,
}: {
  sample: ContextMeasurement;
}) {
  const left = Math.max(0, sample.capacity - sample.tokens);
  const overflow = Math.max(0, sample.tokens - sample.capacity);
  return (
    <div
      className="compose-popup-form context-meter-details"
      data-testid="composer-context-details"
    >
      <p>最近一次模型输入估算，不是会话累计用量。</p>
      <dl>
        <div>
          <dt>估算输入</dt>
          <dd data-testid="context-used">{format(sample.tokens)} token</dd>
        </div>
        <div>
          <dt>有效输入容量</dt>
          <dd data-testid="context-capacity">
            {format(sample.capacity)} token
          </dd>
        </div>
        <div>
          <dt>估算剩余</dt>
          <dd data-testid="context-remaining">{format(left)} token</dd>
        </div>
        {overflow > 0 && (
          <div className="context-meter-overflow">
            <dt>估算超出</dt>
            <dd>{format(overflow)} token</dd>
          </div>
        )}
        {sample.compactionLimit !== undefined && (
          <div>
            <dt>自动压缩阈值</dt>
            <dd>{format(sample.compactionLimit)} token</dd>
          </div>
        )}
      </dl>
      <p data-testid="context-source">
        来源：
        {sample.source === "hybrid"
          ? "混合估算（结合已记录的输入用量）"
          : "输入 token 估算"}
      </p>
    </div>
  );
}
