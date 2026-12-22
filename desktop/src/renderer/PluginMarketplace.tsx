import { useState } from "react";
import type { PluginCatalogKind, PluginCatalogSnapshot } from "../shared";
import { settingsText as st } from "./settings-locales";

export function PluginMarketplace({
  snapshot,
  pending,
  back,
  retry,
  add,
  refresh,
  remove,
  install,
}: {
  snapshot?: PluginCatalogSnapshot;
  pending: boolean;
  back: () => void;
  retry: () => void;
  add: (kind: PluginCatalogKind, url?: string) => void;
  refresh: (id: string) => void;
  remove: (id: string) => void;
  install: (id: string, entry: string) => void;
}) {
  const [kind, setKind] = useState<PluginCatalogKind>("github");
  const [address, setAddress] = useState("");
  const [query, setQuery] = useState("");
  const needle = query.trim().toLocaleLowerCase();
  const catalogs = snapshot?.catalogs ?? [];
  return (
    <section data-testid="plugin-marketplace" className="clew-marketplace">
      <button
        className="cba-settings-secondary"
        type="button"
        onClick={back}
        disabled={pending}
      >
        {st("返回插件")}
      </button>
      <header className="cba-settings-heading">
        <h2>{st("插件市场")}</h2>
      </header>
      {snapshot ? (
        <form
          className="clew-marketplace-controls"
          onSubmit={(event) => {
            event.preventDefault();
            add(kind, kind === "local" ? undefined : address.trim());
          }}
        >
          <select
            aria-label={st("市场来源")}
            value={kind}
            disabled={pending}
            onChange={(event) => {
              setKind(event.target.value as PluginCatalogKind);
              setAddress("");
            }}
          >
            <option value="github">GitHub</option>
            <option value="https">HTTPS JSON</option>
            <option value="local">{st("本地目录")}</option>
          </select>
          {kind !== "local" && (
            <input
              type="url"
              aria-label={st("市场地址")}
              placeholder={
                kind === "github"
                  ? "https://github.com/owner/repo"
                  : "https://example.com/marketplace.json"
              }
              required
              value={address}
              onChange={(event) => setAddress(event.target.value)}
              disabled={pending}
            />
          )}
          <button
            type="submit"
            className="cba-settings-primary"
            disabled={pending}
          >
            {st(kind === "local" ? "选择市场目录" : "添加来源")}
          </button>
        </form>
      ) : pending ? (
        <p role="status">{st("正在读取插件目录…")}</p>
      ) : (
        <button
          type="button"
          className="cba-settings-secondary"
          onClick={retry}
        >
          {st("重试")}
        </button>
      )}
      {catalogs.length > 0 && (
        <input
          type="search"
          className="clew-marketplace-search"
          aria-label={st("搜索市场插件")}
          placeholder={st("搜索市场插件")}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      )}
      {catalogs.map((catalog) => {
        const entries = catalog.entries.filter((entry) =>
          [entry.name, entry.id, entry.description].some((value) =>
            value?.toLocaleLowerCase().includes(needle),
          ),
        );
        return (
          <section
            key={catalog.id}
            className="clew-marketplace-catalog"
            aria-label={catalog.name}
          >
            <div className="clew-marketplace-row">
              <h3>{catalog.name}</h3>
              <button
                type="button"
                className="cba-settings-secondary"
                disabled={pending}
                onClick={() => refresh(catalog.id)}
              >
                {st("刷新来源")}
              </button>
              <button
                type="button"
                className="cba-settings-secondary"
                disabled={pending}
                onClick={() => remove(catalog.id)}
              >
                {st("移除来源")}
              </button>
            </div>
            {!entries.length && (
              <p className="cba-settings-footnote">
                {st(needle ? "没有匹配的市场插件。" : "此市场暂未列出插件。")}
              </p>
            )}
            {entries.map((entry) => (
              <article
                key={entry.id}
                className="clew-marketplace-row clew-marketplace-entry"
              >
                <div>
                  <strong>{entry.name}</strong>
                  {entry.description && (
                    <p className="cba-settings-row-description">
                      {entry.description}
                    </p>
                  )}
                </div>
                <button
                  type="button"
                  className="cba-settings-secondary"
                  aria-label={st("安装") + " " + entry.name}
                  disabled={pending}
                  onClick={() => install(catalog.id, entry.id)}
                >
                  {st("安装")}
                </button>
              </article>
            ))}
          </section>
        );
      })}
    </section>
  );
}
