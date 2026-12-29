import { Button, Input, Checkbox } from "./ui";
import { settingsText as st } from "./settings-locales";
import { useState } from "react";
import type { ModelProtocolId, ModelSetupDraft } from "../shared";
import {
  type Snapshot,
  type Service,
  type Profile,
  type Notice,
  type Run,
  protocolNames,
  customProtocols,
  allowsToolImages,
  responsesLevels,
  errorCode,
  issue,
  serviceName,
  Feedback,
  ToolImageInputControl,
  ModelEditorDialog,
  ModelFieldSelect,
} from "./model-management-support";

export function ModelProfileDialog({
  snapshot,
  service,
  profile,
  candidate,
  projectId,
  busy,
  run,
  reload,
  close,
}: {
  snapshot: Snapshot;
  service: Service;
  profile?: Profile;
  candidate?: NonNullable<Service["catalogModels"]>[number];
  projectId?: string;
  busy: boolean;
  run: Run;
  reload: () => Promise<Snapshot | undefined>;
  close: () => void;
}) {
  const [version, setVersion] = useState(snapshot.version);
  const [model, setModel] = useState(profile?.model ?? candidate?.id ?? "");
  const [name, setName] = useState(
    profile?.displayName ?? candidate?.label ?? "",
  );
  const provider = snapshot.providers.find(
    (p) => p.backend === service.backend,
  );
  const protocols: readonly ModelProtocolId[] =
    service.backend === "custom"
      ? customProtocols
      : (provider?.protocols ?? ["responses", "chat_completions"]);
  const [protocol, setProtocol] = useState<ModelSetupDraft["protocol"]>(
    (provider?.protocolAutomatic ? profile?.protocolChoice : undefined) ??
      (profile?.protocol === "chat_completions" ||
      profile?.protocol === "gemini_generate_content" ||
      profile?.protocol === "anthropic_messages" ||
      profile?.protocol === "responses"
        ? profile.protocol
        : provider?.protocolAutomatic
          ? "auto"
          : (provider?.protocols[0] ?? "responses")),
  );
  const [context, setContext] = useState(
    profile?.contextWindowTokens?.toString() ?? "",
  );
  const [output, setOutput] = useState(
    profile?.maxOutputTokens?.toString() ?? "",
  );
  const [imageInput, setImageInput] = useState<
    NonNullable<ModelSetupDraft["imageInput"]>
  >(profile?.imageInput ?? "auto");
  const [toolImageInput, setToolImageInput] = useState(
    profile?.toolImageInput ?? false,
  );
  const [toolImageInputEdited, setToolImageInputEdited] = useState(false);
  const toolImageProfile =
    service.backend === "custom" && allowsToolImages(protocol);
  const [makeDefault, setMakeDefault] = useState(
    !!profile && profile.id === snapshot.defaultProfile,
  );
  const [levels, setLevels] = useState(
    profile?.reasoningSource === "declared"
      ? (profile.reasoningLevels ?? [])
      : [],
  );
  const [levelsEdited, setLevelsEdited] = useState(false);
  const [feedback, setFeedback] = useState<Notice>();
  const [conflict, setConflict] = useState(false),
    [retired, setRetired] = useState(false);
  return (
    <ModelEditorDialog
      heading={profile ? st("编辑模型") : st("添加模型")}
      busy={busy}
      close={close}
    >
      <form
        className="flex min-h-0 flex-col"
        data-testid="model-profile-form"
        onChange={(event) => {
          if ((event.target as HTMLElement).dataset.ui === "input")
            setFeedback(undefined);
        }}
        onSubmit={async (event) => {
          event.preventDefault();
          if (busy || conflict || retired) return;
          const result = await run(
            () =>
              window.clew.saveModelSetup(projectId, version, {
                serviceId: service.id,
                ...(profile ? { profileId: profile.id } : {}),
                model,
                ...(name.trim() ? { displayName: name } : {}),
                protocol,
                auth: { kind: "keep" },
                makeDefault,
                imageInput,
                ...(toolImageProfile && toolImageInputEdited
                  ? { toolImageInput }
                  : {}),
                ...(context ? { contextWindowTokens: Number(context) } : {}),
                ...(output ? { maxOutputTokens: Number(output) } : {}),
                ...(levelsEdited &&
                service.backend === "custom" &&
                protocol === "responses"
                  ? { reasoningLevels: levels }
                  : {}),
              }),
            profile ? st("模型配置已保存。") : st("模型已添加。"),
            (error) => {
              if (errorCode(error) === "version_conflict") setConflict(true);
              setFeedback(issue(error));
              return true;
            },
          );
          if (result.ok) close();
        }}
      >
        <div className="model-custom-dialog-body min-h-0 overflow-auto overscroll-contain px-4 pb-3">
          <fieldset
            className="model-configuration m-0 block min-w-0 border-0 p-0"
            disabled={busy || retired}
          >
            <p className="model-help mt-[9px] mb-0 wrap-anywhere text-xs leading-[1.8] text-muted">
              {serviceName(service, snapshot.providers)}
              {" " + st("· 手动模型配置。保存不会测试连接。")}
            </p>
            <label className="model-field my-[15px] grid min-w-0 gap-1.5 text-xs text-muted">
              {st("模型 ID")}
              <Input
                className="h-[38px] bg-raised px-2.5 disabled:bg-surface"
                required
                maxLength={256}
                value={model}
                onChange={(e) => {
                  setToolImageInput(false);
                  setToolImageInputEdited(false);
                  setModel(e.target.value);
                }}
              />
            </label>
            <label className="model-field my-[15px] grid min-w-0 gap-1.5 text-xs text-muted">
              {st("显示名称（可选）")}
              <Input
                className="h-[38px] bg-raised px-2.5 disabled:bg-surface"
                maxLength={160}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            <label className="model-field my-[15px] grid min-w-0 gap-1.5 text-xs text-muted">
              {st("协议")}
              <ModelFieldSelect
                label={st("协议")}
                value={protocol}
                disabled={busy || retired}
                choices={[
                  ...(provider?.protocolAutomatic
                    ? [{ value: "auto", label: st("自动（优先 Responses）") }]
                    : []),
                  ...protocols.map((value) => ({
                    value,
                    label: protocolNames[value],
                  })),
                ]}
                onValueChange={(value) => {
                  setFeedback(undefined);
                  setToolImageInput(false);
                  setToolImageInputEdited(false);
                  setProtocol(value as typeof protocol);
                  setLevels([]);
                  setLevelsEdited(false);
                }}
              />
            </label>
            {protocol === "auto" && profile?.protocolChoice === "auto" ? (
              <p className="model-help mt-[9px] mb-0 wrap-anywhere text-xs leading-[1.8] text-muted">
                {st("当前协议")}：
                {profile.protocol === "responses"
                  ? "Responses"
                  : "Chat Completions"}
              </p>
            ) : null}
            {service.backend === "custom" && protocol === "responses" ? (
              <fieldset className="custom-reasoning-levels m-0 flex min-w-0 flex-wrap gap-x-3.5 gap-y-[3px] rounded-control border border-subtle px-3 py-1 text-xs text-muted [&_.model-check]:my-2">
                <legend>{st("声明模型支持的思考等级（可选）")}</legend>
                {responsesLevels.map((level) => (
                  <label
                    className="model-check my-[15px] flex items-center gap-2 text-xs text-muted"
                    key={level}
                  >
                    <Checkbox
                      disabled={busy || retired}
                      checked={levels.includes(level)}
                      onCheckedChange={(checked) => {
                        setFeedback(undefined);
                        setLevelsEdited(true);
                        setLevels((current) =>
                          checked === true
                            ? [...current, level]
                            : current.filter((item) => item !== level),
                        );
                      }}
                    />
                    {level}
                  </label>
                ))}
              </fieldset>
            ) : null}
            <div className="model-form-grid grid grid-cols-2 gap-x-3.5 @max-[510px]/models-panel:grid-cols-1">
              <label className="model-field my-[15px] grid min-w-0 gap-1.5 text-xs text-muted">
                {st("图片输入")}
                <ModelFieldSelect
                  label={st("图片输入")}
                  value={imageInput}
                  disabled={busy || retired}
                  choices={[
                    { value: "auto", label: st("自动") },
                    { value: "enabled", label: st("开启") },
                    { value: "disabled", label: st("关闭") },
                  ]}
                  onValueChange={(value) => {
                    setFeedback(undefined);
                    setImageInput(value as typeof imageInput);
                  }}
                />
              </label>
              <label className="model-field my-[15px] grid min-w-0 gap-1.5 text-xs text-muted">
                {st("上下文窗口（tokens，可选）")}
                <Input
                  className="h-[38px] bg-raised px-2.5 disabled:bg-surface"
                  type="number"
                  min="2"
                  step="1"
                  value={context}
                  onChange={(e) => setContext(e.target.value)}
                />
              </label>
              <label className="model-field my-[15px] grid min-w-0 gap-1.5 text-xs text-muted">
                {st("最大输出（tokens，可选）")}
                <Input
                  className="h-[38px] bg-raised px-2.5 disabled:bg-surface"
                  type="number"
                  min="1"
                  step="1"
                  value={output}
                  onChange={(e) => setOutput(e.target.value)}
                />
              </label>
            </div>
            {toolImageProfile ? (
              <ToolImageInputControl
                protocol={protocol}
                enabled={toolImageInput}
                onChange={(enabled) => {
                  setFeedback(undefined);
                  setToolImageInput(enabled);
                  setToolImageInputEdited(true);
                }}
              />
            ) : null}
            <label className="model-check my-[15px] flex items-center gap-2 text-xs text-muted">
              <Checkbox
                disabled={busy || retired}
                checked={makeDefault}
                onCheckedChange={(checked) => {
                  setFeedback(undefined);
                  setMakeDefault(checked === true);
                }}
              />
              {st("设为共享默认模型")}
            </label>
          </fieldset>
        </div>
        <footer className="shrink-0 border-t border-subtle px-4 py-3 [&_.model-actions]:justify-end [&_.model-actions]:m-0 [&_.model-feedback]:mb-2 [&_.model-feedback]:max-h-[100px] [&_.model-feedback]:overflow-auto">
          <Feedback notice={feedback} />
          {conflict ? (
            <div className="model-shared-warning my-3.5 rounded-lg bg-warn-tint px-3.5 py-3 text-xs leading-[1.8] text-warn [&>button]:mt-2">
              <Button
                variant="secondary"
                size="sm"
                className="secondary"
                type="button"
                disabled={busy}
                onClick={async () => {
                  const fresh = await reload();
                  if (!fresh) return;
                  if (
                    fresh.status === "invalid" ||
                    !fresh.services.some((s) => s.id === service.id) ||
                    (profile &&
                      !fresh.profiles.some((p) => p.id === profile.id))
                  ) {
                    setRetired(true);
                    setConflict(false);
                    setFeedback({
                      kind: "error",
                      text: st("原服务或模型已不存在，请从最新列表重新开始。"),
                    });
                    return;
                  }
                  if (!toolImageInputEdited) {
                    const current = fresh.profiles.find(
                      (item) => item.id === profile?.id,
                    );
                    setToolImageInput(
                      current?.model === model &&
                        current.toolImageInput === true,
                    );
                  }
                  setVersion(fresh.version);
                  setConflict(false);
                  setFeedback({
                    kind: "info",
                    text: st("已读取最新配置，草稿仍保留。核对后再次保存。"),
                  });
                }}
              >
                {st("读取最新配置并保留草稿")}
              </Button>
            </div>
          ) : null}
          <div className="model-actions flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              size="sm"
              className="secondary"
              type="button"
              disabled={busy}
              onClick={close}
            >
              {st("取消")}
            </Button>
            <Button
              variant="primary"
              className="primary"
              type="submit"
              disabled={busy || conflict || retired}
            >
              {busy ? st("处理中…") : st("保存模型")}
            </Button>
          </div>
        </footer>
      </form>
    </ModelEditorDialog>
  );
}
