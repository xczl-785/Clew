import { settingsText as st } from "./settings-locales";
import { translate } from "./i18n";
import { useId, useState } from "react";
import {
  type Service,
  type Profile,
  connected,
} from "./model-management-support";

export function ModelVisibilityGroup({
  service,
  title,
  profiles,
  searchKey,
  busy,
  refreshing,
  catalogError,
  refresh,
  toggle,
  manage,
  probe,
  automaticBudget,
}: {
  service: Service;
  title: string;
  profiles: Profile[];
  searchKey: string;
  busy: boolean;
  refreshing?: boolean;
  catalogError?: string | null;
  refresh: () => void;
  toggle: (profile: Profile) => void;
  manage: (profile?: Profile) => void;
  probe: (profile: Profile) => void;
  automaticBudget: (profile: Profile) => void;
}) {
  const id = useId();
  const [collapsedAt, setCollapsedAt] = useState<string>();
  const expanded = collapsedAt !== searchKey;
  const isCustom = service.backend === "custom";
  const canRefresh =
    !isCustom &&
    service.authKind !== "account" &&
    service.catalogAvailable !== false &&
    connected(service);
  const loading = Boolean(service.catalogLoading || refreshing);
  return (
    <section
      className="model-visibility-group"
      aria-labelledby={`${id}-heading`}
    >
      <div className="model-visibility-heading">
        <button
          type="button"
          id={`${id}-heading`}
          className="model-visibility-disclosure"
          aria-expanded={expanded}
          aria-controls={`${id}-models`}
          onClick={() => setCollapsedAt(expanded ? searchKey : undefined)}
        >
          <span aria-hidden="true">{expanded ? "▾" : "▸"}</span> {title}
        </button>
        {canRefresh ? (
          <div className="model-catalog-controls">
            {service.catalogAt ? (
              <small>
                {st("上次更新")}{" "}
                <time dateTime={service.catalogAt}>
                  {new Date(service.catalogAt).toLocaleString()}
                </time>
              </small>
            ) : null}
            <button
              type="button"
              className="secondary"
              disabled={busy || loading}
              aria-label={st("刷新模型：") + title + ""}
              onClick={refresh}
            >
              {loading ? st("正在刷新模型…") : st("刷新模型")}
            </button>
          </div>
        ) : null}
        {isCustom ? (
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={() => manage()}
          >
            {st("添加模型")}
          </button>
        ) : null}
      </div>
      {catalogError && !loading ? (
        <p className="model-catalog-message model-error" role="status">
          {catalogError}
        </p>
      ) : null}
      <div id={`${id}-models`} hidden={!expanded}>
        {profiles.length ? (
          <ul>
            {profiles.map((profile) => {
              const label = profile.displayName || profile.model;
              return (
                <li
                  key={profile.id}
                  data-testid="model-setup-row"
                  data-profile={profile.id}
                >
                  <span title={profile.model}>{label}</span>
                  <div className="model-row-actions">
                    {!isCustom && (
                      <button
                        type="button"
                        className="plain"
                        disabled={
                          busy ||
                          (profile.contextMode === "auto" &&
                            profile.compactThresholdMode === "auto")
                        }
                        onClick={() => automaticBudget(profile)}
                        aria-label={
                          "" +
                          translate(
                            "使用自动预算",
                            "Use automatic budget",
                            "使用自動預算",
                          ) +
                          "：" +
                          label +
                          ""
                        }
                        title={translate(
                          "根据模型容量自动设置上下文上限与压缩阈值。",
                          "Automatically set context limit and compaction threshold based on model capacity.",
                          "根據模型容量自動設定上下文上限與壓縮閾值。",
                        )}
                      >
                        {profile.contextMode === "auto" &&
                        profile.compactThresholdMode === "auto"
                          ? translate(
                              "自动预算",
                              "Automatic budget",
                              "自動預算",
                            )
                          : translate(
                              "使用自动预算",
                              "Use automatic budget",
                              "使用自動預算",
                            )}
                      </button>
                    )}

                    {service.authKind !== "account" ? (
                      <>
                        <button
                          type="button"
                          className="plain"
                          aria-label={st("编辑模型：") + label + ""}
                          disabled={busy}
                          onClick={() => manage(profile)}
                        >
                          {st("编辑")}
                        </button>
                        {isCustom && service.probeAvailable ? (
                          <button
                            type="button"
                            className="plain"
                            aria-label={st("测试模型：") + label + ""}
                            disabled={busy}
                            onClick={() => probe(profile)}
                          >
                            {st("测试模型")}
                          </button>
                        ) : null}
                      </>
                    ) : null}
                    <button
                      type="button"
                      className="model-visibility-switch"
                      role="switch"
                      aria-checked={profile.visible !== false}
                      aria-label={st("在模型选择中显示 ") + label + ""}
                      aria-disabled={busy}
                      onClick={() => {
                        if (!busy) toggle(profile);
                      }}
                    />
                  </div>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="model-visibility-empty">{st("暂无模型。")}</p>
        )}
      </div>
    </section>
  );
}
