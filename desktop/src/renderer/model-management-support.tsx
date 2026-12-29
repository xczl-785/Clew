import {
  Checkbox,
  Dialog,
  DialogContent,
  DialogTitle,
  Select,
  SelectValue,
  SelectTrigger,
  SelectContent,
  SelectItem,
} from "./ui";
import { settingsText as st } from "./settings-locales";
import { useId, useRef, type ReactNode } from "react";
import type { ModelProtocolId, ModelSetup, ModelSetupDraft } from "../shared";
import { launchableCredential } from "../model-credential";
import { modelAccessFeedback } from "./model-access-feedback";

// Source: the user's Ariadne ModelServices / ModelSettings components. Desktop
// adapts IPC and protected input; saving commits configuration first, then
// refreshes SDK model catalogs asynchronously without blocking the modal.
export const CATALOG_REFRESH_TTL_MS = 24 * 60 * 60 * 1000;
export type Snapshot = ModelSetup;
export type Service = Snapshot["services"][number];
export type Provider = Snapshot["providers"][number];
export type Profile = Snapshot["profiles"][number];
export type Notice = {
  kind: "error" | "info";
  text: string;
  manageUsage?: boolean;
};
type Result = { ok: boolean; error?: unknown };
export type Run = (
  action: () => Promise<Snapshot | { status: "passed" } | void>,
  message?: string,
  onError?: (error: unknown) => boolean,
) => Promise<Result>;
export const protocolNames: Record<ModelProtocolId, string> = {
  chat_completions: "Chat Completions",
  responses: "Responses",
  gemini_generate_content: "Google GenerateContent",
  anthropic_messages: "Anthropic Messages",
};
export const customProtocols = [
  "responses",
  "chat_completions",
  "anthropic_messages",
] as const;
export const allowsToolImages = (protocol: ModelSetupDraft["protocol"]) =>
  protocol === "responses" || protocol === "anthropic_messages";
export const responsesLevels = [
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
];
export const chatReasoning: Record<string, string[]> = {
  deepseek: ["low", "high", "max"],
  mimo: [],
  glm: ["low", "high", "max"],
  minimax: ["low", "medium", "high", "xhigh", "max"],
};
export const authLabel = (): Record<Service["authKind"], string> => ({
  none: st("免密钥"),
  environment: st("环境变量"),
  protected: "API Key",
  account: st("账号授权"),
  google_adc: "Google ADC",
});
export function errorCode(error: unknown) {
  return (error instanceof Error ? error.message : String(error)).match(
    /\b(?:model_access_[a-z0-9_]+|google_[a-z0-9_]+|invalid_model_setup|shared_service_confirmation|protected_credential_unsupported|credential_scope_changed|credential_storage|backup_unavailable|probe_destination|probe_profile|probe_credential|probe_failed|version_conflict|confirmation_cancelled|model_setup_busy|protected_path|config_unavailable|catalog_failed|catalog_timeout|catalog_credential|account_disconnect_failed|custom_name_read_only)\b/,
  )?.[0];
}
export function issue(error: unknown): Notice {
  const code = errorCode(error);
  const messages: Record<string, string> = {
    invalid_model_setup: st(
      "无法保存这些设置。请核对地址、协议、模型 ID 和容量参数。",
    ),
    shared_service_confirmation: st(
      "此变更会影响使用该服务的模型配置，请核对后确认。",
    ),
    protected_credential_unsupported: st(
      "这台电脑暂不支持保存 API Key。已有凭据未改动。",
    ),
    credential_scope_changed: st(
      "API 端点已改变，请为新端点设置 API Key，不能沿用原端点的凭据。",
    ),
    credential_storage: st("未能保存 API Key。配置未提交，请重试。"),
    backup_unavailable: st("没有可恢复的有效备份。当前文件未被覆盖。"),
    probe_destination: st(
      "API 端点不符合连接要求。远程服务请使用 HTTPS，本机 HTTP 使用 127.0.0.1 或 [::1]。",
    ),
    probe_profile: st("此模型已不可用，请重新读取配置。"),
    probe_credential: st("未能准备测试凭据，请核对连接设置。"),
    probe_failed: st("连接检查未通过，请核对 API 端点、协议、模型 ID 和凭据。"),
    version_conflict: st(
      "配置已在其他客户端更新。草稿仍保留，请读取最新配置、核对后重试。",
    ),
    confirmation_cancelled: st("已取消，未提交更改。"),
    model_setup_busy: st("另一项模型设置操作正在进行，请稍后重试。"),
    protected_path: st("此位置的配置受保护，不能从桌面写入。"),
    config_unavailable: st("暂时无法读取配置，原文件未改动。"),
    catalog_failed: st("模型列表读取失败。已保存的凭据未改动，可直接重试。"),
    catalog_timeout: st("模型列表读取超时。已保存的凭据未改动，可直接重试。"),
    catalog_credential: st("刷新目录所需的凭据不可用，已保存的服务未改动。"),
    custom_name_read_only: st("已创建的自定义接入不能改名。"),
  };
  return {
    kind: code === "confirmation_cancelled" ? "info" : "error",
    text:
      modelAccessFeedback(code, "probe", st) ||
      (code && messages[code]) ||
      st("操作未完成，请重试。"),
  };
}
export function connected(service: Service) {
  return service.connected ?? launchableCredential(service.credentialStatus);
}
export function keyEndpointReady(value: string) {
  try {
    const url = new URL(value);
    return (
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash &&
      (url.protocol === "https:" ||
        (url.protocol === "http:" &&
          ["127.0.0.1", "[::1]"].includes(url.hostname)))
    );
  } catch {
    return false;
  }
}
export function serviceName(service: Service, providers: Provider[]) {
  return (
    service.label ||
    service.displayName ||
    providers.find((p) => p.backend === service.backend)?.label ||
    (service.authKind === "account" ? "ChatGPT" : service.id)
  ).replace(/ SDK$/, "");
}
export function Feedback({ notice }: { notice?: Notice }) {
  return notice ? (
    <p
      data-testid="model-setup-notice"
      className={`model-feedback m-0 rounded-lg border border-subtle bg-surface px-3 py-2.5 text-sm leading-[1.6] wrap-anywhere ${notice.kind === "error" ? "model-error text-danger" : "model-notice text-primary"}`}
      role={notice.kind === "error" ? "alert" : "status"}
    >
      {notice.text}
    </p>
  ) : null;
}

export function AdditionalToolsControl({
  enabled,
  onChange,
}: {
  enabled: boolean;
  onChange: (enabled: boolean) => void;
}) {
  const helpId = useId();
  return (
    <>
      <label className="model-check my-[15px] flex items-center gap-2 text-xs text-muted">
        <Checkbox
          aria-describedby={helpId}
          checked={enabled}
          onCheckedChange={(value) => onChange(value === true)}
        />
        {st("启用增量工具声明")}
      </label>
      <p
        id={helpId}
        className="model-help mt-[9px] mb-0 wrap-anywhere text-xs leading-[1.8] text-muted"
      >
        {st(
          "仅确认端点支持 Responses 增量工具声明时开启，否则中途新增工具可能报错或失效。",
        )}
      </p>
    </>
  );
}

export function ToolImageInputControl({
  protocol,
  enabled,
  onChange,
}: {
  protocol: ModelSetupDraft["protocol"];
  enabled: boolean;
  onChange: (enabled: boolean) => void;
}) {
  const help = useId();
  return (
    <>
      <label className="model-check my-[15px] flex items-center gap-2 text-xs text-muted">
        <Checkbox
          checked={enabled}
          aria-describedby={help}
          onCheckedChange={(value) => onChange(value === true)}
        />
        {st("允许工具回图")}
      </label>
      <p
        id={help}
        className="model-help mt-[9px] mb-0 wrap-anywhere text-xs leading-[1.8] text-muted"
      >
        {st(
          protocol === "anthropic_messages"
            ? "仅在确认此 Anthropic Messages 模型支持工具返回图片时启用。与用户图片输入分开。"
            : "仅在确认此 Responses 模型支持工具返回图片时启用。与用户图片输入分开。",
        )}
      </p>
    </>
  );
}

/** Model editors share a capped, scrollable standard dialog and keep Save/Cancel in view. */
export function ModelEditorDialog({
  heading,
  busy,
  close,
  children,
  testId,
}: {
  heading: string;
  busy: boolean;
  close: () => void;
  children: ReactNode;
  testId?: string;
}) {
  const origin = useRef(document.activeElement as HTMLElement | null);
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <DialogContent
        className="model-custom-dialog @container/models-panel box-border flex w-[min(560px,calc(100vw-24px))] max-h-[calc(100dvh-24px)] max-w-none min-h-0 flex-col overflow-hidden rounded-[13px] bg-raised p-0 text-primary"
        data-testid={testId}
        hideClose
        aria-describedby={undefined}
        onEscapeKeyDown={(event) => {
          if (busy) event.preventDefault();
        }}
        onPointerDownOutside={(event) => event.preventDefault()}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (origin.current?.isConnected)
            origin.current.focus({ preventScroll: true });
        }}
      >
        <header className="shrink-0 border-b border-subtle px-4 py-3">
          <DialogTitle className="m-0 p-0 text-lg font-semibold">
            {heading}
          </DialogTitle>
        </header>
        {children}
      </DialogContent>
    </Dialog>
  );
}

export function ModelFieldSelect({
  label,
  value,
  choices,
  disabled,
  testId,
  onValueChange,
}: {
  label: string;
  value: string;
  choices: readonly { value: string; label: string }[];
  disabled?: boolean;
  testId?: string;
  onValueChange: (value: string) => void;
}) {
  return (
    <Select value={value} disabled={disabled} onValueChange={onValueChange}>
      <SelectTrigger
        className="h-[38px] w-full bg-raised px-2.5"
        aria-label={label}
        data-testid={testId}
      >
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {choices.map((choice) => (
          <SelectItem value={choice.value} key={choice.value}>
            {choice.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
