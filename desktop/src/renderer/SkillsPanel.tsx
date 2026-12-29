import { Button, Input, Switch } from "./ui";
import { settingsText as st } from "./settings-locales";
import { languageState, useI18n } from "./i18n";
import { builtinPluginSkillDescription } from "./builtin-plugin-skill-copy";
import { useState } from "react";
import { Search } from "lucide-react";
import { useLoad, Pending, Refresh, skillSourceLabel } from "./Extensions";
import type { DesktopAPI } from "../shared";
type Catalog = Awaited<ReturnType<DesktopAPI["skills"]>>;
type Skill = Catalog["items"][number];
export function Skills({
  pid,
  insert,
  clear,
  sessionId,
  onWriting,
  onPlugin,
  surface = "dialog",
}: {
  pid: string;
  sessionId?: string;
  clear?: () => void;
  insert?: (text: string) => boolean;
  onWriting?: (writing: boolean) => void;
  onPlugin?: (id: string, origin: HTMLElement) => void;
  surface?: "dialog" | "settings";
}) {
  const inSettings = surface === "settings";
  const t = useI18n();
  const [pending, setPending] = useState(false),
    [notice, setNotice] = useState("");
  const [epoch, refresh] = useState(0),
    [q, query] = useState(""),
    [insertProblem, setInsertProblem] = useState(false);
  const retry = () => refresh((n) => n + 1),
    res = useLoad<Catalog>(() => window.clew.skills(pid), [pid, epoch]);
  const data = "value" in res ? res.value : null,
    needle = q.trim().toLocaleLowerCase(),
    rows =
      data?.items
        .map((skill) => ({
          skill,
          description:
            onPlugin &&
            skill.source === "plugin" &&
            skill.pluginOrigin !== "external"
              ? builtinPluginSkillDescription(
                  skill,
                  skill.pluginId,
                  languageState().locale,
                )
              : skill.description,
        }))
        .filter(({ skill, description }) =>
          (
            skill.name +
            " " +
            skill.description +
            (description === skill.description ? "" : " " + description)
          )
            .toLocaleLowerCase()
            .includes(needle),
        ) ?? [];
  // Use the full result, not the search subset. A projected 180-character
  // name may have been truncated by desktop-data, so it cannot be inserted.
  const nameCounts = new Map<string, number>();
  if (data?.complete && data.diagnosticCount === 0)
    for (const skill of data.items)
      nameCounts.set(skill.name, (nameCounts.get(skill.name) ?? 0) + 1);
  const canInsert = (skill: Skill) =>
    !!insert &&
    skill.enabled &&
    skill.name.length < 180 &&
    skill.name === skill.name.trim() &&
    /^[A-Za-z][A-Za-z0-9_-]*$/.test(skill.name) &&
    nameCounts.get(skill.name) === 1;
  async function act(action: () => Promise<unknown>, message: string) {
    if (pending) return;
    setPending(true);
    onWriting?.(true);
    setNotice("");
    try {
      await action();
      if (message) setNotice(message);
      retry();
    } catch {
      setNotice(
        t(
          "操作未完成。配置可能已保存，请重新读取目录；当前会话更新失败时请重新连接后核对。",
          "The operation did not finish. Reload the catalog to check saved policy; reconnect if the current session could not adopt it.",
          "操作未完成。設定可能已儲存，請重新讀取目錄；目前工作階段更新失敗時請重新連接後核對。",
        ),
      );
      retry();
    } finally {
      setPending(false);
      onWriting?.(false);
    }
  }
  return (
    <div
      className={
        "ext-body ext-surface grid min-w-0 overflow-visible" +
        (inSettings
          ? " clew-skills-settings gap-2 [&_.ext-toolbar:empty]:hidden [@media(max-width:740px)]:[&_.clew-skill-row.cba-settings-row]:grid-cols-1 [@media(max-width:740px)]:[&_.clew-skill-row.cba-settings-row]:gap-2 [@media(max-width:740px)]:[&_.clew-skill-controls.cba-settings-row-control]:w-full [@media(max-width:740px)]:[&_.clew-skill-controls.cba-settings-row-control]:justify-between"
          : " gap-3")
      }
    >
      <div className="ext-toolbar flex min-w-0 items-center justify-between gap-2.5 [&>label]:min-w-0 [&>label]:flex-1">
        <label className="search-box m-0 flex min-h-control-md items-center gap-2 rounded-control border border-subtle bg-raised px-2 text-muted focus-within:border-focus">
          <Search size={16} className="shrink-0" />
          <Input
            className="min-w-0 flex-1 border-0 bg-transparent p-0 focus-visible:ring-0 focus-visible:ring-offset-0"
            data-dialog-focus
            placeholder={st("查找技能")}
            aria-label={st("查找技能")}
            value={q}
            onChange={(e) => query(e.target.value)}
          />
        </label>
        <Refresh busy={"loading" in res} action={retry} />
      </div>
      <div className="ext-toolbar flex min-w-0 items-center justify-between gap-2.5 [&>label]:min-w-0 [&>label]:flex-1">
        {clear && (
          <Button
            type="button"
            variant="secondary"
            className="secondary"
            onClick={clear}
          >
            {t(
              "清除草稿技能引用",
              "Clear draft skill references",
              "清除草稿技能引用",
            )}
          </Button>
        )}
        {sessionId && (
          <Button
            type="button"
            variant="secondary"
            className="secondary"
            disabled={pending}
            onClick={() =>
              void act(async () => {
                const result =
                  await window.clew.refreshSessionSkills(sessionId);
                setNotice(
                  result.status === "queued"
                    ? t(
                        "刷新已请求，将在当前会话安全边界采用。",
                        "Refresh requested; it will apply at the current session’s safe boundary.",
                        "已請求重新整理，將在目前工作階段安全邊界採用。",
                      )
                    : t(
                        "当前会话技能已刷新。",
                        "Current session skills refreshed.",
                        "目前工作階段技能已重新整理。",
                      ),
                );
              }, "")
            }
          >
            {t(
              "刷新当前会话技能",
              "Refresh current session skills",
              "重新整理目前工作階段技能",
            )}
          </Button>
        )}
      </div>
      {notice && (
        <p
          role="status"
          className="ext-notice m-0 text-sm text-muted wrap-anywhere"
        >
          {notice}
        </p>
      )}
      <p className="ext-notice m-0 text-sm text-muted wrap-anywhere">
        {t(
          "启停本地技能；点击刷新以重新扫描技能目录。",
          "Enable or disable local skills; refresh to rescan skill directories.",
          "啟停本機技能；點擊重新整理以重新掃描技能目錄。",
        )}
      </p>
      {insertProblem && (
        <p
          className="ext-notice ext-state m-0 rounded-lg border border-control bg-surface px-3 py-6 text-center text-sm text-muted"
          role="status"
        >
          {st("草稿已变化，请重新打开技能目录后再插入。")}
        </p>
      )}
      {!data ? (
        <Pending error={"error" in res} retry={retry} topic={st("技能")} />
      ) : (
        <>
          {(!data.complete || data.diagnosticCount > 0) && (
            <p className="ext-notice ext-warning m-0 rounded-lg border border-warn-edge bg-warn-tint px-3 py-2.5 text-sm text-warn">
              {st("部分技能无法读取")}
              {data.diagnosticCount > 0
                ? "（" + data.diagnosticCount + st(" 条诊断）")
                : ""}
              。
            </p>
          )}
          {rows.length === 0 ? (
            <p className="ext-notice ext-state m-0 rounded-lg border border-control bg-surface px-3 py-6 text-center text-sm text-muted">
              {data.items.length
                ? st("没有匹配的技能。")
                : st("没有发现已配置的技能。")}
            </p>
          ) : (
            <ul
              className={
                inSettings
                  ? "cba-settings-card cba-settings-group clew-skills-list m-0 list-none p-0"
                  : "ext-list m-0 list-none p-0 [&>li]:border-t [&>li]:border-control [&>li]:py-2.5 [&>li:first-child]:border-t-0 [&_p]:my-1 [&_p]:text-xs [&_p]:text-muted [&_p]:wrap-anywhere"
              }
              role="list"
            >
              {rows.map(({ skill: s, description }) => {
                const source =
                  s.pluginOrigin === "external"
                    ? st("外部插件")
                    : skillSourceLabel(s.source);
                const invocation = st(
                  !s.enabled
                    ? "已禁用"
                    : s.implicit
                      ? "允许自动使用"
                      : "仅显式调用",
                );
                const switchLabel =
                  st("启用 ") +
                  s.name +
                  "（" +
                  skillSourceLabel(s.source) +
                  "）";
                const setEnabled = (enabled: boolean) =>
                  void act(async () => {
                    const result = await window.clew.setSkillEnabled(
                      pid,
                      s.id,
                      enabled,
                      data.version,
                      sessionId,
                    );
                    setNotice(
                      result.sessionUpdate === "unavailable"
                        ? t(
                            "技能启停已保存，但当前会话未采用。请释放并重新连接此会话后核对。",
                            "Skill policy saved, but this session did not adopt it. Release and reconnect this conversation to apply it.",
                            "技能啟停已儲存，但目前工作階段未採用。請釋放並重新連接此對話後核對。",
                          )
                        : result.sessionUpdate === "applied"
                          ? t(
                              "技能启停已保存，当前会话将在安全边界刷新。",
                              "Skill policy saved; the current session will refresh at its safe boundary.",
                              "技能啟停已儲存，目前工作階段將在安全邊界重新整理。",
                            )
                          : t(
                              "技能启停已保存，新会话会使用此设置。",
                              "Skill policy saved. New sessions will use this setting.",
                              "技能啟停已儲存，新工作階段會使用此設定。",
                            ),
                    );
                  }, "");
                const metadata = (
                  <>
                    <span>{source}</span>
                    <span>{invocation}</span>
                  </>
                );
                const manage =
                  s.source === "plugin" && onPlugin && s.pluginId ? (
                    <Button
                      type="button"
                      variant={inSettings ? "secondary" : "ghost"}
                      className={
                        inSettings
                          ? "cba-settings-secondary clew-skill-action shrink-0"
                          : "link h-auto px-1 py-0.5 text-accent"
                      }
                      onClick={(event) =>
                        onPlugin(s.pluginId!, event.currentTarget)
                      }
                    >
                      {st("管理插件")}
                    </Button>
                  ) : null;
                return inSettings ? (
                  <li key={s.id} className="cba-settings-row clew-skill-row">
                    <div className="cba-settings-row-copy">
                      <strong className="cba-settings-row-title">
                        {s.name}
                      </strong>
                      {description && (
                        <p className="cba-settings-row-description">
                          {description}
                        </p>
                      )}
                    </div>
                    <div className="cba-settings-row-control clew-skill-controls items-center gap-3">
                      <div className="clew-skill-tags flex min-w-0 flex-wrap items-center justify-end gap-1 [&>span]:rounded-control [&>span]:bg-surface [&>span]:px-2 [&>span]:py-0.5 [&>span]:text-xs [&>span]:text-muted max-[740px]:justify-start">
                        {metadata}
                      </div>
                      {s.source === "plugin" ? (
                        manage
                      ) : (
                        <Switch
                          className="cba-settings-switch clew-skill-action"
                          checked={s.enabled}
                          aria-label={switchLabel}
                          disabled={pending || !data.version}
                          onCheckedChange={setEnabled}
                        />
                      )}
                    </div>
                  </li>
                ) : (
                  <li key={s.id}>
                    <div className="ext-item flex flex-wrap items-center justify-between gap-x-[9px] gap-y-1 [&>strong]:wrap-anywhere">
                      <strong>{s.name}</strong>
                      <div className="ext-tags flex flex-wrap items-center gap-1 [&>span]:rounded [&>span]:bg-active [&>span]:px-1.5 [&>span]:py-px [&>span]:text-[11px] [&>span]:text-muted">
                        {metadata}
                        {s.source === "plugin" ? (
                          manage
                        ) : (
                          <Switch
                            checked={s.enabled}
                            aria-label={switchLabel}
                            disabled={pending || !data.version}
                            onCheckedChange={setEnabled}
                            title={
                              s.enabled
                                ? t("禁用", "Disable", "停用")
                                : t("启用", "Enable", "啟用")
                            }
                          />
                        )}
                        {canInsert(s) && (
                          <Button
                            variant="ghost"
                            size="sm"
                            className="link ext-skill-insert h-auto px-1 py-0.5 text-accent"
                            type="button"
                            aria-label={st("插入 $") + s.name}
                            onClick={() =>
                              setInsertProblem(!insert?.("$" + s.name))
                            }
                          >
                            {st("插入")}
                          </Button>
                        )}
                      </div>
                    </div>
                    {description && <p>{description}</p>}
                  </li>
                );
              })}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
