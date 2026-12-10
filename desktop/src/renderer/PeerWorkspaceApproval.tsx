import { useState } from "react";
import { useI18n } from "./i18n";
export function PeerWorkspaceApproval({
  request,
  decide,
}: {
  request: { requestId: string; repo: string };
  decide: (id: string, approve: boolean) => Promise<void>;
}) {
  const t = useI18n();
  const [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  const choose = async (approve: boolean) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await decide(request.requestId, approve);
    } catch {
      setError(
        t(
          "未确认审批结果。请核对当前任务后重试。",
          "Approval was not confirmed. Check the current task before retrying.",
          "未確認審批結果。請核對目前任務後重試。",
        ),
      );
    } finally {
      setBusy(false);
    }
  };
  return (
    <section
      className="peer-thread-message"
      role="region"
      aria-label={t(
        "跨会话目录审批",
        "Cross-thread workspace approval",
        "跨對話目錄審批",
      )}
    >
      <h3>
        {t(
          "登记此文件夹并启动独立会话？",
          "Register this folder and start an independent thread?",
          "登記此資料夾並啟動獨立對話？",
        )}
      </h3>
      <p>{request.repo}</p>
      <p>
        {t(
          "该目录尚未登记。批准会将它加入桌面工作区；新会话仍遵守自身规则和权限，不继承本会话授权。",
          "This folder is not registered. Approval adds it to Desktop workspaces. The new thread keeps its own rules and permissions, without inheriting this thread's grants.",
          "此目錄尚未登記。批准會將它加入桌面工作區；新對話仍遵守自身規則和權限，不繼承本對話授權。",
        )}
      </p>
      <button type="button" disabled={busy} onClick={() => void choose(false)}>
        {t("拒绝", "Deny", "拒絕")}
      </button>
      <button type="button" disabled={busy} onClick={() => void choose(true)}>
        {t("登记并创建", "Register and create", "登記並建立")}
      </button>
      {error && <p role="alert">{error}</p>}
    </section>
  );
}
