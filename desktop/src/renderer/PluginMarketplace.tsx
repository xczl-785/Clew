import {
  Button,
  Input,
  Select,
  SelectContent,
  SelectTrigger,
  SelectValue,
  SelectItem,
} from "./ui";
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
    <section
      data-testid="plugin-marketplace"
      className="clew-marketplace grid min-w-0 gap-4 [&>button]:justify-self-start"
    >
      <Button
        variant="secondary"
        className="cba-settings-secondary aria-busy:cursor-progress"
        type="button"
        onClick={back}
        disabled={pending}
      >
        {st("返回插件")}
      </Button>
      <header className="cba-settings-heading">
        <h2>{st("插件市场")}</h2>
      </header>
      {snapshot ? (
        <form
          className="clew-marketplace-controls flex min-w-0 flex-wrap items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            add(kind, kind === "local" ? undefined : address.trim());
          }}
        >
          <Select
            value={kind}
            disabled={pending}
            onValueChange={(value) => {
              setKind(value as PluginCatalogKind);
              setAddress("");
            }}
          >
            <SelectTrigger aria-label={st("市场来源")} className="min-w-0">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="github">GitHub</SelectItem>
              <SelectItem value="https">HTTPS JSON</SelectItem>
              <SelectItem value="local">{st("本地目录")}</SelectItem>
            </SelectContent>
          </Select>
          {kind !== "local" && (
            <Input
              className="min-w-0 flex-[1_1_240px]"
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
          <Button
            type="submit"
            variant="primary"
            className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
            disabled={pending}
          >
            {st(kind === "local" ? "选择市场目录" : "添加来源")}
          </Button>
        </form>
      ) : pending ? (
        <p role="status">{st("正在读取插件目录…")}</p>
      ) : (
        <Button
          type="button"
          variant="secondary"
          className="cba-settings-secondary aria-busy:cursor-progress"
          onClick={retry}
        >
          {st("重试")}
        </Button>
      )}
      {catalogs.length > 0 && (
        <Input
          type="search"
          className="clew-marketplace-search min-w-0"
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
            <div className="clew-marketplace-row flex min-w-0 flex-wrap items-center gap-2 [&>:first-child]:min-w-0 [&>:first-child]:flex-1 [&>:first-child]:wrap-anywhere">
              <h3>{catalog.name}</h3>
              {catalog.diagnostics?.map((message) => (
                <p
                  key={message}
                  role="status"
                  className="cba-settings-footnote"
                >
                  {message}
                </p>
              ))}
              <Button
                type="button"
                variant="secondary"
                className="cba-settings-secondary aria-busy:cursor-progress"
                disabled={pending}
                onClick={() => refresh(catalog.id)}
              >
                {st("刷新来源")}
              </Button>
              <Button
                type="button"
                variant="secondary"
                className="cba-settings-secondary aria-busy:cursor-progress"
                disabled={pending}
                onClick={() => remove(catalog.id)}
              >
                {st("移除来源")}
              </Button>
            </div>
            {!entries.length && (
              <p className="cba-settings-footnote">
                {st(needle ? "没有匹配的市场插件。" : "此市场暂未列出插件。")}
              </p>
            )}
            {entries.map((entry) => (
              <article
                key={entry.id}
                className="clew-marketplace-row clew-marketplace-entry flex min-w-0 flex-wrap items-center gap-2 py-2.5 [&>:first-child]:min-w-0 [&>:first-child]:flex-1 [&>:first-child]:wrap-anywhere"
              >
                <div>
                  <strong>{entry.name}</strong>
                  {entry.description && (
                    <p className="cba-settings-row-description">
                      {entry.description}
                    </p>
                  )}
                </div>
                <Button
                  type="button"
                  variant="secondary"
                  className="cba-settings-secondary aria-busy:cursor-progress"
                  aria-label={st("预览安装") + " " + entry.name}
                  disabled={pending}
                  onClick={() => install(catalog.id, entry.id)}
                >
                  {st("预览安装")}
                </Button>
              </article>
            ))}
          </section>
        );
      })}
    </section>
  );
}
