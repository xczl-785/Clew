import { useEffect, useState } from "react";
import type { Usage, UsageTokens } from "../shared";
import { Dialog, Icon } from "./parts";
import "./usage.css";

type Props = { projectId: string; threadId?: string; close: () => void };
type Result =
  | { key: string; usage: Usage; error?: never }
  | { key: string; usage?: never; error: string };

const number = new Intl.NumberFormat();
const tokens = (value: string | null) =>
  value === null ? "—" : number.format(BigInt(value));

function cacheHitRate(summary: UsageTokens) {
  if (summary.cached === null) return "未报告";
  const input = BigInt(summary.input);
  const cached = BigInt(summary.cached);
  if (cached + BigInt(summary.cacheWrite ?? "0") > input) return "数据异常";
  if (input === 0n) return "—";
  const tenths = (cached * 1000n + input / 2n) / input;
  return `${tenths / 10n}.${tenths % 10n}%`;
}

function Metrics({ summary }: { summary: UsageTokens }) {
  return (
    <dl className="usage-metrics">
      <div>
        <dt title="按 Clew 已有用量口径">输入 token</dt>
        <dd>{tokens(summary.input)}</dd>
      </div>
      <div>
        <dt>输出 token</dt>
        <dd>{tokens(summary.output)}</dd>
      </div>
      <div>
        <dt>缓存读取</dt>
        <dd>{tokens(summary.cached)}</dd>
      </div>
      <div>
        <dt>缓存命中率</dt>
        <dd>{cacheHitRate(summary)}</dd>
      </div>
      {summary.cacheWrite !== null && summary.cacheWrite !== "0" && (
        <div>
          <dt>缓存写入</dt>
          <dd>{tokens(summary.cacheWrite)}</dd>
        </div>
      )}
    </dl>
  );
}

function failure(error: unknown) {
  if (error instanceof Error && /snapshot_too_large/.test(error.message))
    return "当前会话记录较大，暂无法读取用量。";
  return "无法读取当前对话的用量。可刷新重试。";
}

/** The visible session owns this observer, not the composer or live agent. */
export function UsagePanel({ projectId, threadId, close }: Props) {
  const [revision, refresh] = useState(0);
  const [result, setResult] = useState<Result>();
  const key = JSON.stringify([projectId, threadId, revision]);
  const current = result?.key === key ? result : undefined;
  useEffect(() => {
    if (!threadId) return;
    let mounted = true;
    void window.clew.usage(projectId, threadId).then(
      (usage) => {
        if (mounted) setResult({ key, usage });
      },
      (error: unknown) => {
        if (mounted) setResult({ key, error: failure(error) });
      },
    );
    return () => {
      mounted = false;
    };
  }, [projectId, threadId, key]);
  const pending = !!threadId && !current;
  return (
    <Dialog
      label="用量"
      description="当前对话已记录的 Token 用量（不含费用估算）。缓存命中率为缓存读取占计费输入的比例。"
      size="regular"
      close={close}
    >
      <div className="usage-panel" data-testid="usage-panel">
        {!threadId ? (
          <p className="usage-feedback" role="status">
            这个对话还没有已保存的用量。
          </p>
        ) : !current ? (
          <p className="usage-feedback" role="status">
            正在读取用量…
          </p>
        ) : current.error ? (
          <p className="usage-feedback inline-error" role="alert">
            {current.error}
          </p>
        ) : current.usage ? (
          <div className="usage-summary">
            {current.usage.last ? (
              <>
                <section aria-label="本对话累计">
                  <h3>
                    本对话累计{" "}
                    <small>{tokens(current.usage.requests)} 次请求</small>
                  </h3>
                  <Metrics summary={current.usage} />
                </section>
                <section aria-label="最近一次已记录请求">
                  <h3>
                    最近一次已记录请求{" "}
                    <small>{current.usage.last.model ?? "—"}</small>
                  </h3>
                  <Metrics summary={current.usage.last} />
                </section>
              </>
            ) : (
              <p className="usage-feedback" role="status">
                尚无已记录的模型请求。
              </p>
            )}
            {current.usage.historyIncomplete && (
              <p className="usage-feedback" role="status">
                历史用量不完整；旧请求未计入这些数字。
              </p>
            )}
            {current.usage.partialTail && (
              <p className="usage-feedback" role="status">
                记录末尾未写完，当前只显示完整记录。
              </p>
            )}
          </div>
        ) : null}
        {threadId && (
          <footer className="usage-footer">
            <p>这是读取时的快照；若请求正在进行，可稍后刷新。</p>
            <button
              type="button"
              className="usage-refresh"
              aria-disabled={pending || undefined}
              onClick={() => {
                if (!pending) refresh((n) => n + 1);
              }}
            >
              <Icon n="refresh" size={14} />
              刷新
            </button>
          </footer>
        )}
      </div>
    </Dialog>
  );
}
