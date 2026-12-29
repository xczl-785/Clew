import { useEffect, useState } from "react";
import { applyLanguage, useI18n, useLanguage } from "./i18n";
import {
  Button,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
} from "./ui";
export function LanguageSettings() {
  const t = useI18n(),
    language = useLanguage();
  const [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  async function reload() {
    setBusy(true);
    setError("");
    try {
      applyLanguage(await window.clew.language());
    } catch {
      setError(
        t(
          "无法读取语言设置。",
          "Could not read language settings.",
          "無法讀取語言設定。",
        ),
      );
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    if (!language.writable) void reload();
  }, []);
  async function change(value: string) {
    setBusy(true);
    setError("");
    try {
      applyLanguage(await window.clew.setLanguage(value, language.version));
    } catch {
      setError(
        t(
          "保存失败或设置已变更，请重新读取后再试。",
          "Could not save, or settings changed. Reload and retry.",
          "儲存失敗或設定已變更，請重新讀取後再試。",
        ),
      );
    } finally {
      setBusy(false);
    }
  }
  return (
    <section
      className="cba-settings-area"
      aria-labelledby="settings-language-title"
    >
      <div className="cba-settings-group-head">
        <h3 id="settings-language-title">
          {t("界面语言", "Interface language", "介面語言")}
        </h3>
      </div>
      <div className="cba-settings-card cba-settings-group">
        <div className="cba-settings-row">
          <div className="cba-settings-row-copy">
            <label
              className="cba-settings-row-title"
              htmlFor="settings-language"
            >
              {t("语言", "Language", "語言")}
            </label>
            <p className="cba-settings-row-description">
              {t(
                "切换界面显示语言，不影响对话内容。",
                "Choose the interface language. Conversations are not translated.",
                "切換介面顯示語言，不影響對話內容。",
              )}
              {language.source === "Environment" &&
                t(
                  " 当前由环境变量指定。",
                  " Currently set by an environment variable.",
                  " 目前由環境變數指定。",
                )}
            </p>
          </div>
          <div className="cba-settings-row-control">
            <Select
              disabled={busy || !language.writable}
              value={language.preference}
              onValueChange={(value) => void change(value)}
            >
              <SelectTrigger
                id="settings-language"
                data-testid="settings-language"
                data-value={language.preference}
                className="cba-settings-select"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="auto" data-value="auto">
                  {t("跟随系统", "Follow system", "跟隨系統")}
                </SelectItem>
                <SelectItem value="zh-Hans" data-value="zh-Hans">
                  简体中文
                </SelectItem>
                <SelectItem value="zh-Hant" data-value="zh-Hant">
                  繁體中文
                </SelectItem>
                <SelectItem value="en" data-value="en">
                  English
                </SelectItem>
              </SelectContent>
            </Select>
          </div>
        </div>
      </div>
      {error && (
        <div role="alert" className="cba-settings-error">
          <p>{error}</p>
          <Button
            className="cba-settings-secondary"
            type="button"
            disabled={busy}
            onClick={() => void reload()}
          >
            {t("重新读取", "Reload", "重新讀取")}
          </Button>
        </div>
      )}
    </section>
  );
}
