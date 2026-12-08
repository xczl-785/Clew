import { settingsText as st } from "./settings-locales";
import { useI18n } from "./i18n";
import { useEffect, useRef, useState } from "react";
import type { ModelSetup } from "../shared";
export function ChatgptAccountPanel({
  projectId,
  snapshot,
  accepted,
}: {
  projectId?: string;
  snapshot: ModelSetup;
  accepted: (state: ModelSetup) => void;
}) {
  const t = useI18n();
  const [attempt, setAttempt] = useState<string>(),
    [notice, setNotice] = useState("");
  const active = useRef<string | undefined>(undefined),
    alive = useRef(true);
  const [supported, setSupported] = useState(false);
  useEffect(() => {
    alive.current = true;
    void Promise.resolve()
      .then(() => window.clew.desktopSources())
      .then((s) => {
        if (alive.current) setSupported(s.platform === "win32");
      })
      .catch(() => {
        if (alive.current) setSupported(false);
      });
    return () => {
      alive.current = false;
      if (active.current) void window.clew.cancelChatgptLogin(active.current);
    };
  }, []);
  async function login(serviceId?: string) {
    if (active.current) return;
    const id = crypto.randomUUID();
    active.current = id;
    setAttempt(id);
    setNotice("");
    try {
      const result = await window.clew.chatgptLogin(
        projectId,
        snapshot.version,
        serviceId,
        id,
      );
      if (alive.current && active.current === id) {
        accepted(result);
        setNotice(
          result.accountNotice ||
            t(
              "授权流程已结束，请核对服务状态。",
              "Authorization finished. Check the service status.",
              "授權流程已結束，請核對服務狀態。",
            ),
        );
      }
    } catch (error) {
      if (alive.current)
        setNotice(
          error instanceof Error &&
            error.message === "account_browser_unavailable"
            ? t(
                "系统浏览器未能打开，登录已取消。请检查默认浏览器后重试。",
                "The system browser could not open. Login was cancelled. Check your default browser and retry.",
                "系統瀏覽器未能開啟，登入已取消。請檢查預設瀏覽器後重試。",
              )
            : t(
                "登录未完成或已取消。原有模型配置保留，可重新读取状态后重试。",
                "Login did not finish or was cancelled. Existing model settings are preserved; reload the status and retry.",
                "登入未完成或已取消。原有模型設定保留，可重新讀取狀態後重試。",
              ),
        );
    } finally {
      if (active.current === id) {
        active.current = undefined;
        if (alive.current) setAttempt(undefined);
      }
    }
  }
  return (
    <section className="model-card" aria-label={st("ChatGPT 账号")}>
      <h3>{st("ChatGPT 账号")}</h3>
      <p>
        {t(
          "使用 TUI 同一账号登录、重新授权和取消流程。授权不会发送对话。",
          "Use the same account sign-in, reauthorization and cancellation as TUI. Authorization does not send a conversation.",
          "使用 TUI 同一帳號登入、重新授權和取消流程。授權不會傳送對話。",
        )}
      </p>
      {!supported ? (
        <p>
          {t(
            "当前账号登录通道仅支持 Windows；本机仍可使用已有 API 服务。",
            "Account sign-in currently supports Windows only. Existing API services remain available here.",
            "目前帳號登入通道僅支援 Windows；本機仍可使用既有 API 服務。",
          )}
        </p>
      ) : attempt ? (
        <>
          <p role="status">
            {t(
              "等待系统浏览器授权…",
              "Waiting for authorization in the system browser…",
              "等待系統瀏覽器授權…",
            )}
          </p>
          <button
            type="button"
            onClick={() => void window.clew.cancelChatgptLogin(attempt)}
          >
            {t("取消登录", "Cancel sign-in", "取消登入")}
          </button>
        </>
      ) : (
        <div className="model-actions">
          <button
            type="button"
            className="secondary"
            onClick={() => void login()}
          >
            {t(
              "使用 ChatGPT 登录",
              "Sign in with ChatGPT",
              "使用 ChatGPT 登入",
            )}
          </button>
          {snapshot.services
            .filter((s) => s.backend === "siwc" && s.authKind === "account")
            .map((s) => (
              <button
                key={s.id}
                type="button"
                className="plain"
                onClick={() => void login(s.id)}
              >
                {t("重新授权", "Reauthorize", "重新授權")}{" "}
                {s.displayName || s.id}
              </button>
            ))}
        </div>
      )}
      {notice && <p role="status">{notice}</p>}
    </section>
  );
}
