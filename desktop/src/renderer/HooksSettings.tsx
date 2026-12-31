import { useI18n } from "./i18n";
import { useEffect, useState } from "react";
import { ShieldCheck, ShieldOff, RefreshCw } from "lucide-react";
import type { HookAction, HookSource } from "../shared";
import {
  Button,
  Card,
  Badge,
  Switch,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
} from "./ui";

export function HooksSettings({ projectId }: { projectId?: string }) {
  const t = useI18n();
  const [sources, setSources] = useState<HookSource[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [review, setReview] = useState<HookSource>();
  async function load(change?: HookAction) {
    if (!projectId) return;
    setBusy(true);
    setError("");
    try {
      setSources(await window.clew.hooks(projectId, change));
      setReview(undefined);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    setReview(undefined);
    void load();
  }, [projectId]);
  if (!projectId)
    return (
      <p className="text-muted">
        {t(
          "先打开一个工作区，再查看全局与项目 Hooks。",
          "Open a workspace to review global and project Hooks.",
          "先開啟工作區，再查看全域與專案 Hooks。",
        )}
      </p>
    );
  return (
    <section className="grid gap-3">
      <div className="flex items-center justify-between">
        <h3>{t("生命周期 Hooks", "Lifecycle Hooks", "生命週期 Hooks")}</h3>
        <Button variant="secondary" disabled={busy} onClick={() => void load()}>
          <RefreshCw size={16} />
          {t("刷新", "Refresh", "重新整理")}
        </Button>
      </div>
      <p className="text-sm text-muted">
        {t(
          "用户全局配置默认生效。项目配置需核验内容后信任，内容变化会立即撤销旧信任。已信任脚本以本机用户权限执行，配置哈希不包含它引用的脚本。",
          "Global Hooks are trusted by default. Project content changes require new trust. Trusted commands run with your local permissions; the hash covers configuration, not referenced scripts.",
          "使用者全域配置預設生效。專案內容變更後需重新信任。已信任命令以本機權限執行；雜湊涵蓋配置，不包括引用的腳本。",
        )}
      </p>
      {error && (
        <p role="alert" className="text-danger">
          {error}
        </p>
      )}
      {sources.map((source) => (
        <Card key={source.layer} className="grid gap-3 p-4">
          <div className="flex items-center justify-between">
            <strong>{source.layer}</strong>
            <Badge>
              {!source.exists
                ? t("未配置", "Not configured", "未配置")
                : !source.enabled
                  ? t("已禁用", "Disabled", "已停用")
                  : source.trusted
                    ? t("已信任", "Trusted", "已信任")
                    : t("待确认", "Review required", "待確認")}
            </Badge>
          </div>
          <p className="break-all text-sm text-muted">{source.path}</p>
          {source.problem && <p className="text-danger">{source.problem}</p>}
          <Disclosure>
            <DisclosureTrigger>
              {t(
                "查看配置与哈希",
                "View configuration and hash",
                "查看配置與雜湊",
              )}
            </DisclosureTrigger>
            <DisclosureContent>
              <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all text-sm">
                {source.content || t("未配置", "Not configured", "未配置")}
              </pre>
              <p className="break-all text-xs text-muted">
                SHA256: {source.hash}
              </p>
            </DisclosureContent>
          </Disclosure>
          {source.exists && (
            <div className="flex flex-wrap items-center gap-3">
              <Switch
                aria-label={`${source.layer} Hooks ${t("开关", "enabled", "開關")}`}
                checked={source.enabled}
                disabled={busy}
                onCheckedChange={(enabled) =>
                  void load({ action: "enable", layer: source.layer, enabled })
                }
              />
              <span className="text-sm">
                {t("启用此来源", "Enable this source", "啟用此來源")}
              </span>
              {source.layer !== "global" &&
                (source.trusted ? (
                  <Button
                    variant="secondary"
                    disabled={busy}
                    onClick={() =>
                      void load({ action: "revoke", layer: source.layer })
                    }
                  >
                    <ShieldOff size={16} />
                    {t("撤销信任", "Revoke trust", "撤銷信任")}
                  </Button>
                ) : (
                  <Button
                    disabled={busy || !!source.problem}
                    onClick={() => setReview(source)}
                  >
                    <ShieldCheck size={16} />
                    {t("审核并信任", "Review and trust", "審閱並信任")}
                  </Button>
                ))}
            </div>
          )}
          {review?.layer === source.layer && (
            <div className="grid gap-2 border-t border-subtle pt-3">
              <p>
                {t(
                  "确认已审阅以下配置，允许这些命令以你的本机权限运行？",
                  "Have you reviewed this configuration and approve these commands running with your local permissions?",
                  "確認已審閱以下配置，允許這些命令以你的本機權限執行？",
                )}
              </p>
              <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all text-sm">
                {review.content}
              </pre>
              <p className="break-all text-xs text-muted">
                SHA256: {review.hash}
              </p>
              <div className="flex gap-2">
                <Button
                  disabled={busy}
                  onClick={() =>
                    void load({
                      action: "trust",
                      layer: review.layer,
                      hash: review.hash,
                    })
                  }
                >
                  {t(
                    "确认信任此内容",
                    "Trust this exact content",
                    "確認信任此內容",
                  )}
                </Button>
                <Button
                  variant="secondary"
                  onClick={() => setReview(undefined)}
                >
                  {t("取消", "Cancel", "取消")}
                </Button>
              </div>
            </div>
          )}
        </Card>
      ))}
    </section>
  );
}
