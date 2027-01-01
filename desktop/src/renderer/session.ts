import type { Entry, MessageAction } from "../shared";
import { positiveSequence, sameEditInput } from "../edit-input-facts.ts";
import {
  commandFact,
  commandKey,
  projectCommands,
  disconnectedCommands,
} from "./command-activity.ts";
import type {
  CommandActivity,
  PatchDetails,
  ToolActivity,
} from "../transcript-facts";
import {
  activityHintLabel,
  type ActivityHint,
  type Translate,
} from "./activity.ts";
// The renderer is an observer, not an execution/persistence authority.
// A successful command response is not a new transcript entry.
export type Item = {
  id: string;
  kind: Entry["kind"] | "process";
  text: string;
  attachments?: Entry["attachments"];
  forkCutoff?: Entry["forkCutoff"];
  editInput?: Entry["editInput"];
  inputIdentity?: { inputId: string; sessionId: string; turnId: number };
  answerIdentity?: { sessionId: string; turnId: number; stepId: number };
  feedback?: Entry["feedback"];
  source_thread_id?: string;
  source_title?: string;
  source_workspace?: string;
  is_result?: boolean;
  passive?: boolean;
  peerTarget?: Entry["peerTarget"];
  toolCallKey?: string;
  detail?: string;
  error?: boolean;
  activity?: ToolActivity;
  elapsedMs?: number;
  turnKey?: string;
  pendingSteer?: boolean;
  statusFact?: "context-compacted";
  patch?: PatchDetails;
};
export type Approval = {
  request_id: number;
  tool: string;
  reason: string;
  arguments: unknown;
  scope: unknown;
  extra: unknown;
  policy: unknown;
  persistent_prefix?: string[] | null;
  forced_ask?: boolean;
};
type ContextOwner = { thread: string; session: string; turn: number };
export type ContextMeasurement = {
  tokens: number;
  capacity: number;
  compactionLimit?: number;
  source: "estimated" | "hybrid";
};
type ScopedContextMeasurement = ContextOwner & ContextMeasurement;
export type ConnectionModel = {
  model: string;
  name: string;
  reasoning?: { mode: "off" | "service_default" | "enabled"; effort?: string };
};
type ObservedModel = ContextOwner & { value: ConnectionModel | null };

type SteerPlacement = {
  inputId: string;
  text: string;
  afterId?: string;
  recordedId?: string;
  attachments?: Item["attachments"];
};

export type Live = {
  thread: string;
  activityHint: ActivityHint | null;
  stopping: boolean;
  taskKind?: "regular" | "compact";
  answerId: string | null;
  editSequence?: number;
  turn: number | null;
  status: "idle" | "running" | "finishing" | "closed";
  messages: Item[];
  commandActivities: Record<string, CommandActivity>;
  commandResumeReady: boolean;
  collaborationResultOffer?: { session: string; resultId: string };
  peerThreadOwner?: { projectId: string; threadId: string };
  peerThreadOffer?: string;
  peerTargets?: Record<string, { threadId: string; repo: string }>;
  peerWorkspaceApprovals?: { requestId: string; repo: string }[];
  steerPlacements: SteerPlacement[];
  preview: string;
  process: string;
  title: string;
  asks: Approval[];
  notice: string;
  lastSeq: number;
  childCatalogRevision: number;
  childCatalogTouched: boolean;
  // Runtime facts are private to this connection, never inferred or restored.
  contextCompaction: (ContextOwner & { active: boolean }) | null;
  contextMeasurement: ScopedContextMeasurement | null;
  observedModel: ObservedModel | null;
  outcome: string;
  /** Read-only terminal facts; not saved or used to dispatch a request. */
  failureKind: string | null;
  failureService: string | null;
  initialInput: string | null;
};
export const initial = (): Live => ({
  thread: "",
  activityHint: null,
  stopping: false,
  answerId: null,
  turn: null,
  status: "idle",
  messages: [],
  commandActivities: {},
  commandResumeReady: false,
  steerPlacements: [],
  preview: "",
  process: "",
  title: "",
  asks: [],
  notice: "",
  lastSeq: 0,
  childCatalogRevision: 0,
  childCatalogTouched: false,
  contextCompaction: null,
  contextMeasurement: null,
  observedModel: null,
  outcome: "",
  failureKind: null,
  failureService: null,
  initialInput: null,
});
// This is a local, session-scoped placement only. It never enters the
// dispatch queue or the canonical message list before a durable receipt.
export function previewSteer(
  s: Live,
  turn: number,
  inputId: string,
  text: string,
  attachments?: Item["attachments"],
): Live {
  if (s.status !== "running" || s.turn !== turn || !s.observedModel) return s;
  const placed = new Set(s.steerPlacements.map((entry) => entry.recordedId));
  const afterId = s.messages.findLast((row) => !placed.has(row.id))?.id;
  return {
    ...s,
    steerPlacements: [
      ...s.steerPlacements,
      { inputId, text, afterId, attachments },
    ],
  };
}

export function removePendingSteer(s: Live, inputId: string): Live {
  return {
    ...s,
    steerPlacements: s.steerPlacements.filter(
      (entry) => entry.recordedId || entry.inputId !== inputId,
    ),
  };
}

const committedSteers = (s: Live) =>
  s.steerPlacements.filter((entry) => entry.recordedId);

export function liveTranscript(s: Live): Item[] {
  if (!s.steerPlacements.length) return s.messages;
  const placed = new Set<string>();
  const byId = new Map(s.messages.map((row) => [row.id, row]));
  const after = new Map<string | undefined, Item[]>();
  for (const entry of s.steerPlacements) {
    const recorded = entry.recordedId && byId.get(entry.recordedId);
    if (entry.recordedId && !recorded) continue;
    const id = "steer:" + entry.inputId;
    if (recorded) placed.add(recorded.id);
    const at = after.get(entry.afterId) ?? [];
    at.push(
      recorded
        ? { ...recorded, id }
        : {
            id,
            kind: "user",
            text: entry.text,
            attachments: entry.attachments,
            pendingSteer: true,
          },
    );
    after.set(entry.afterId, at);
  }
  return [
    ...(after.get(undefined) ?? []),
    ...s.messages.flatMap((row) => [
      ...(placed.has(row.id) ? [] : [row]),
      ...(after.get(row.id) ?? []),
    ]),
  ];
}

export const obj = (v: unknown): Record<string, unknown> =>
  v && typeof v === "object" ? (v as Record<string, unknown>) : {};
const txt = (v: unknown) => (typeof v === "string" ? v : "");
const changesChildCatalog = (tool: unknown) =>
  tool === "spawn_agent" || tool === "close_agent";
const num = (v: unknown) =>
  typeof v === "number" && Number.isSafeInteger(v) ? v : 0;
function readConnectionModel(input: unknown): ConnectionModel | null {
  const raw = obj(input);
  const model = txt(raw.model);
  if (!model.trim()) return null;
  const policy = obj(raw.reasoning);
  const mode = policy.mode;
  return {
    model,
    name: txt(raw.name).trim() || model,
    ...(mode === "off" || mode === "service_default" || mode === "enabled"
      ? {
          reasoning: {
            mode,
            ...(mode === "enabled" && typeof policy.effort === "string"
              ? { effort: policy.effort }
              : {}),
          },
        }
      : {}),
  };
}

function readContextMeasurement(input: unknown): ContextMeasurement | null {
  const raw = obj(input);
  const tokens = num(raw.tokens);
  const capacity = num(raw.input_capacity_tokens);
  const compactionLimit = num(raw.auto_compact_limit_tokens);
  const source = raw.source;
  if (
    tokens !== raw.tokens ||
    tokens < 0 ||
    capacity <= 0 ||
    (source !== "estimated" && source !== "hybrid")
  )
    return null;
  return {
    tokens,
    capacity,
    source,
    ...(compactionLimit > 0 && compactionLimit <= capacity
      ? { compactionLimit }
      : {}),
  };
}

function matchingLiveTurn(
  s: Live,
  event: Record<string, unknown>,
  seq: number,
) {
  const scope = s.contextCompaction;
  return seq > 0 &&
    s.status === "running" &&
    scope &&
    s.thread === scope.thread &&
    s.turn === scope.turn &&
    event.thread === scope.thread &&
    event.session === scope.session &&
    event.turn === scope.turn
    ? scope
    : null;
}

export function detail(v: unknown): string {
  if (v == null) return "";
  if (typeof v === "string") return v;
  try {
    return JSON.stringify(v, null, 2);
  } catch {
    return "";
  }
}
// Only explicit, actionable failures get a repair target from the host's
// terminal receipt. The currently selected model is not evidence of origin.
const serviceRepairKinds = new Set([
  "google_authentication",
  "google_permission",
  "google_api_disabled",
  "google_project_or_billing",
  "google_model_or_location",
  "vertex_adc_source_unavailable",
  "vertex_adc_source_invalid",
  "vertex_adc_source_unsupported",
  "vertex_adc_token_unavailable",
]);
const failureHints = new Map([
  [
    "vertex_adc_source_unavailable",
    "找不到或无法读取标准 Google ADC。请先配置应用默认凭据；仅登录 gcloud 账号不等于设置 ADC。",
  ],
  [
    "vertex_adc_source_invalid",
    "标准 Google ADC 的格式或必需信息无效。请修复或重建标准 ADC 后再发送。",
  ],
  [
    "vertex_adc_source_unsupported",
    "当前 ADC 凭据类型不受支持。请按 Google 指南配置支持的标准 ADC。",
  ],
  [
    "vertex_adc_token_unavailable",
    "无法用标准 Google ADC 获取访问令牌。请检查 ADC 授权或重新配置标准 ADC。",
  ],
  [
    "vertex_adc_token_temporarily_unavailable",
    "暂时无法取得 Google ADC 令牌。请检查网络，稍后再发送；这不等于凭据失效。",
  ],
  [
    "vertex_adc_headers_invalid",
    "未能准备 Vertex AI 请求凭据，本次生成请求未发送。",
  ],
  [
    "vertex_adc_lease_unavailable",
    "未能取得本轮认证状态。请检查本轮已有结果后再继续。",
  ],

  [
    "google_authentication",
    "Google 未接受当前凭据。请检查此接入的密钥或标准 ADC，再重新发送。",
  ],
  [
    "google_permission",
    "Google 拒绝访问此资源。请检查此接入的项目与 IAM 权限。",
  ],
  [
    "google_api_disabled",
    "当前 Google 项目尚未启用所需 API。请核对此接入的项目配置。",
  ],
  [
    "google_project_or_billing",
    "Google 项目或计费资格不满足此次请求。请核对该项目，不必盲目更换密钥。",
  ],
  [
    "google_model_or_location",
    "Google 未找到所选模型或位置。请核对此接入的模型 ID 与位置。",
  ],
  [
    "google_rate_limited",
    "Google 暂时限制了请求或可用资源。请稍后重试；这不等同于凭据失效。",
  ],
  [
    "google_invalid_request",
    "Google 未接受请求格式。可能涉及协议或签名续接；请保留错误信息，不必更换凭据。",
  ],
  [
    "google_blocked",
    "Google 未提供可接受的回复，本轮未完成。请检查输入；未将空回复视为成功。",
  ],
  [
    "google_incomplete",
    "Google 回复未完整结束，本轮未完成。已有工具结果保留，不会自动重做。",
  ],

  [
    "model_configuration_unavailable",
    "当前模型配置或凭据不可用。本次未发送到模型服务，请核对模型和接入。",
  ],
  [
    "reasoning_selection_stale",
    "当前思考档位不可用。请选择可用档位后重试；消息未发送到模型。",
  ],
  ["siwc_usage_limit", "ChatGPT 共享用量已达上限。"],
  ["model_auth", "模型服务未接受当前认证。请检查模型接入。"],
  ["model_rate_limited", "模型服务限制了本次请求。请稍后再试。"],
  ["model_reasoning", "模型服务未接受当前思考等级。请检查配置。"],
  [
    "model_images_unsupported",
    "当前模型不支持这些图片，本次未发送到模型服务；图片仍保留在草稿。",
  ],
  ["local_rejected", "本地配置、输入或 Hook 拒绝了本次操作，并非模型服务报错。请检查对应设置与提示。"],
  ["repeated_tool_calls", "模型收到提醒后仍重复相同操作，本轮已暂停。请确认是否继续，或补充新的方向。"],
  ["model_rejected", "模型服务拒绝了本次请求。请检查模型配置或调整输入。"],
  [
    "model_request_too_large",
    "模型服务拒绝了过大的请求。可减少图片、压缩后再附，或缩短输入后重试。",
  ],
  ["model_unavailable", "本次未能连接模型服务或等待超时。请检查连接。"],
  [
    "model_empty_response",
    "模型没有返回正文或工具调用。请检查服务是否支持当前协议。",
  ],
  [
    "model_missing_terminal_event",
    "响应流结束时缺少完成事件。请检查网络或代理是否中断了传输。",
  ],
  [
    "model_incomplete_tool_identity",
    "模型返回的工具调用缺少完整的标识或名称。请检查模型的工具调用支持。",
  ],
  [
    "model_malformed_tool_arguments",
    "模型返回的工具参数格式无效。请检查模型的工具调用支持。",
  ],
  [
    "model_duplicate_tool_call_id",
    "模型在同一批调用中重复使用了工具调用 ID。请检查服务的工具调用兼容性。",
  ],
  [
    "model_provider_response_parse",
    "无法按当前协议解析模型响应。请核对接入协议，使用 clew logs 查找诊断日志。",
  ],
  [
    "model_output_limit_reached",
    "模型输出达到上限，本轮响应已截断。可以输入继续，或调高模型输出上限。",
  ],
  [
    "model_context_window_exceeded",
    "本轮响应达到模型上下文窗口上限。请缩短输入、整理上下文或切换更大容量的模型后继续。",
  ],
  ["model_refusal", "模型明确拒绝了本次响应。请调整请求后继续。"],
  ["model_provider_paused", "模型服务明确暂停了本次响应，尚未完成。本次响应未派发工具调用，可以继续。"],
  ["model_malformed_function_call", "模型服务报告函数调用格式有误。本次响应未派发工具调用，可以重试请求。"],
  [
    "model_history_projection_invalid",
    "会话历史无法转换为当前模型的请求格式。请切回原模型或新建会话。",
  ],
  ["model_stream_rate_limited", "模型服务在响应流中报告了限流。请稍后再试。"],
  [
    "model_quota_exhausted",
    "模型服务报告可用额度已耗尽。请检查账号配额或账单。",
  ],
  [
    "model_service_failed",
    "模型服务在响应流中报告错误，具体原因尚未识别。请使用 clew logs 查找诊断日志。",
  ],
  [
    "model_invalid_response",
    "模型响应无效，具体原因未明。请使用 clew logs 查找日志，核对本轮的 model_attempt_failure 记录。",
  ],
  ["history", "本轮未能使用会话记录。请重新打开会话确认状态。"],
  ["skills", "本轮未能加载技能。请检查此项目的技能配置。"],
  [
    "project_instructions",
    "本轮未能读取项目规则，未发送到模型。请检查规则文件及其读取权限。",
  ],
  ["context_limit", "本轮超过可用上下文。请缩短输入，或新建对话后继续。"],
  ["compaction", "本轮未能整理上下文。请检查模型配置，或新建对话后继续。"],
  ["persistence", "本次记录未能保存。请检查磁盘是否可写，再重新打开会话。"],
]);
export const failureHint = (kind: string | null) =>
  failureHints.get(kind ?? "") ?? "本轮未完成，未收到具体原因。";

export function fromWire(s: Live, input: unknown): Live {
  const f = obj(input);
  if (f.kind === "disconnected")
    return {
      ...s,
      status: "closed",
      commandResumeReady: false,
      collaborationResultOffer: undefined,
      peerThreadOffer: undefined,
      peerWorkspaceApprovals: [],
      messages: disconnectedCommands(s.messages),
      commandActivities: Object.fromEntries(
        Object.entries(s.commandActivities).map(([k, c]) => [
          k,
          c.resources_reclaimed
            ? c
            : {
                ...c,
                state: "unknown" as const,
                continuation: "notify" as const,
              },
        ]),
      ),
      stopping: false,
      steerPlacements: committedSteers(s),
      activityHint: null,
      turn: null,
      contextCompaction: null,
      contextMeasurement: null,
      observedModel: null,
      asks: [],
      preview: "",
      process: "",
      notice: txt(f.reason) || "连接已关闭",
      failureKind: null,
      failureService: null,
      initialInput: null,
    };
  if (f.kind === "approval") {
    const q = obj(f.request),
      n = num(q.request_id);
    if (
      typeof q.request_id !== "number" ||
      !Number.isSafeInteger(q.request_id) ||
      q.request_id < 0 ||
      s.asks.some((a) => a.request_id === n)
    )
      return s;
    return {
      ...s,
      asks: [
        ...s.asks,
        {
          request_id: n,
          tool: txt(q.tool),
          reason: txt(q.reason),
          arguments: q.arguments,
          scope: q.scope,
          extra: q.additional_permissions,
          policy: q.command_policy_reason,
          persistent_prefix:
            Array.isArray(q.persistent_prefix) &&
            q.persistent_prefix.every(
              (token): token is string => typeof token === "string",
            )
              ? q.persistent_prefix
              : undefined,
          forced_ask: q.forced_ask === true,
        },
      ],
    };
  }
  if (f.kind === "approval_invalidated")
    return { ...s, asks: s.asks.filter((a) => a.request_id !== f.request_id) };
  if (f.kind === "approval_failed")
    return {
      ...s,
      asks: s.asks.filter((a) => a.request_id !== f.request_id),
      notice: txt(f.reason) || "该请求已失效",
    };
  if (f.kind !== "event") return s;
  const e = obj(f.event),
    seq = num(f.seq),
    t = txt(e.type),
    turn = num(e.turn);
  if (seq > 0 && seq <= s.lastSeq) return s;
  // Only transient snapshots use zero. Old previews cannot resurrect a finished turn.
  if (!seq && (s.turn !== turn || s.status !== "running")) return s;
  if (
    t !== "turn_started" &&
    txt(e.thread) &&
    s.thread &&
    e.thread !== s.thread
  )
    return seq > 0 ? { ...s, lastSeq: seq } : s;
  if (
    t.startsWith("tool_") &&
    txt(e.session) &&
    s.observedModel &&
    (e.session !== s.observedModel.session || turn !== s.observedModel.turn)
  )
    return seq > 0 ? { ...s, lastSeq: seq } : s;
  // These Trace phase/terminal facts are scoped; delivery, preview, child and
  // unscoped turn_result receipts keep their existing independent contracts.
  const phaseEvent = [
    "model_requested",
    "model_wait_threshold",
    "model_retry_scheduled",
    "model_retry_started",
    "model_returned_tool_calls",
    "model_returned_final_answer",
    "model_failed",
    "compaction_started",
    "compaction_wait_threshold",
    "compaction_retry_scheduled",
    "compaction_retry_started",
    "compaction_succeeded",
    "compaction_failed",
  ].includes(t);
  const terminalEvent = [
    "turn_finishing",
    "turn_completed",
    "turn_cancelled",
    "turn_failed",
  ].includes(t);
  if (
    terminalEvent &&
    s.observedModel &&
    txt(e.session) &&
    (e.session !== s.observedModel.session || turn !== s.observedModel.turn)
  )
    return seq > 0 ? { ...s, lastSeq: seq } : s;
  if (phaseEvent && !matchingLiveTurn(s, e, seq))
    return seq > 0 ? { ...s, lastSeq: seq } : s;
  let next = s;
  if (seq > 0) next = { ...s, lastSeq: seq, thread: txt(e.thread) || s.thread };
  const append = (it: Item): Live => ({
    ...next,
    messages: [
      ...next.messages,
      {
        ...it,
        turnKey: next.observedModel
          ? JSON.stringify([
              next.observedModel.session,
              next.observedModel.turn,
            ])
          : undefined,
      },
    ],
  });
  switch (t) {
    case "peer_workspace_approval": {
      const requestId = txt(e.request_id),
        repo = txt(e.repo);
      if (!seq || !requestId || !repo) return next;
      return {
        ...next,
        peerWorkspaceApprovals: [
          ...(next.peerWorkspaceApprovals ?? []).filter(
            (a) => a.requestId !== requestId,
          ),
          { requestId, repo },
        ],
      };
    }
    case "peer_workspace_approval_closed":
      return {
        ...next,
        peerWorkspaceApprovals: next.peerWorkspaceApprovals?.filter(
          (a) => a.requestId !== e.request_id,
        ),
      };
    case "peer_thread_dispatched": {
      const target = txt(e.target_thread_id),
        repo = txt(e.target_repo),
        call = txt(e.call_id),
        dispatchId = txt(e.dispatch_id);
      if (!seq || !target || !repo || !call) return next;
      const key = "tool:" + turn + ":" + e.step + ":" + call;
      const peerTarget = {
        threadId: target,
        repo,
        ...(dispatchId ? { dispatchId } : {}),
      };
      return {
        ...next,
        peerTargets: {
          ...next.peerTargets,
          [JSON.stringify([e.session, turn, e.step, call])]: peerTarget,
        },
        messages: next.messages.map((m) =>
          m.id === key ? { ...m, peerTarget } : m,
        ),
      };
    }
    case "peer_thread_message": {
      const dispatch = txt(e.id),
        source = txt(e.source_thread_id),
        workspace = txt(e.source_workspace);
      if (
        !seq ||
        !dispatch ||
        !source ||
        !workspace ||
        typeof e.text !== "string"
      )
        return next;
      if (next.messages.some((row) => row.id === "peer:" + dispatch))
        return next;
      return append({
        id: "peer:" + dispatch,
        kind: "peer_thread",
        text: e.text,
        source_thread_id: source,
        source_title: txt(e.source_title),
        source_workspace: workspace,
        is_result: e.is_result === true,
      });
    }
    case "peer_thread_offer": {
      const projectId = txt(e.project_id),
        threadId = txt(e.thread);
      if (!seq || !projectId || !threadId) return next;
      if (e.dispatch_id === null)
        return {
          ...next,
          peerThreadOwner: { projectId, threadId },
          peerThreadOffer: undefined,
        };
      const dispatch = txt(e.dispatch_id);
      if (!dispatch || dispatch.length > 256) return next;
      return {
        ...next,
        peerThreadOwner: { projectId, threadId },
        peerThreadOffer: dispatch,
      };
    }
    case "collaboration_result_offer": {
      if (!seq) return next;
      if (e.result_id === null && e.session === null)
        return { ...next, collaborationResultOffer: undefined };
      const session = txt(e.session),
        resultId = txt(e.result_id);
      if (
        !session ||
        session.length > 256 ||
        !resultId ||
        resultId.length > 256
      )
        return next;
      return { ...next, collaborationResultOffer: { session, resultId } };
    }
    case "session_notice": {
      const item: Item = {id:`session-notice-${seq ?? next.messages.length}`, kind:"status", text:String(e.message ?? "")};
      return {...next, messages:[...next.messages, item]};
    }
    case "hook_notice": {
      const item: Item = {id:"hook-latest", kind:"status", text:`Hook ${String(e.event ?? "")}: ${String(e.message ?? "")}`};
      return {...next, messages:[...next.messages.filter((m) => m.id !== "hook-latest"), item]};
    }
    case "command_activity": {
      const fact = commandFact(e);
      if (
        !seq ||
        !fact ||
        (next.observedModel && fact.session !== next.observedModel.session)
      )
        return next;
      const old = next.commandActivities[commandKey(fact)];
      if (old?.resources_reclaimed && !fact.resources_reclaimed) return next;
      const commandActivities = {
        ...next.commandActivities,
        [commandKey(fact)]: fact,
      };
      return {
        ...next,
        commandActivities,
        messages: projectCommands(next.messages, commandActivities),
      };
    }
    case "edit_committed":
      // Rust appends the replacement before issuing this barrier and emits
      // the replacement turn's normal events after it. Drop only the old
      // connection overlay; the application reloads the bounded prefix.
      if (!positiveSequence(e.sequence)) return next;
      return {
        ...initial(),
        lastSeq: seq,
        thread: next.thread,
        title: next.title,
        editSequence: e.sequence,
      };
    case "turn_started": {
      if (!seq) return s;
      const thread = txt(e.thread),
        session = txt(e.session);
      const scoped = !!thread && !!session && e.turn === turn && turn >= 0;
      const observed = s.observedModel;
      if (
        observed &&
        (!scoped ||
          thread !== observed.thread ||
          session !== observed.session ||
          turn <= observed.turn)
      )
        return { ...s, lastSeq: seq };
      const observedModel =
        scoped && (!s.thread || s.thread === thread)
          ? { thread, session, turn, value: readConnectionModel(e.model) }
          : null;
      return {
        ...next,
        status: "running",
        commandResumeReady: false,
        stopping: false,
        taskKind:
          e.task_kind === "compact" || e.task_kind === "regular"
            ? e.task_kind
            : undefined,
        steerPlacements: committedSteers(s),
        answerId: null,
        activityHint: null,
        turn,
        notice: "",
        outcome: "",
        failureKind: null,
        failureService: null,
        initialInput: null,
        childCatalogTouched: false,
        contextCompaction:
          seq > 0 && thread && session && e.turn === turn && turn >= 0
            ? { thread, session, turn, active: false }
            : null,
        contextMeasurement: null,
        observedModel,
        preview: "",
        process: "",
      };
    }
    case "turn_finishing":
      return {
        ...next,
        status: "finishing",
        activityHint: null,
        contextCompaction: null,
      };
    case "context_tokens_measured": {
      const scope = matchingLiveTurn(s, e, seq);
      if (!scope || scope.active) return seq > 0 ? { ...s, lastSeq: seq } : s;
      const sample = readContextMeasurement(e.context);
      return {
        ...next,
        contextMeasurement: sample
          ? {
              thread: scope.thread,
              session: scope.session,
              turn: scope.turn,
              ...sample,
            }
          : null,
      };
    }
    case "compaction_started":
    case "compaction_succeeded":
    case "compaction_failed": {
      const scope = matchingLiveTurn(s, e, seq);
      if (!scope) return seq > 0 ? { ...s, lastSeq: seq } : s;
      // This required success observation follows the same durable checkpoint
      // that read-only history projects after detaching from the live writer.
      return {
        ...(t === "compaction_succeeded"
          ? append({
              id: "e" + seq,
              kind: "status",
              text: "上下文已压缩",
              statusFact: "context-compacted",
            })
          : next),
        contextCompaction: { ...scope, active: t === "compaction_started" },
        activityHint: {
          kind:
            t === "compaction_started"
              ? "compacting"
              : t === "compaction_succeeded"
                ? "compacted"
                : "compaction_failed",
          compaction: true,
        },
        // The pre-compaction measurement describes an earlier assembled input.
        // Success and failure are phase signals, not replacement measurements.
        contextMeasurement: null,
      };
    }
    case "input_recorded": {
      const id = "e" + seq;
      const inputId = txt(e.input_id);
      const owner = s.observedModel;
      if (owner && txt(e.session) && e.session !== owner.session) return next;
      const match =
        seq > 0 &&
        owner &&
        s.turn === owner.turn &&
        e.thread === owner.thread &&
        e.session === owner.session &&
        e.turn === owner.turn &&
        inputId &&
        s.steerPlacements.find((entry) => entry.inputId === inputId);
      if (match && match.recordedId) return next;
      return {
        ...append({
          id,
          kind: "user",
          text: txt(e.content),
          attachments: e.attachments as Entry["attachments"],
          inputIdentity:
            inputId && txt(e.session) && positiveSequence(e.turn)
              ? { inputId, sessionId: txt(e.session), turnId: e.turn }
              : undefined,
        }),
        steerPlacements: match
          ? s.steerPlacements.map((entry) =>
              entry === match ? { ...entry, text: "", recordedId: id } : entry,
            )
          : s.steerPlacements,
        title: s.title || txt(e.content).split(/\r?\n/)[0].slice(0, 60),
        initialInput:
          s.initialInput ??
          (matchingLiveTurn(s, e, seq) && txt(e.content)
            ? txt(e.content)
            : null),
      };
    }
    case "compaction_wait_threshold":
    case "compaction_retry_scheduled":
    case "compaction_retry_started":
    case "model_wait_threshold":
    case "model_retry_scheduled":
    case "model_retry_started": {
      const compaction = t.startsWith("compaction_");
      const hint = s.activityHint;
      if (
        compaction
          ? !s.contextCompaction?.active
          : !hint ||
            hint.compaction ||
            hint.step !== (Number.isSafeInteger(e.step) ? e.step : undefined) ||
            !["thinking", "wait", "retry_wait", "retry"].includes(hint.kind)
      )
        return next;
      // The runtime emits the once-per-request threshold during backoff too.
      // It is not a new attempt and must not replace the more specific phase.
      if (t.endsWith("wait_threshold") && hint?.kind === "retry_wait")
        return next;
      return {
        ...next,
        activityHint: {
          kind: t.endsWith("wait_threshold")
            ? "wait"
            : t.endsWith("retry_scheduled")
              ? "retry_wait"
              : "retry",
          compaction,
          step: compaction ? undefined : hint?.step,
          attempt: Number.isSafeInteger(e.failed_attempt)
            ? (e.failed_attempt as number)
            : Number.isSafeInteger(e.attempt)
              ? (e.attempt as number)
              : undefined,
          delayMs: Number.isSafeInteger(e.delay_millis)
            ? (e.delay_millis as number)
            : undefined,
        },
      };
    }
    case "model_requested": {
      const step = Number.isSafeInteger(e.step)
        ? (e.step as number)
        : undefined;
      if (
        s.contextCompaction?.active ||
        (step !== undefined &&
          s.activityHint?.step !== undefined &&
          step < s.activityHint.step)
      )
        return next;
      return { ...next, activityHint: { kind: "thinking", step } };
    }
    case "model_returned_tool_calls":
    case "model_returned_final_answer":
    case "model_failed":
      if (
        s.contextCompaction?.active ||
        (s.activityHint?.step !== undefined && s.activityHint.step !== e.step)
      )
        return next;
      return {
        ...next,
        activityHint: {
          kind:
            t === "model_returned_tool_calls"
              ? "tools"
              : t === "model_returned_final_answer"
                ? "committing"
                : "request_failed",
          step: Number.isSafeInteger(e.step) ? (e.step as number) : undefined,
        },
      };
    case "assistant_committed":
      return {
        ...append({
          id: "e" + seq,
          kind: "assistant",
          text: txt(e.content),
          answerIdentity:
            txt(e.session) &&
            positiveSequence(e.turn) &&
            positiveSequence(e.step)
              ? { sessionId: txt(e.session), turnId: e.turn, stepId: e.step }
              : undefined,
        }),
        answerId: "e" + seq,
        activityHint: null,
        preview: "",
      };
    case "assistant_process_committed":
      return {
        ...append({ id: "e" + seq, kind: "process", text: txt(e.content) }),
        process: "",
      };
    case "preview":
      return { ...next, preview: txt(e.text) };
    case "process_preview":
      return {
        ...next,
        process: Array.isArray(e.items)
          ? e.items.map((v) => txt(obj(v).content)).join("\n")
          : "",
      };
    case "preview_started":
    case "preview_withdrawn":
      return { ...next, preview: "", process: "" };
    case "tool_invocation": {
      // The production invocation frame carries call/step/turn, but no
      // session. The same writer's scoped TurnStarted already identifies it.
      const session =
        txt(e.session) ||
        (next.observedModel?.turn === turn ? next.observedModel.session : "");
      return {
        ...append({
          id: "tool:" + turn + ":" + e.step + ":" + e.call,
          kind: "tool",
          text: txt(e.tool) || "工具调用",
          toolCallKey:
            session &&
            positiveSequence(turn) &&
            positiveSequence(e.step) &&
            (positiveSequence(e.call) || txt(e.call))
              ? JSON.stringify([session, turn, e.step, String(e.call)])
              : undefined,
          peerTarget:
            next.peerTargets?.[
              JSON.stringify([session, turn, e.step, String(e.call)])
            ],
          activity: {
            state: "queued",
            arguments: txt(e.arguments),
            truncated: e.arguments_truncated === true,
          },
        }),
        childCatalogTouched:
          next.childCatalogTouched || changesChildCatalog(e.tool),
      };
    }
    case "tool_review":
    case "tool_started":
    case "tool_queued":
    case "tool_finished":
    case "tool_rejected":
    case "tool_skipped":
    case "tool_aborted": {
      const key = "tool:" + turn + ":" + e.step + ":" + e.call;
      const states: Record<string, ToolActivity["state"]> = {
        tool_review: e.mode === "auto" ? "reviewing" : "awaiting_approval",
        tool_started: "running",
        tool_queued: "queued",
        tool_finished: e.outcome === "success" ? "success" : "failure",
        tool_rejected: "rejected",
        tool_skipped: "skipped",
        tool_aborted: "aborted",
      };
      return {
        ...next,
        activityHint:
          t === "tool_started" &&
          next.status === "running" &&
          !next.contextCompaction?.active
            ? {
                kind: "tools",
                step: Number.isSafeInteger(e.step)
                  ? (e.step as number)
                  : undefined,
              }
            : next.activityHint,
        messages: next.messages.map((it) =>
          it.id === key && it.activity && it.detail === undefined
            ? { ...it, activity: { ...it.activity, state: states[t] } }
            : it,
        ),
      };
    }
    case "tool_output": {
      const key = "tool:" + turn + ":" + e.step + ":" + e.call,
        ix = next.messages.map((i) => i.id).lastIndexOf(key);
      if (ix < 0)
        return append({
          id: "e" + seq,
          kind: "tool",
          text: "工具输出",
          detail: txt(e.content),
          error: !!(e.is_error ?? e.error),
        });
      const messages = next.messages.slice();
      messages[ix] = {
        ...messages[ix],
        activity: {
          ...messages[ix].activity,
          state: (e.is_error ?? e.error) ? "failure" : "success",
          approval:
            e.approval && typeof e.approval === "object"
              ? (e.approval as ToolActivity["approval"])
              : undefined,
        },
        detail: txt(e.content),
        error: !!(e.is_error ?? e.error),
      };
      let commandActivities = next.commandActivities;
      // The bounded observation returned by run_command is not process completion.
      // Only a host activity fact can promise automatic continuation.
      if (
        messages[ix].text === "run_command" &&
        !messages[ix].activity?.command
      ) {
        try {
          const output = JSON.parse(txt(e.content));
          if (
            output.status === "running" &&
            typeof output.process_id === "string"
          ) {
            const fact = commandFact({
              thread: e.thread,
              session: e.session,
              source_turn: turn,
              source_step: e.step,
              source_call_id: e.call,
              process_id: output.process_id,
              state: "running",
              exit_code: null,
              stop_reason: null,
              resources_reclaimed: false,
              continuation: "notify",
            });
            if (fact)
              commandActivities = {
                ...commandActivities,
                [commandKey(fact)]: fact,
              };
          }
        } catch {}
      }
      return {
        ...next,
        commandActivities,
        messages: projectCommands(messages, commandActivities),
        // A matching observed tool output tells us to reread the shared
        // catalog, never to infer that a child exists or is still executing.
        childCatalogRevision: changesChildCatalog(messages[ix].text)
          ? seq
          : next.childCatalogRevision,
      };
    }
    case "turn_completed":
    case "turn_cancelled":
    case "turn_failed":
      return {
        ...next,
        status: "idle",
        commandResumeReady: false,
        stopping: false,
        steerPlacements: committedSteers(s),
        activityHint: null,
        turn: null,
        contextCompaction: null,
        childCatalogRevision:
          s.turn !== null && s.childCatalogTouched
            ? seq
            : next.childCatalogRevision,
        childCatalogTouched: false,
        preview: "",
        process: "",
        asks: [],
        initialInput: t === "turn_failed" ? s.initialInput : null,
        outcome:
          t === "turn_cancelled"
            ? "已停止"
            : t === "turn_failed"
              ? "本轮失败"
              : "已完成",
      };
    case "turn_result": {
      const messages = next.messages.slice();
      if (
        e.outcome === "completed" &&
        Number.isSafeInteger(e.elapsed_ms) &&
        (e.elapsed_ms as number) >= 0
      ) {
        const ix = messages.findIndex((it) => it.id === next.answerId);
        if (ix >= 0)
          messages[ix] = { ...messages[ix], elapsedMs: e.elapsed_ms as number };
      }
      return {
        ...next,
        messages,
        status: "idle",
        commandResumeReady: e.outcome === "completed",
        stopping: false,
        steerPlacements: committedSteers(s),
        activityHint: null,
        turn: null,
        contextCompaction: null,
        childCatalogRevision:
          s.turn !== null && s.childCatalogTouched
            ? seq
            : next.childCatalogRevision,
        childCatalogTouched: false,
        asks: [],
        peerWorkspaceApprovals: [],
        preview: "",
        process: "",
        initialInput: e.outcome === "failed" ? s.initialInput : null,
        failureService:
          e.outcome === "failed" &&
          serviceRepairKinds.has(txt(e.failure_kind)) &&
          txt(e.failure_service).length <= 512
            ? txt(e.failure_service) || null
            : null,
        failureKind:
          e.outcome === "failed" && failureHints.has(txt(e.failure_kind))
            ? txt(e.failure_kind)
            : null,
        outcome:
          txt(e.outcome) === "failed"
            ? "本轮失败"
            : txt(e.outcome) === "cancelled"
              ? "已停止"
              : e.task_kind === "compact"
                ? e.compacted === false
                  ? "当前没有可压缩的内容"
                  : "上下文已压缩"
                : "已完成",
      };
    }
    default:
      return next;
  }
}
/** Associate Rust's durable action facts, never assistant display text. */
export function mergeMessageActions(
  state: Live,
  actions: MessageAction[],
): Live {
  const input = actions.find((action) => action.editInput)?.editInput;
  const answers = new Map(
    actions.flatMap((action) =>
      action.forkCutoff === undefined
        ? []
        : [
            [
              JSON.stringify([action.sessionId, action.turnId, action.stepId]),
              action.forkCutoff,
            ] as const,
          ],
    ),
  );
  let changed = false;
  const messages = state.messages.map((row) => {
    const match = row.inputIdentity;
    const editInput =
      input &&
      match &&
      input.inputId === match.inputId &&
      input.sessionId === match.sessionId &&
      input.turnId === match.turnId
        ? input
        : undefined;
    const reply = row.answerIdentity;
    const forkCutoff =
      (reply &&
        answers.get(
          JSON.stringify([reply.sessionId, reply.turnId, reply.stepId]),
        )) ??
      row.forkCutoff;
    if (
      (editInput === undefined
        ? row.editInput === undefined
        : !!row.editInput && sameEditInput(editInput, row.editInput)) &&
      forkCutoff === row.forkCutoff
    )
      return row;
    changed = true;
    return { ...row, editInput, forkCutoff };
  });
  return changed ? { ...state, messages } : state;
}
const lives = new Map<string, Live>(),
  watchers = new Map<string, Set<() => void>>(),
  badgeWatchers = new Set<() => void>();
const blank = initial(),
  pending = new Set<string>();
let raf = 0,
  badgeDirty = false;
export function live(id: string): Live {
  return lives.get(id) || blank;
}
export function subscribe(id: string, cb: () => void) {
  let s = watchers.get(id);
  if (!s) watchers.set(id, (s = new Set()));
  s.add(cb);
  return () => {
    s!.delete(cb);
    if (!s!.size) watchers.delete(id);
  };
}
export function onBadge(fn: () => void) {
  badgeWatchers.add(fn);
  return () => {
    badgeWatchers.delete(fn);
  };
}
const flush = () => {
  raf = 0;
  for (const id of pending) watchers.get(id)?.forEach((f) => f());
  pending.clear();
  if (badgeDirty) badgeWatchers.forEach((f) => f());
  badgeDirty = false;
};
export function put(id: string, next: Live) {
  const old = live(id);
  if (old === next) return;
  lives.set(id, next);
  if (
    old.title !== next.title ||
    old.thread !== next.thread ||
    old.status !== next.status ||
    old.asks.length !== next.asks.length ||
    old.peerWorkspaceApprovals?.length !==
      next.peerWorkspaceApprovals?.length ||
    old.outcome !== next.outcome
  )
    badgeDirty = true;
  pending.add(id);
  if (!raf) raf = requestAnimationFrame(flush);
}
export function forget(id: string) {
  lives.delete(id);
  pending.add(id);
  badgeDirty = true;
  if (!raf) raf = requestAnimationFrame(flush);
}
export function frame(id: string, value: unknown) {
  put(id, fromWire(live(id), value));
}
// Called only after the exact interrupt RPC was accepted, never from model
// text. A late acknowledgement cannot mark the next turn or an ended one.
export function stopAccepted(s: Live, turn: number): Live {
  return (s.status === "running" || s.status === "finishing") && s.turn === turn
    ? { ...s, stopping: true, peerWorkspaceApprovals: [] }
    : s;
}

/** One current phase at the active transcript tail. Existing tool/approval
 * cards and committed checkpoint rows already own those facts. */
export function runtimeStatusLabel(
  s: Live,
  t: Translate = (zh) => zh,
): string | null {
  if (s.status !== "running" && s.status !== "finishing") return null;
  if (s.asks.length) return null;
  if (s.stopping) return t("正在停止", "Stopping", "正在停止");
  if (s.status === "finishing") return t("正在收尾", "Finishing", "正在收尾");
  const phase = s.activityHint;
  if (!phase || phase.kind === "tools" || phase.kind === "compacted")
    return null;
  // Once the current model has actually begun producing visible content, a
  // waiting/thinking label would describe an earlier part of the same request.
  // Keep the underlying attempt observation, and never suppress another phase.
  if (
    !phase.compaction &&
    (phase.kind === "thinking" ||
      phase.kind === "wait" ||
      phase.kind === "retry_wait" ||
      phase.kind === "retry") &&
    (s.preview.trim() || s.process.trim())
  )
    return null;
  return activityHintLabel(phase, t);
}

export function statusLabel(s: Live) {
  return s.asks.length
    ? "待审批"
    : s.status === "running"
      ? "运行中"
      : s.status === "finishing"
        ? "收尾中"
        : s.status === "closed"
          ? "已断开"
          : s.outcome || "就绪";
}

// Match only the same durable peer dispatch, then reconcile its exact turn.
// The same text in independent turns or calls is not a duplicate.
export function mergePeerTranscript(history: Item[], live: Item[]) {
  const persisted = new Map(
    history
      .filter((row) => row.kind === "peer_thread")
      .map((row) => [row.id, row]),
  );
  if (!persisted.size) return { history, live };
  const sharedTurns = new Set<string>();
  for (const row of live) {
    if (
      row.kind === "peer_thread" &&
      row.turnKey &&
      persisted.get(row.id)?.turnKey === row.turnKey
    ) {
      sharedTurns.add(row.turnKey);
    }
  }
  const covered = new Set(
    history.flatMap((row) =>
      row.kind === "assistant" &&
      row.forkCutoff &&
      row.turnKey &&
      sharedTurns.has(row.turnKey)
        ? [row.turnKey]
        : [],
    ),
  );
  const currentTools = new Map(
    live.flatMap((row) =>
      row.toolCallKey &&
      row.turnKey &&
      sharedTurns.has(row.turnKey) &&
      !covered.has(row.turnKey)
        ? [[row.toolCallKey, row] as const]
        : [],
    ),
  );
  const mergedTools = new Set<string>();
  const base = history.map((row) => {
    const running = row.toolCallKey && currentTools.get(row.toolCallKey);
    if (!running || !row.toolCallKey || row.turnKey !== running.turnKey)
      return row;
    mergedTools.add(running.id);
    // An older read may show a started call with no outcome. Keep the exact
    // live call's presentation in the already-persisted chronological slot.
    return {
      ...row,
      ...running,
      id: row.id,
      peerTarget: running.peerTarget ?? row.peerTarget,
    };
  });
  return {
    history: base,
    live: live.filter((row) => {
      if (row.kind === "peer_thread" && persisted.has(row.id)) return false;
      if (mergedTools.has(row.id)) return false;
      // The loaded history contains both accepted input and finished answer:
      // its transcript is complete across this turn, apart from local previews.
      return !row.turnKey || !covered.has(row.turnKey) || !!row.pendingSteer;
    }),
  };
}

// Project a shared history row into the renderer timeline. Routine transport
// markers do not become visible entries.
export function historyItem(item: Entry): Item | null {
  if (item.kind === "tool" && item.activity) return item;
  if (item.kind === "tool") {
    const [title, ...lines] = item.text.split("\n"),
      plain = title
        .replace(/ · Completed$/, " · 已完成")
        .replace(/ · Requested$/, " · 已请求")
        .replace(/ · Error$/, " · 失败")
        .replace(/ · Outcome unknown$/, " · 结果未知");
    return {
      ...item,
      text: plain.slice(0, 160),
      detail: lines.join("\n") || item.detail,
      error: / · Error$/.test(title),
    };
  }
  if (item.kind !== "status") return item;
  if (["Session opened", "Turn started", "Turn completed"].includes(item.text))
    return null;
  if (item.text === "Context compacted")
    return { ...item, text: "上下文已压缩", statusFact: "context-compacted" };
  const named: Record<string, string> = {
    "Turn cancelled": "本轮已停止",
    Interrupted: "连接中断",
    "Tool outcome unknown": "工具结果未知",
  };
  if (named[item.text]) return { ...item, text: named[item.text] };
  if (item.text.startsWith("Turn failed: "))
    return { ...item, text: "本轮失败：" + item.text.slice(13) };
  if (item.text.startsWith("Unconfirmed assistant message: "))
    return { ...item, text: "未确认的回复：" + item.text.slice(31) };
  if (item.text.startsWith("Agent message: "))
    return { ...item, text: "子代理消息：" + item.text.slice(15) };
  return { ...item, kind: "process" };
}
export function dispatchPolicy(
  frame: unknown,
  prevSeq: number,
): "next" | "pause" | "none" {
  const f = obj(frame);
  if (f.kind === "disconnected") return "pause";
  if (
    f.kind !== "event" ||
    num(f.seq) <= prevSeq ||
    obj(f.event).type !== "turn_result"
  )
    return "none";
  return obj(f.event).outcome === "completed" ? "next" : "pause";
}
