/** Display-only facts shared by live rows and saved snapshots. */
export type ToolActivity = {
  state:
    | "queued"
    | "reviewing"
    | "awaiting_approval"
    | "running"
    | "success"
    | "failure"
    | "rejected"
    | "skipped"
    | "aborted"
    | "unknown";
  arguments?: string;
  approval?: {
    mode: string;
    version: number;
    decision?: string;
    source: string;
    start_admitted: boolean;
    risk?: string;
    authorization?: string;
    rationale?: string;
    failure?: string;
  };
  truncated?: boolean;
};
export type Translate = (zh: string, en: string, hant: string) => string;
const chinese: Translate = (zh) => zh;
export function toolStatusLabel(
  a: ToolActivity,
  t: Translate = chinese,
): string {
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
  kind: "wait" | "retry_wait" | "retry";
  attempt?: number;
  delayMs?: number;
};
export function activityHintLabel(
  h: ActivityHint,
  t: Translate = chinese,
): string {
  if (h.kind === "wait")
    return t(
      "模型仍在响应，已超过等待提示阈值",
      "The model is still responding beyond the waiting threshold",
      "模型仍在回應，已超過等待提示閾值",
    );
  if (h.kind === "retry_wait")
    return t(
      `暂时无法响应，准备重试${h.attempt ? "（已尝试 " + h.attempt + " 次）" : ""}`,
      `Temporarily unavailable. Preparing retry${h.attempt ? " after " + h.attempt + " attempts" : ""}`,
      `暫時無法回應，準備重試${h.attempt ? "（已嘗試 " + h.attempt + " 次）" : ""}`,
    );
  return t(
    `正在重试${h.attempt ? "（第 " + h.attempt + " 次）" : ""}`,
    `Retrying${h.attempt ? " (attempt " + h.attempt + ")" : ""}`,
    `正在重試${h.attempt ? "（第 " + h.attempt + " 次）" : ""}`,
  );
}
export function patchView(tool: string, args: string, output?: string) {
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

export type PatchDetails = NonNullable<ReturnType<typeof patchView>>;

/** Only explicitly scoped adjacent process/tool entries share a group. Unknown
 * historical boundaries stay individual, and messages retain their order. */
export function groupActivity<
  T extends {
    id: string;
    kind: string;
    turnKey?: string;
    text?: string;
    detail?: string;
    error?: boolean;
    activity?: ToolActivity;
    patch?: PatchDetails;
  },
>(items: T[]) {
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
