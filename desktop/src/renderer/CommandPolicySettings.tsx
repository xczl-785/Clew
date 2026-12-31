import { useEffect, useState } from "react";
import type { PolicySnapshot, PolicyFile } from "../shared";
import { useI18n } from "./i18n";
import { Button, Card, Switch, Input, Textarea } from "./ui";
import { RefreshCw, Trash2 } from "lucide-react";

export function CommandPolicySettings() {
  const t = useI18n();
  const [snapshot, setSnapshot] = useState<PolicySnapshot>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [confirm, setConfirm] = useState<string>();
  const [filename, setFilename] = useState("manual.rules");
  const [file, setFile] = useState<PolicyFile>();
  const [draft, setDraft] = useState("");
  const [latest, setLatest] = useState<PolicyFile>();
  const dirty = Boolean(file && file.content !== draft);
  async function open(name: string, review = false) {
    setBusy(true);
    setError("");
    try {
      const result = await window.clew.readPolicyFile(name);
      if ("problem" in result) throw Error(result.problem);
      if (review) setLatest(result.file);
      else {
        setFile(result.file);
        setDraft(result.file.content);
        setFilename(result.file.name);
        setLatest(undefined);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function save() {
    if (!file || !dirty || busy || latest) return;
    setBusy(true);
    setError("");
    try {
      const result = await window.clew.savePolicyFile(
        file.name,
        file.revision,
        draft,
      );
      if ("problem" in result) throw Error(result.problem);
      setSnapshot(result.snapshot);
      setFile(undefined);
      setDraft("");
      setLatest(undefined);
    } catch (e) {
      setError(
        String(e).includes("invalid_data_query")
          ? t(
              "正文超出桌面管理请求大小（64 KiB 含封装）。草稿仍在。",
              "Text exceeds the desktop management request size (64 KiB including framing). Draft kept.",
              "正文超出桌面管理請求大小（64 KiB 含封裝）。草稿仍在。",
            )
          : String(e),
      );
    } finally {
      setBusy(false);
    }
  }
  async function act(operation: () => Promise<PolicySnapshot>) {
    setBusy(true);
    setError("");
    try {
      setSnapshot(await operation());
      setConfirm(undefined);
    } catch (e) {
      setError(
        String(e).includes("policy_save_failed")
          ? t(
              "规则未保存，请刷新列表并检查 ~/.clew/rules 的写入权限后重试。",
              "The rule was not saved. Refresh and check write access to ~/.clew/rules before retrying.",
              "規則未儲存，請重新整理列表並檢查 ~/.clew/rules 的寫入權限後重試。",
            )
          : String(e),
      );
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    void act(() => window.clew.policySnapshot());
  }, []);
  return (
    <section className="grid gap-3" data-testid="command-policy-settings">
      <div className="flex items-center justify-between gap-3">
        <h3>
          {t("已保存的命令规则", "Saved command rules", "已儲存的命令規則")}
        </h3>
        <Button
          disabled={busy}
          variant="secondary"
          onClick={() => void act(() => window.clew.policySnapshot())}
        >
          <RefreshCw size={16} />
          {t("刷新", "Refresh", "重新整理")}
        </Button>
      </div>
      <p className="text-sm text-muted">
        {t(
          "前缀之后的不同参数也会匹配。允许规则只免命令审批，不扩大沙箱权限；禁用或撤销立即影响后续命令。",
          "Different arguments after the prefix also match. Allow rules skip command approval, not sandbox restrictions. Disabling or revoking applies to subsequent commands immediately.",
          "前綴之後的不同參數也會匹配。允許規則只免命令審批，不擴大沙箱權限；停用或撤銷立即影響後續命令。",
        )}
      </p>
      {error && (
        <p role="alert" className="text-danger wrap-anywhere">
          {error}
        </p>
      )}
      <Card className="grid min-w-0 gap-3 p-3">
        <h4>{t("编辑规则文件", "Edit rule files", "編輯規則檔案")}</h4>
        <div className="flex flex-wrap gap-2">
          {snapshot?.files?.map((name) => (
            <Button
              key={name}
              variant="secondary"
              className="max-w-full whitespace-normal wrap-anywhere"
              disabled={busy || dirty}
              onClick={() => void open(name)}
            >
              {name}
            </Button>
          ))}
        </div>
        <label className="grid min-w-0 gap-1 text-sm">
          {t(
            "规则文件名（.rules）",
            "Rule filename (.rules)",
            "規則檔案名稱（.rules）",
          )}
          <Input
            value={filename}
            disabled={busy || dirty}
            onChange={(e) => setFilename(e.target.value)}
          />
        </label>
        <Button
          variant="secondary"
          disabled={busy || dirty || !filename.trim()}
          onClick={() => void open(filename)}
        >
          {t("打开 / 新建", "Open / create", "開啟 / 新建")}
        </Button>
        {file && (
          <>
            <p className="text-sm text-muted wrap-anywhere">
              {file.name} ·{" "}
              {dirty
                ? t("未保存", "Unsaved", "未儲存")
                : t("完整原文", "Full source", "完整原文")}
            </p>
            <p className="text-sm text-muted">
              {t(
                "手工编写 Starlark 前缀规则，可用 allow、prompt、forbidden。保存后影响后续命令。",
                "Author Starlark prefix rules with allow, prompt or forbidden. Saved changes apply to subsequent commands.",
                "手工編寫 Starlark 前綴規則，可用 allow、prompt、forbidden。儲存後影響後續命令。",
              )}
            </p>
            <Textarea
              aria-label={t("规则原文", "Rule source", "規則原文")}
              className="font-mono min-w-0"
              rows={12}
              spellCheck={false}
              placeholder={
                'prefix_rule(pattern=["git", "status"], decision="allow")'
              }
              value={draft}
              disabled={busy || Boolean(latest)}
              onChange={(e) => setDraft(e.target.value)}
            />
            {latest && (
              <>
                <p className="text-sm text-warn">
                  {t(
                    "磁盘最新版如下。核对后可保留草稿并针对新版保存。",
                    "Latest saved source below. Review it before keeping the draft against the new version.",
                    "磁碟最新版如下。核對後可保留草稿並針對新版儲存。",
                  )}
                </p>
                <Textarea
                  aria-label={t(
                    "磁盘最新版",
                    "Latest saved source",
                    "磁碟最新版",
                  )}
                  rows={8}
                  readOnly
                  value={latest.content}
                  className="font-mono min-w-0"
                />
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="secondary"
                    disabled={busy}
                    onClick={() => {
                      setFile(latest);
                      setLatest(undefined);
                      setError("");
                    }}
                  >
                    {t(
                      "保留草稿，使用新版基准",
                      "Keep draft, use latest revision",
                      "保留草稿，使用新版基準",
                    )}
                  </Button>
                  <Button
                    variant="secondary"
                    disabled={busy}
                    onClick={() => {
                      setLatest(undefined);
                    }}
                  >
                    {t("返回草稿", "Return to draft", "返回草稿")}
                  </Button>
                </div>
              </>
            )}
            <div className="flex flex-wrap gap-2">
              <Button
                disabled={!dirty || busy || Boolean(latest)}
                onClick={() => void save()}
              >
                {t("保存规则文件", "Save rule file", "儲存規則檔案")}
              </Button>
              <Button
                variant="secondary"
                disabled={busy || Boolean(latest)}
                onClick={() => void open(file.name, dirty)}
              >
                {t("重新读取", "Reload source", "重新讀取")}
              </Button>
              <Button
                variant="secondary"
                disabled={busy}
                onClick={() => {
                  setFile(undefined);
                  setDraft("");
                  setLatest(undefined);
                  setError("");
                }}
              >
                {dirty
                  ? t("丢弃草稿", "Discard draft", "捨棄草稿")
                  : t("关闭原文", "Close source", "關閉原文")}
              </Button>
            </div>
          </>
        )}
      </Card>
      {snapshot?.diagnostics.map((message, i) => (
        <p className="text-warn text-sm" key={i}>
          {message}
        </p>
      ))}
      {snapshot?.rules.length === 0 && (
        <p className="text-muted">
          {t(
            "尚无显式规则。在命令审批中选择持久允许，或编辑 ~/.clew/rules/*.rules。",
            "No explicit rules yet. Choose persistent approval or edit ~/.clew/rules/*.rules.",
            "尚無顯式規則。在命令審批中選擇持久允許，或編輯 ~/.clew/rules/*.rules。",
          )}
        </p>
      )}
      {snapshot?.rules.map((rule) => (
        <Card
          className="grid gap-2 p-3"
          key={rule.id}
          data-testid="command-policy-rule"
        >
          <div className="flex flex-wrap items-center justify-between gap-3">
            <code className="wrap-anywhere">
              {rule.pattern
                .map((tokens) =>
                  tokens.length === 1 ? tokens[0] : `[${tokens.join(" | ")}]`,
                )
                .join(" ")}
            </code>
            <Switch
              checked={rule.enabled}
              disabled={busy}
              aria-label={t("启用规则", "Enable rule", "啟用規則")}
              onCheckedChange={(enabled) =>
                void act(() => window.clew.setPolicyRule(rule.id, enabled))
              }
            />
          </div>
          <p className="text-xs text-muted">
            {rule.decision} · {rule.source}
          </p>
          {rule.justification && (
            <p className="text-sm">{rule.justification}</p>
          )}
          <div className="flex flex-wrap gap-2">
            {confirm === rule.id ? (
              <>
                <span className="text-sm">
                  {t("撤销此规则？", "Revoke this rule?", "撤銷此規則？")}
                </span>
                <Button
                  disabled={busy}
                  onClick={() =>
                    void act(() => window.clew.removePolicyRule(rule.id))
                  }
                >
                  {t("确认撤销", "Confirm revoke", "確認撤銷")}
                </Button>
                <Button
                  variant="secondary"
                  disabled={busy}
                  onClick={() => setConfirm(undefined)}
                >
                  {t("取消", "Cancel", "取消")}
                </Button>
              </>
            ) : (
              <Button
                variant="secondary"
                disabled={busy}
                onClick={() => setConfirm(rule.id)}
              >
                <Trash2 size={16} />
                {t("撤销", "Revoke", "撤銷")}
              </Button>
            )}
          </div>
        </Card>
      ))}
    </section>
  );
}
