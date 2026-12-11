import { useEffect, useState, type ReactNode } from "react";
import { ComposerToolbar } from "../../src/renderer/ComposerToolbar";
import type { PermissionMode, Project, Settings } from "../../src/shared";

const project: Project = {
  id: "prototype",
  path: "preview://AgentLab",
  name: "AgentLab",
};
const fixtureSettings: Settings = {
  diagnostic: "configured",
  profiles: [
    {
      id: "fixture",
      model: "gpt-5.4",
      displayName: "GPT-5.4",
      credentialStatus: "not_required",
      reasoningLevels: ["low", "medium", "high"],
      protocol: "responses",
    },
  ],
  defaultProfile: "fixture",
  workingModel: {
    profile: "fixture",
    model: "gpt-5.4",
    name: "GPT-5.4",
    reasoning: { mode: "enabled", effort: "high" },
  },
  permission: "ask",
  version: "prototype",
};
const noop = () => {};

/** Reuse the actual Desktop toolbar with isolated, in-memory fixture settings. */
export function PrototypeComposerToolbar({
  actions,
  notify,
}: {
  actions: ReactNode;
  notify: (text: string) => void;
}) {
  const [settings, setSettings] = useState(fixtureSettings);
  useEffect(() => {
    // The production file picker owns its IPC call internally. Intercept this
    // out-of-scope portal action in the prototype instead of installing a fake
    // host bridge or letting it reach a real Electron preload.
    const interceptReference = (event: MouseEvent) => {
      if (
        !(event.target instanceof Element) ||
        !event.target.closest('[data-testid="composer-reference"]')
      )
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
      notify("文件引用不在本原型范围内。");
    };
    document.addEventListener("click", interceptReference, true);
    return () =>
      document.removeEventListener("click", interceptReference, true);
  }, [notify]);
  return (
    <ComposerToolbar
      project={project}
      projects={[project]}
      sharedSettings={settings}
      fresh={false}
      locked={false}
      connected={false}
      waiting={false}
      opening={false}
      running={false}
      permissionMode={settings.permission as PermissionMode}
      permissionThread={false}
      permissionLive={false}
      permissionPending={false}
      permissionReadFailed={false}
      workingModel={settings.workingModel ?? undefined}
      showContext={false}
      onManageModels={() =>
        notify("此处复用正式模型选择界面，仅使用原型配置。")
      }
      onModelSetupState={noop}
      onColdModel={noop}
      retryPermission={noop}
      choosePermission={async (permission) =>
        setSettings((old) => ({ ...old, permission }))
      }
      selectModel={async (_id, _revision, reasoning) => {
        setSettings((old) => ({
          ...old,
          workingModel: {
            ...fixtureSettings.workingModel!,
            reasoning: reasoning ?? old.workingModel!.reasoning,
          },
        }));
        return undefined;
      }}
      onProject={noop}
      onOpenProject={noop}
      onSkills={() => notify("技能选择不在本原型范围内。")}
      onImages={() => notify("图片由批注主流程演示；这里不读取本机文件。")}
      beginReference={() => (value) => notify(value)}
      onReferenceError={() => notify("文件引用不在本原型范围内。")}
      resumeTyping={noop}
      phase={null}
      actions={actions}
    />
  );
}
