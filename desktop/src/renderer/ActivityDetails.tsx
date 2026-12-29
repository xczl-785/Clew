import { useI18n } from "./i18n";
import { useActivityText } from "./activity-copy";
import type { Item } from "./session";
import { elapsedLabel, patchView, toolStatusLabel } from "./activity";
import { turnReview, type TurnReview } from "./TurnReview";

export { elapsedLabel, toolStatusLabel };
const sources: Record<string, string> = {
  policy_allow: "宿主策略允许",
  policy_deny: "宿主策略禁止",
  full_access: "完全访问策略",
  user: "用户决定",
  automatic: "自动审查",
  session_cache: "当前会话已批同一动作",
  unknown: "未记录来源",
};
const decisions: Record<string, string> = {
  approved: "允许一次",
  approved_for_session: "当前会话允许",
  denied: "拒绝",
  abort: "终止",
  timed_out: "超时",
  review_failed: "审查失败",
  fallback_to_user: "转人工确认",
};
function Raw({ text, label }: { text: string; label: string }) {
  return (
    <section className="activity-section my-3 min-w-0 [&_h4]:mt-0 [&_h4]:mb-1.5 [&_h4]:text-xs [&_h4]:font-semibold [&_h4]:text-muted [&_pre]:m-0 [&_pre]:max-h-[360px] [&_pre]:overflow-auto [&_pre]:whitespace-pre-wrap [&_pre]:[overflow-wrap:anywhere] [&_pre]:rounded-[6px] [&_pre]:border [&_pre]:border-solid [&_pre]:border-subtle [&_pre]:p-2.5 [&_pre]:font-mono [&_pre]:text-xs [&_pre]:leading-[1.6] [&_code]:[overflow-wrap:anywhere] [&_small]:text-xs [&_small]:text-muted">
      <h4>{label}</h4>
      <pre tabIndex={0}>{text}</pre>
    </section>
  );
}
export function ActivityDetails({
  item,
  onTurnReview,
}: {
  item: Item;
  onTurnReview?: (value: TurnReview) => void;
}) {
  const b = useActivityText(),
    t = useI18n();
  const a = item.activity,
    p = item.patch ?? patchView(item.text, a?.arguments || "", item.detail),
    r = a?.approval;
  const report = onTurnReview
    ? turnReview(
        JSON.stringify([item.turnKey, item.id]),
        item.text,
        p,
        item.turnKey,
      )
    : null;
  return (
    <>
      {a?.arguments && <Raw label={b("调用参数")} text={a.arguments} />}
      {r && (
        <section
          className="activity-section activity-receipt my-3 min-w-0 [&_h4]:mt-0 [&_h4]:mb-1.5 [&_h4]:text-xs [&_h4]:font-semibold [&_h4]:text-muted [&_small]:text-xs [&_small]:text-muted [&_dl]:my-2 [&_dl]:grid [&_dl]:grid-cols-[auto_minmax(0,1fr)] [&_dl]:gap-x-4 [&_dl]:gap-y-1 [&_dl]:text-xs [&_dt]:text-muted [&_dd]:m-0 [&_dd]:[overflow-wrap:anywhere]"
          aria-label={b("审批结果")}
        >
          <h4>{b("审批结果")}</h4>
          <dl>
            <dt>{b("来源")}</dt>
            <dd>{b(sources[r.source] ?? r.source)}</dd>
            <dt>{b("决定")}</dt>
            <dd>
              {r.decision
                ? b(decisions[r.decision] ?? r.decision)
                : b("未记录决定")}
            </dd>
            <dt>{b("已接纳启动")}</dt>
            <dd>{r.start_admitted ? b("是") : b("否")}</dd>
            <dt>{b("权限版本")}</dt>
            <dd>{r.version}</dd>
            {r.risk && (
              <>
                <dt>{b("风险")}</dt>
                <dd>{r.risk}</dd>
              </>
            )}
            {r.authorization && (
              <>
                <dt>{b("授权依据")}</dt>
                <dd>{r.authorization}</dd>
              </>
            )}
            {r.failure && (
              <>
                <dt>{b("失败原因")}</dt>
                <dd>{r.failure}</dd>
              </>
            )}
          </dl>
          {r.rationale && <p>{r.rationale}</p>}
          <small>{b("审批记录不代表工具执行成功，也不是新的授权。")}</small>
        </section>
      )}
      {p && (p.confirmed || p.paths.length > 0) && (
        <section
          className="activity-section my-3 min-w-0 [&_h4]:mt-0 [&_h4]:mb-1.5 [&_h4]:text-xs [&_h4]:font-semibold [&_h4]:text-muted [&_pre]:m-0 [&_pre]:max-h-[360px] [&_pre]:overflow-auto [&_pre]:whitespace-pre-wrap [&_pre]:[overflow-wrap:anywhere] [&_pre]:rounded-[6px] [&_pre]:border [&_pre]:border-solid [&_pre]:border-subtle [&_pre]:p-2.5 [&_pre]:font-mono [&_pre]:text-xs [&_pre]:leading-[1.6] [&_code]:[overflow-wrap:anywhere] [&_small]:text-xs [&_small]:text-muted"
          aria-label={b("本轮改动")}
        >
          <h4>{p.confirmed ? b("补丁改动") : b("请求修改的路径")}</h4>
          {report && onTurnReview && (
            <button
              className="link rounded-control px-[5px] py-[3px] text-xs text-accent"
              type="button"
              data-testid="open-turn-workspace"
              onClick={() => onTurnReview(report)}
            >
              {t(
                "在工作区查看本轮改动",
                "Open this turn in workspace",
                "在工作區查看本輪變更",
              )}
            </button>
          )}
          {!!p.paths.length && (
            <ul>
              {p.paths.map((path) => (
                <li key={path}>
                  <code>{path}</code>
                </li>
              ))}
            </ul>
          )}
          {p.confirmed && (
            <section className="activity-section my-3 min-w-0 [&_h4]:mt-0 [&_h4]:mb-1.5 [&_h4]:text-xs [&_h4]:font-semibold [&_h4]:text-muted [&_pre]:m-0 [&_pre]:max-h-[360px] [&_pre]:overflow-auto [&_pre]:whitespace-pre-wrap [&_pre]:[overflow-wrap:anywhere] [&_pre]:rounded-[6px] [&_pre]:border [&_pre]:border-solid [&_pre]:border-subtle [&_pre]:p-2.5 [&_pre]:font-mono [&_pre]:text-xs [&_pre]:leading-[1.6] [&_code]:[overflow-wrap:anywhere] [&_small]:text-xs [&_small]:text-muted">
              <h4>
                {item.text === "get_turn_diff"
                  ? b("本轮净差异")
                  : b("这次补丁")}
              </h4>
              {item.text === "get_turn_diff" && !p.exact ? (
                <p className="activity-muted text-xs leading-[1.6] text-muted">
                  {b("差异不可用")}
                </p>
              ) : p.diff ? (
                <pre tabIndex={0}>{p.diff}</pre>
              ) : (
                <p className="activity-muted text-xs leading-[1.6] text-muted">
                  {b(p.exact ? "没有净文本差异" : "差异不可用")}
                </p>
              )}
            </section>
          )}
          {p.confirmed && item.text === "apply_patch" && (
            <section className="activity-section my-3 min-w-0 [&_h4]:mt-0 [&_h4]:mb-1.5 [&_h4]:text-xs [&_h4]:font-semibold [&_h4]:text-muted [&_pre]:m-0 [&_pre]:max-h-[360px] [&_pre]:overflow-auto [&_pre]:whitespace-pre-wrap [&_pre]:[overflow-wrap:anywhere] [&_pre]:rounded-[6px] [&_pre]:border [&_pre]:border-solid [&_pre]:border-subtle [&_pre]:p-2.5 [&_pre]:font-mono [&_pre]:text-xs [&_pre]:leading-[1.6] [&_code]:[overflow-wrap:anywhere] [&_small]:text-xs [&_small]:text-muted">
              <h4>{b("本轮净差异")}</h4>
              {!p.turnExact ? (
                <p className="activity-muted text-xs leading-[1.6] text-muted">
                  {b("差异不可用")}
                </p>
              ) : p.turnDiff ? (
                <pre tabIndex={0}>{p.turnDiff}</pre>
              ) : (
                <p className="activity-muted text-xs leading-[1.6] text-muted">
                  {b("没有净文本差异")}
                </p>
              )}
            </section>
          )}
          {p.confirmed &&
            (!p.exact ||
              (item.text === "apply_patch" && !p.turnExact) ||
              p.truncated) && (
              <p>{b("部分差异不完整，不能据此证明整个工作树状态。")}</p>
            )}
          <small>
            {b("只表示这次调用或本轮已有回执，不替代右侧工作树审阅。")}
          </small>
        </section>
      )}
      {item.detail !== undefined ? (
        <Raw label={b("工具输出")} text={item.detail} />
      ) : (
        <p className="activity-muted text-xs leading-[1.6] text-muted">
          {a ? toolStatusLabel(a, t) : b("尚无输出")}
        </p>
      )}
      {a?.truncated && (
        <p className="activity-muted text-xs leading-[1.6] text-muted">
          {b("参数或输出已截断，仅显示保留部分。")}
        </p>
      )}
    </>
  );
}
