import {
  Button,
  Switch,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
} from "./ui";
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
    <Disclosure
      open={expanded}
      onOpenChange={(open) => setCollapsedAt(open ? undefined : searchKey)}
      asChild
    >
      <section
        className="model-visibility-group min-w-0"
        aria-labelledby={`${id}-heading`}
      >
        <div className="model-visibility-heading mb-1.5 flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
          <DisclosureTrigger
            type="button"
            id={`${id}-heading`}
            className="model-visibility-disclosure h-auto min-w-0 justify-start gap-1.5 whitespace-normal wrap-anywhere px-0.5 py-[5px] text-start text-sm font-semibold"
            aria-expanded={expanded}
            aria-controls={`${id}-models`}
          >
            {title}
          </DisclosureTrigger>
          {canRefresh ? (
            <div className="model-catalog-controls flex flex-wrap items-center gap-x-2.5 gap-y-1 text-muted">
              {service.catalogAt ? (
                <small>
                  {st("上次更新")}{" "}
                  <time dateTime={service.catalogAt}>
                    {new Date(service.catalogAt).toLocaleString()}
                  </time>
                </small>
              ) : null}
              <Button
                type="button"
                variant="secondary"
                size="sm"
                className="secondary"
                disabled={busy || loading}
                aria-label={st("刷新模型：") + title + ""}
                onClick={refresh}
              >
                {loading ? st("正在刷新模型…") : st("刷新模型")}
              </Button>
            </div>
          ) : null}
          {isCustom ? (
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="secondary"
              disabled={busy}
              onClick={() => manage()}
            >
              {st("添加模型")}
            </Button>
          ) : null}
        </div>
        {catalogError && !loading ? (
          <p
            className="model-catalog-message model-error m-0 mb-[7px] wrap-anywhere text-xs text-danger"
            role="status"
          >
            {catalogError}
          </p>
        ) : null}
        <DisclosureContent
          forceMount
          id={`${id}-models`}
          className="p-0 [&[hidden]]:hidden"
          hidden={!expanded}
        >
          {profiles.length ? (
            <ul className="m-0 list-none rounded-[10px] border border-subtle bg-raised px-[13px] py-0 [&>li+li]:border-t [&>li+li]:border-subtle">
              {profiles.map((profile) => {
                const label = profile.displayName || profile.model;
                return (
                  <li
                    key={profile.id}
                    className="flex min-h-[42px] min-w-0 items-center justify-between gap-3 px-0.5 py-[5px] text-sm [&>span]:min-w-0 [&>span]:wrap-anywhere"
                    data-testid="model-setup-row"
                    data-profile={profile.id}
                  >
                    <span title={profile.model}>{label}</span>
                    <div className="model-row-actions flex shrink-0 items-center gap-1">
                      {!isCustom && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          className="plain text-muted hover:text-primary"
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
                        </Button>
                      )}

                      {service.authKind !== "account" ? (
                        <>
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            className="plain text-muted hover:text-primary"
                            aria-label={st("编辑模型：") + label + ""}
                            disabled={busy}
                            onClick={() => manage(profile)}
                          >
                            {st("编辑")}
                          </Button>
                          {isCustom && service.probeAvailable ? (
                            <Button
                              type="button"
                              variant="ghost"
                              size="sm"
                              className="plain text-muted hover:text-primary"
                              aria-label={st("测试模型：") + label + ""}
                              disabled={busy}
                              onClick={() => probe(profile)}
                            >
                              {st("测试模型")}
                            </Button>
                          ) : null}
                        </>
                      ) : null}
                      <Switch
                        className="model-visibility-switch"
                        checked={profile.visible !== false}
                        aria-label={st("在模型选择中显示 ") + label + ""}
                        disabled={busy}
                        aria-disabled={busy}
                        onCheckedChange={() => {
                          if (!busy) toggle(profile);
                        }}
                      />
                    </div>
                  </li>
                );
              })}
            </ul>
          ) : (
            <p className="model-visibility-empty m-0 text-sm text-muted">
              {st("暂无模型。")}
            </p>
          )}
        </DisclosureContent>
      </section>
    </Disclosure>
  );
}
