import { useState, useRef } from "react";
import { ExternalLink, Upload } from "lucide-react";
import { Button, Input } from "./ui";

import { settingsText as st } from "./settings-locales";
import type { GoogleClientInput, GoogleSetup, PluginSettings } from "../shared";
import { parseGoogleClient, personalSetup, setupLinks } from "./google-setup";

export function GoogleWorkspaceSetup({
  plugin,
  setup,
  pending,
  authorizing,
  authorize,
  cancel,
  disconnect,
  clear,
}: {
  plugin: PluginSettings["items"][number];
  setup: GoogleSetup;
  pending: boolean;
  authorizing: boolean;
  authorize: (client?: GoogleClientInput) => void;
  cancel: () => void;
  disconnect: () => void;
  clear: () => void;
}) {
  const [edit, setEdit] = useState(false),
    [manual, setManual] = useState(false),
    [project, setProject] = useState<string>(),
    [error, setError] = useState(""),
    [copied, setCopied] = useState(false),
    [confirm, setConfirm] = useState(false);
  const file = useRef<HTMLInputElement>(null),
    id = useRef<HTMLInputElement>(null),
    secret = useRef<HTMLInputElement>(null);
  const enabled = (key: string) =>
    plugin.options.some((o) => o.id === key && o.value === true);
  const links = setupLinks(enabled("gmail"), enabled("drive"), project);
  const open = (url: string) => {
    setError("");
    void window.clew.openWebLink(url).catch(() => setError("无法打开文档。"));
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(setup.callback);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  const access = (key: "gmail" | "drive") => {
    const write = enabled(key + "_write") && setup.writeState[key] === "ready";
    if (!setup[key]) return write ? "仅写入" : "待授权";
    if (!enabled(key + "_write")) return "只读";
    return write ? "读写已授权" : "读取可用 · 写入待授权";
  };
  const start = (client?: GoogleClientInput) => {
    if (pending) return;
    setError("");
    setEdit(false);
    setManual(false);
    authorize(client);
  };
  const load = async (f?: File) => {
    if (!f || pending) return;
    const parsed = parseGoogleClient(
      await f.text().catch(() => ""),
      setup.callback,
    );
    setProject(parsed.project);
    if (parsed.client) start(parsed.client);
    else setError(parsed.error ?? "");
  };
  return (
    <section className="cba-settings-area" data-testid="google-workspace-setup">
      <h3>{st("连接 Google Workspace")}</h3>
      <div className="cba-settings-card cba-settings-group">
        {setup.hasClient && (
          <div className="grid gap-2 px-4 py-3">
            <strong className="break-all">
              {setup.email ?? st("客户端已保存")}
            </strong>
            {setup.email && (
              <p className="cba-settings-row-description">
                {(["gmail", "drive"] as const)
                  .filter(enabled)
                  .map(
                    (s) =>
                      (s === "gmail" ? "Gmail" : "Drive") +
                      " · " +
                      st(access(s)),
                  )
                  .join(" / ")}
              </p>
            )}
            <div className="flex flex-wrap gap-2">
              <Button
                disabled={pending}
                onClick={() => start()}
                variant="primary"
              >
                {st(setup.email ? "更新授权" : "连接 Google")}
              </Button>
              <Button disabled={pending} onClick={() => setEdit(!edit)}>
                {st(edit ? "取消" : "更换客户端或密钥")}
              </Button>
              {setup.email && (
                <Button disabled={pending} onClick={disconnect}>
                  {st("断开授权")}
                </Button>
              )}
              <Button
                disabled={pending}
                variant="secondary"
                onClick={() => setConfirm(true)}
              >
                {st("清除客户端")}
              </Button>
            </div>
            {confirm && (
              <div className="flex flex-wrap items-center gap-2">
                <span>{st("同时清除此设备上的 Google 授权？")}</span>
                <Button
                  disabled={pending}
                  variant="danger"
                  onClick={() => {
                    setConfirm(false);
                    clear();
                  }}
                >
                  {st("确认清除")}
                </Button>
                <Button onClick={() => setConfirm(false)}>{st("取消")}</Button>
              </div>
            )}
          </div>
        )}
        {(!setup.hasClient || edit) && !authorizing && (
          <div className="grid min-w-0 gap-3 px-4 py-3">
            {edit && setup.email && (
              <p className="cba-settings-row-description">
                {st("将使用原账号验证新客户端。验证失败时保留当前连接。")}
              </p>
            )}
            <p className="cba-settings-row-description">
              {st("支持 Web 或桌面客户端 JSON；Web 客户端需登记下方回调地址。")}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <code className="break-all">{setup.callback}</code>
              <Button variant="secondary" size="sm" onClick={() => void copy()}>
                {st(copied ? "已复制回调地址" : "复制回调地址")}
              </Button>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button
                disabled={pending}
                variant="primary"
                onClick={() => {
                  void copy();
                  open(personalSetup);
                }}
              >
                {st("创建个人模式客户端")}
                <ExternalLink size={14} />
              </Button>
              <Button variant="secondary" onClick={() => open(links.audience)}>
                {st("使用外部应用")}
              </Button>
            </div>
            <Input
              type="file"
              className="hidden"
              ref={file}
              accept=".json,application/json"
              onChange={(e) => {
                void load(e.currentTarget.files?.[0]);
                e.currentTarget.value = "";
              }}
            />
            <Button
              className="h-auto whitespace-normal border-dashed p-4"
              disabled={pending}
              onClick={() => file.current?.click()}
              onDragOver={(e) => e.preventDefault()}
              onDrop={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void load(e.dataTransfer.files[0]);
              }}
            >
              <Upload size={16} />
              {st("选择或拖入 JSON，验证后自动授权")}
            </Button>
            <Button
              variant="secondary"
              className="justify-self-start"
              onClick={() => setManual(!manual)}
            >
              {st(manual ? "取消" : "手动填写")}
            </Button>
            {manual && (
              <form
                className="grid gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  const clientId = id.current!.value.trim(),
                    clientSecret = secret.current!.value.trim();
                  if ((clientId || setup.hasClient) && clientSecret)
                    start({ clientId, clientSecret });
                }}
              >
                <Input
                  ref={id}
                  placeholder={
                    setup.hasClient
                      ? st("Client ID（留空沿用当前客户端）")
                      : "Client ID"
                  }
                  aria-label="Client ID"
                  autoComplete="off"
                  required={!setup.hasClient}
                />
                <Input
                  ref={secret}
                  placeholder="Client Secret"
                  aria-label="Client Secret"
                  type="password"
                  autoComplete="new-password"
                  required
                />
                <Button type="submit" variant="primary" disabled={pending}>
                  {st("连接 Google")}
                </Button>
              </form>
            )}
          </div>
        )}
        {authorizing && (
          <div className="flex flex-wrap items-center gap-2 px-4 py-3">
            <span>{st("请在浏览器中完成 Google 授权。")}</span>
            <Button onClick={cancel}>{st("取消授权")}</Button>
          </div>
        )}
        {error && (
          <p role="alert" className="px-4 text-danger">
            {st(error)}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2 px-4 py-2">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => open(links.apis)}
          >
            {st("启用所选 API")}
            <ExternalLink size={14} />
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => open(links.clients)}
          >
            {st("管理客户端")}
            <ExternalLink size={14} />
          </Button>
        </div>
      </div>
    </section>
  );
}
