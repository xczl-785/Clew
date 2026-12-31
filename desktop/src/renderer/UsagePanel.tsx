import { useEffect, useRef, useState } from "react";
import type { Usage, UsageTokens, PrefixChange } from "../shared";
import { Icon } from "./parts";
import {
  Button,
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "./ui";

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
    <dl className="usage-metrics m-0 grid grid-cols-[repeat(auto-fit,minmax(min(90px,100%),1fr))] gap-1.5 [&>div]:rounded-control [&>div]:border [&>div]:border-control [&>div]:bg-surface [&>div]:px-2 [&>div]:py-1.5 [&>div]:wrap-anywhere [&_dt]:text-xs [&_dt]:text-muted [&_dd]:mt-0.5 [&_dd]:mx-0 [&_dd]:mb-0 [&_dd]:tabular-nums">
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

const changeLabels: Record<PrefixChange, string> = {
  rules: "规则/系统",
  tools: "工具定义",
  skills: "技能集合",
  model_protocol: "模型/路由/协议",
  checkpoint: "压缩检查点",
};

function ContextHealth({ usage }: { usage: Usage }) {
  const recent = usage.recent ?? [];
  const hasCacheWrite = recent.some((sample) => sample.cacheWrite !== null);
  const context = usage.context;
  const total = context
    ? Object.values(context).reduce((sum, value) => sum + BigInt(value), 0n)
    : 0n;
  return (
    <>
      <section aria-label="逐轮缓存趋势">
        <h3>
          最近普通样本 <small>新 → 旧，最多32次</small>
        </h3>
        {recent.length ? (
          <div className="max-h-56 overflow-auto text-xs">
            <table className="w-full text-left tabular-nums [&_td]:py-1 [&_th]:font-normal [&_th]:text-muted">
              <thead>
                <tr>
                  <th>样本</th>
                  <th>命中</th>
                  <th>读</th>
                  {hasCacheWrite && <th>写</th>}
                  <th>计费输入</th>
                  <th>前缀变化</th>
                </tr>
              </thead>
              <tbody>
                {recent
                  .slice()
                  .reverse()
                  .map((sample, index) => (
                    <tr key={recent.length - index}>
                      <td>
                        {recent.length - index}
                        {index === 0 ? "（最新）" : ""}
                      </td>
                      <td>{cacheHitRate(sample)}</td>
                      <td>
                        {sample.cached === null
                          ? "未报告"
                          : tokens(sample.cached)}
                      </td>
                      {hasCacheWrite && <td>{tokens(sample.cacheWrite)}</td>}
                      <td>{tokens(sample.input)}</td>
                      <td>
                        {sample.changes == null
                          ? "暂无对照"
                          : sample.changes.length
                            ? sample.changes
                                .map((change) => changeLabels[change] ?? change)
                                .join("、")
                            : "未变"}
                      </td>
                    </tr>
                  ))}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="m-0 text-xs text-muted">暂无普通样本</p>
        )}
      </section>
      <section aria-label="上下文分项估算">
        <h3>
          最近普通请求上下文 <small>客户端估算，非服务端 tokenizer</small>
        </h3>
        {context ? (
          <dl className="m-0 grid grid-cols-2 gap-1.5 text-xs">
            {(
              [
                ["rules", "规则/系统"],
                ["tools", "工具定义"],
                ["images", "图片/附件"],
                ["history", "对话历史"],
              ] as const
            ).map(([key, label]) => {
              const value = BigInt(context[key]);
              const tenths = total
                ? (value * 1000n + total / 2n) / total
                : null;
              return (
                <div key={key}>
                  <dt className="text-muted">{label}</dt>
                  <dd className="m-0 tabular-nums">
                    ≈{tokens(context[key])} tokens ·{" "}
                    {tenths === null ? "—" : `${tenths / 10n}.${tenths % 10n}%`}
                  </dd>
                </div>
              );
            })}
          </dl>
        ) : (
          <p className="m-0 text-xs text-muted">暂无分项记录</p>
        )}
      </section>
    </>
  );
}

function failure(error: unknown) {
  if (error instanceof Error && /snapshot_too_large/.test(error.message))
    return "当前会话记录较大，暂无法读取用量。";
  return "无法读取当前对话的用量。可刷新重试。";
}

/** The visible session owns this observer, not the composer or live agent. */
export function UsagePanel({ projectId, threadId, close }: Props) {
  const origin = useRef(document.activeElement as HTMLElement | null);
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
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent
        className="max-w-[620px]"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (origin.current?.isConnected)
            origin.current.focus({ preventScroll: true });
        }}
      >
        <DialogTitle>用量</DialogTitle>
        <DialogDescription>
          当前对话已记录的 Token
          用量（不含费用估算）。缓存命中率为缓存读取占计费输入的比例。
        </DialogDescription>
        <div className="usage-panel grid gap-[15px]" data-testid="usage-panel">
          {!threadId ? (
            <p className="usage-feedback m-0 text-xs text-muted" role="status">
              这个对话还没有已保存的用量。
            </p>
          ) : !current ? (
            <p className="usage-feedback m-0 text-xs text-muted" role="status">
              正在读取用量…
            </p>
          ) : current.error ? (
            <p
              className="usage-feedback inline-error m-0 text-xs text-danger"
              role="alert"
            >
              {current.error}
            </p>
          ) : current.usage ? (
            <div className="usage-summary grid gap-3.5 [&_h3]:mt-0 [&_h3]:mb-[7px] [&_h3]:flex [&_h3]:flex-wrap [&_h3]:items-baseline [&_h3]:justify-between [&_h3]:gap-x-2 [&_h3]:text-sm [&_h3]:font-[650] [&_h3_small]:font-normal [&_h3_small]:text-muted [&_h3_small]:wrap-anywhere">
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
                  <ContextHealth usage={current.usage} />
                </>
              ) : (
                <p
                  className="usage-feedback m-0 text-xs text-muted"
                  role="status"
                >
                  尚无已记录的模型请求。
                </p>
              )}
              {current.usage.historyIncomplete && (
                <p
                  className="usage-feedback m-0 text-xs text-muted"
                  role="status"
                >
                  历史用量不完整；旧请求未计入这些数字。
                </p>
              )}
              {current.usage.partialTail && (
                <p
                  className="usage-feedback m-0 text-xs text-muted"
                  role="status"
                >
                  记录末尾未写完，当前只显示完整记录。
                </p>
              )}
            </div>
          ) : null}
          {threadId && (
            <footer className="usage-footer flex items-center justify-between gap-2.5 border-t border-control pt-2.5 [&>p]:m-0 [&>p]:text-xs [&>p]:text-muted">
              <p>这是读取时的快照；若请求正在进行，可稍后刷新。</p>
              <Button
                type="button"
                className="usage-refresh shrink-0 gap-[5px] border border-control px-2 py-1 aria-disabled:cursor-default aria-disabled:bg-transparent aria-disabled:text-muted"
                aria-disabled={pending || undefined}
                onClick={() => {
                  if (!pending) refresh((n) => n + 1);
                }}
              >
                <Icon n="refresh" size={14} />
                刷新
              </Button>
            </footer>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
