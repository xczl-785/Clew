import type { PatchDetails, ToolActivity } from "../transcript-facts";

export type Translate = (zh: string, en: string, hant: string) => string;
const chinese: Translate = (zh) => zh;
export function toolStatusLabel(
  a: ToolActivity,
  t: Translate = chinese,
): string {
  const c = a.command;
  if (c) {
    if (c.state === "running")
      return c.continuation === "resume"
        ? t(
            "后台运行中 · 完成后继续",
            "Running in background · Will continue when done",
            "背景執行中 · 完成後繼續",
          )
        : t("后台运行中", "Running in background", "背景執行中");
    if (c.state === "stopping")
      return t("正在停止命令", "Stopping command", "正在停止命令");
    if (c.state === "unknown")
      return t("命令状态未知", "Command state unknown", "命令狀態未知");
    if (c.stop_reason === "cancelled") return t("已停止", "Stopped", "已停止");
    if (c.stop_reason === "timed_out")
      return t("命令已超时", "Command timed out", "命令已逾時");
    if (c.stop_reason === "helper_lost")
      return t(
        "命令监控中断",
        "Command monitoring interrupted",
        "命令監控中斷",
      );
    if (c.exit_code !== null && c.exit_code !== 0)
      return t(
        `失败 · 退出码 ${c.exit_code}`,
        `Failed · Exit code ${c.exit_code}`,
        `失敗 · 退出碼 ${c.exit_code}`,
      );
  }
  const failure = a.approval?.failure ?? a.approval?.decision;
  if (failure === "timed_out")
    return t("审查超时", "Review timed out", "審查逾時");
  if (failure === "review_failed")
    return t("审查失败", "Review failed", "審查失敗");
  if (failure === "forbidden")
    return t("策略拒绝", "Blocked by policy", "策略拒絕");
  if (failure === "denied") return t("已拒绝", "Denied", "已拒絕");
  const labels: Record<ToolActivity["state"], [string, string, string]> = {
    queued: ["已排队", "Queued", "已排隊"],
    reviewing: ["审查中", "Reviewing", "審查中"],
    awaiting_approval: ["等待批准", "Awaiting approval", "等待批准"],
    running: ["执行中", "Running", "執行中"],
    success: ["已完成", "Completed", "已完成"],
    failure: ["失败", "Failed", "失敗"],
    rejected: ["未获准执行", "Not approved", "未獲准執行"],
    skipped: ["未启动", "Not started", "未啟動"],
    aborted: ["已中断", "Interrupted", "已中斷"],
    unknown: ["结果未知", "Outcome unknown", "結果未知"],
  };
  return t(...labels[a.state]);
}
export function elapsedLabel(ms: number, t: Translate = chinese): string {
  const s = Math.floor(ms / 1000),
    m = Math.floor(s / 60),
    r = s % 60;
  return s === 0
    ? t("耗时不足 1 秒", "Completed in under 1s", "耗時不足 1 秒")
    : s < 60
      ? t(`耗时 ${s} 秒`, `Completed in ${s}s`, `耗時 ${s} 秒`)
      : t(
          `耗时 ${m} 分 ${r} 秒`,
          `Completed in ${m}m ${r}s`,
          `耗時 ${m} 分 ${r} 秒`,
        );
}
export type ActivityHint = {
  kind:
    | "thinking"
    | "tools"
    | "wait"
    | "retry_wait"
    | "retry"
    | "compacting"
    | "compacted"
    | "compaction_failed"
    | "committing"
    | "request_failed";
  // Scope for ordinary model attempts; compaction events have no StepId.
  step?: number;
  compaction?: boolean;
  attempt?: number;
  delayMs?: number;
};
export function activityHintLabel(
  h: ActivityHint,
  t: Translate = chinese,
): string {
  const phases: Partial<
    Record<ActivityHint["kind"], [string, string, string]>
  > = {
    compacting: ["正在压缩上下文", "Compacting context", "正在壓縮上下文"],
    compacted: [
      "压缩完成，继续处理",
      "Context compacted, continuing",
      "壓縮完成，繼續處理",
    ],
    compaction_failed: [
      "压缩失败，正在收尾",
      "Compaction failed, finishing",
      "壓縮失敗，正在收尾",
    ],
    committing: ["正在保存回复", "Committing response", "正在儲存回覆"],
    request_failed: [
      "模型请求失败，正在收尾",
      "Model request failed, finishing",
      "模型請求失敗，正在收尾",
    ],
  };
  const phase = phases[h.kind];
  if (phase) return t(...phase);
  const prefix = h.compaction ? t("压缩：", "Compaction: ", "壓縮：") : "";
  if (h.kind === "thinking") return t("正在思考", "Thinking", "正在思考");
  if (h.kind === "tools")
    return t("正在处理工具", "Working with tools", "正在處理工具");
  if (h.kind === "wait")
    return (
      prefix +
      t(
        "模型响应较慢，仍在等待",
        "The model is taking longer to respond",
        "模型回應較慢，仍在等待",
      )
    );
  if (h.kind === "retry_wait")
    return (
      prefix +
      t(
        `暂时无法响应，准备重试${h.attempt ? "（已尝试 " + h.attempt + " 次）" : ""}`,
        `Temporarily unavailable. Preparing retry${h.attempt ? " after " + h.attempt + " attempts" : ""}`,
        `暫時無法回應，準備重試${h.attempt ? "（已嘗試 " + h.attempt + " 次）" : ""}`,
      )
    );
  return (
    prefix +
    t(
      `正在重试${h.attempt ? "（第 " + h.attempt + " 次）" : ""}`,
      `Retrying${h.attempt ? " (attempt " + h.attempt + ")" : ""}`,
      `正在重試${h.attempt ? "（第 " + h.attempt + " 次）" : ""}`,
    )
  );
}
export function patchView(
  tool: string,
  args: string,
  output?: string,
): PatchDetails | null {
  if (tool !== "apply_patch" && tool !== "get_turn_diff") return null;
  let data: Record<string, unknown> = {};
  try {
    data = JSON.parse(output || "{}");
  } catch {}
  const nullableString = (v: unknown) => v === null || typeof v === "string";
  const confirmed =
    !!data &&
    data.operation === tool &&
    typeof data.exact === "boolean" &&
    nullableString(data.diff) &&
    (tool === "get_turn_diff" ||
      (typeof data.turn_diff_exact === "boolean" &&
        nullableString(data.turn_diff)));
  let paths: string[] = [];
  if (confirmed && Array.isArray(data.paths))
    paths = data.paths.filter((p): p is string => typeof p === "string");
  else if (tool === "apply_patch") {
    try {
      const patch = JSON.parse(args).patch;
      if (typeof patch === "string")
        paths = [
          ...patch.matchAll(
            /^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$/gm,
          ),
        ].map((m) => m[1]);
    } catch {}
  }
  return {
    paths: [...new Set(paths)].slice(0, 256),
    confirmed,
    diff: confirmed && typeof data.diff === "string" ? data.diff : null,
    exact: confirmed && data.exact === true,
    turnDiff:
      confirmed && typeof data.turn_diff === "string" ? data.turn_diff : null,
    turnExact: confirmed && data.turn_diff_exact === true,
    truncated: confirmed && data.truncated === true,
  };
}

type ActivityRow = {
  id: string;
  kind: string;
  turnKey?: string;
  text?: string;
  detail?: string;
  error?: boolean;
  activity?: ToolActivity;
  patch?: PatchDetails;
  elapsedMs?: number;
};

/** Only explicitly scoped adjacent process/tool entries share a group. Unknown
 * historical boundaries stay individual, and messages retain their order. */
export function groupActivity<T extends ActivityRow>(items: T[]) {
  const groups: {
    id: string;
    activity: boolean;
    turnKey?: string;
    items: T[];
  }[] = [];
  for (const item of items) {
    const activity =
      !!item.turnKey &&
      (item.kind === "tool" || item.kind === "process") &&
      !activityMustStayVisible(item);
    const last = groups.at(-1);
    if (activity && last?.activity && last.turnKey === item.turnKey)
      last.items.push(item);
    else
      groups.push({
        id: item.id,
        activity,
        turnKey: item.turnKey,
        items: [item],
      });
  }
  return groups;
}

/** One presentation scope per owned turn, with its original linear fragments.
 * Ordinary/unknown rows between fragments are never made foldable. */
export function projectTurnWork<T extends ActivityRow>(
  items: T[],
  first: number,
) {
  const groups = groupActivity(items.slice(first));
  const facts = new Map<string, { count: number; elapsedMs?: number }>();
  for (const item of items) {
    if (!item.turnKey) continue;
    if (
      item.kind !== "tool" &&
      (item.kind !== "assistant" || item.elapsedMs === undefined)
    )
      continue;
    const summary = facts.get(item.turnKey) ?? { count: 0 };
    if (item.kind === "tool") summary.count++;
    else summary.elapsedMs = item.elapsedMs;
    facts.set(item.turnKey, summary);
  }
  const result: {
    turnKey?: string;
    count: number;
    elapsedMs?: number;
    groups: typeof groups;
  }[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < groups.length;) {
    const g = groups[i];
    const key = g.turnKey;
    if (!key || seen.has(key) || (!g.activity && g.items[0].kind !== "tool")) {
      result.push({ count: 0, groups: [{ ...g, activity: false }] });
      i++;
      continue;
    }
    let end = i + 1;
    let lastOwned = end;
    for (; end < groups.length; end++) {
      if (groups[end].turnKey) {
        if (groups[end].turnKey !== key) break;
        if (groups[end].activity || groups[end].items[0].kind === "tool")
          lastOwned = end + 1;
      }
    }
    seen.add(key);
    result.push({
      turnKey: key,
      count: facts.get(key)?.count ?? 0,
      elapsedMs: facts.get(key)?.elapsedMs,
      groups: groups.slice(i, lastOwned),
    });
    i = lastOwned;
  }
  return result;
}

/** A completed work disclosure is not the owner of warnings or produced diffs. */
export function activityMustStayVisible(item: {
  kind: string;
  text?: string;
  detail?: string;
  error?: boolean;
  activity?: ToolActivity;
  patch?: PatchDetails;
}): boolean {
  if (item.kind !== "tool") return false;
  if (
    item.error ||
    item.activity?.command ||
    (item.activity &&
      [
        "failure",
        "rejected",
        "aborted",
        "skipped",
        "awaiting_approval",
        "unknown",
      ].includes(item.activity.state))
  )
    return true;
  const patch =
    item.patch ??
    patchView(item.text ?? "", item.activity?.arguments ?? "", item.detail);
  return !!patch?.confirmed;
}

/** Keep raw invocation parameters in the explicit detail view, including command
 * strings that may carry sensitive input. No synthesized host-safe label exists. */
export function toolPresentation(
  item: { text: string; activity?: ToolActivity },
  t: Translate = chinese,
) {
  const labels: Record<string, [string, string, string]> = {
    wait_command: [
      "等待命令结束",
      "Wait for command completion",
      "等待命令結束",
    ],
    poll_command: ["读取命令进展", "Read command progress", "讀取命令進展"],
    stop_command: ["停止命令", "Stop command", "停止命令"],
    run_command: ["运行命令", "Run command", "執行命令"],
    read_file: ["读取文件", "Read file", "讀取檔案"],
    list_files: ["列出文件", "List files", "列出檔案"],
    search_code: ["搜索代码", "Search code", "搜尋程式碼"],
    search: ["搜索", "Search", "搜尋"],
    apply_patch: ["修改文件", "Edit files", "修改檔案"],
    get_turn_diff: ["查看本轮改动", "Review turn changes", "查看本輪改動"],
  };
  const label = Object.hasOwn(labels, item.text)
    ? labels[item.text]
    : undefined;
  return {
    label: label ? t(...label) : item.text,
    technical: label ? item.text : "",
  };
}
