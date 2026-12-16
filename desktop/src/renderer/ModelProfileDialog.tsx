import { settingsText as st } from "./settings-locales";
import { useId, useLayoutEffect, useRef, useState } from "react";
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
  const dialog = useRef<HTMLDialogElement>(null),
    title = useId();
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
  useLayoutEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    return () => {
      if (node?.open) node.close();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      className="model-custom-dialog"
      aria-labelledby={title}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) close();
      }}
    >
      <header>
        <h3 id={title}>{profile ? st("编辑模型") : st("添加模型")}</h3>
      </header>
      <form
        data-testid="model-profile-form"
        onChange={() => setFeedback(undefined)}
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
        <div className="model-custom-dialog-body">
          <fieldset className="model-configuration" disabled={busy || retired}>
            <p className="model-help">
              {serviceName(service, snapshot.providers)}
              {" " + st("· 手动模型配置。保存不会测试连接。")}
            </p>
            <label className="model-field">
              {st("模型 ID")}
              <input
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
            <label className="model-field">
              {st("显示名称（可选）")}
              <input
                maxLength={160}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            <label className="model-field">
              {st("协议")}
              <select
                aria-label={st("协议")}
                value={protocol}
                onChange={(e) => {
                  setToolImageInput(false);
                  setToolImageInputEdited(false);
                  setProtocol(e.target.value as typeof protocol);
                  setLevels([]);
                  setLevelsEdited(false);
                }}
              >
                {provider?.protocolAutomatic ? (
                  <option value="auto">{st("自动（优先 Responses）")}</option>
                ) : null}
                {protocols.map((value) => (
                  <option value={value} key={value}>
                    {protocolNames[value]}
                  </option>
                ))}
              </select>
            </label>
            {protocol === "auto" && profile?.protocolChoice === "auto" ? (
              <p className="model-help">
                {st("当前协议")}：
                {profile.protocol === "responses"
                  ? "Responses"
                  : "Chat Completions"}
              </p>
            ) : null}
            {service.backend === "custom" && protocol === "responses" ? (
              <fieldset className="custom-reasoning-levels">
                <legend>{st("声明模型支持的思考等级（可选）")}</legend>
                {responsesLevels.map((level) => (
                  <label className="model-check" key={level}>
                    <input
                      type="checkbox"
                      checked={levels.includes(level)}
                      onChange={(e) => {
                        setLevelsEdited(true);
                        setLevels((current) =>
                          e.target.checked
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
            <div className="model-form-grid">
              <label className="model-field">
                {st("图片输入")}
                <select
                  value={imageInput}
                  onChange={(e) =>
                    setImageInput(e.target.value as typeof imageInput)
                  }
                >
                  <option value="auto">{st("自动")}</option>
                  <option value="enabled">{st("开启")}</option>
                  <option value="disabled">{st("关闭")}</option>
                </select>
              </label>
              <label className="model-field">
                {st("上下文窗口（tokens，可选）")}
                <input
                  type="number"
                  min="2"
                  step="1"
                  value={context}
                  onChange={(e) => setContext(e.target.value)}
                />
              </label>
              <label className="model-field">
                {st("最大输出（tokens，可选）")}
                <input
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
                  setToolImageInput(enabled);
                  setToolImageInputEdited(true);
                }}
              />
            ) : null}
            <label className="model-check">
              <input
                type="checkbox"
                checked={makeDefault}
                onChange={(e) => setMakeDefault(e.target.checked)}
              />
              {st("设为共享默认模型")}
            </label>
          </fieldset>
        </div>
        <footer>
          <Feedback notice={feedback} />
          {conflict ? (
            <div className="model-shared-warning">
              <button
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
              </button>
            </div>
          ) : null}
          <div className="model-actions">
            <button
              className="secondary"
              type="button"
              disabled={busy}
              onClick={close}
            >
              {st("取消")}
            </button>
            <button
              className="primary"
              type="submit"
              disabled={busy || conflict || retired}
            >
              {busy ? st("处理中…") : st("保存模型")}
            </button>
          </div>
        </footer>
      </form>
    </dialog>
  );
}
