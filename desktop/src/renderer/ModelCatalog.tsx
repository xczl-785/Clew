import { Button, Input } from "./ui";
import { settingsText as st } from "./settings-locales";
import { useState, type ReactNode } from "react";
import {
  type Service,
  type Provider,
  type Profile,
} from "./model-management-support";

export function ServiceRow({
  title,
  status,
  actions,
  children,
  service,
  provider,
}: {
  title: string;
  status: ReactNode;
  actions: ReactNode;
  children?: ReactNode;
  service?: Service;
  provider?: Provider;
}) {
  return (
    <article
      className="model-service-row min-w-0 rounded-[9px] border border-subtle bg-raised px-3.5 py-[11px] @max-[510px]/models-panel:px-[11px]"
      data-testid={service ? "model-service-row" : "model-provider-row"}
      data-service={service?.id}
      data-backend={service?.backend ?? provider?.backend}
    >
      <div className="model-service-line flex min-w-0 flex-wrap items-center justify-between gap-x-2.5 gap-y-1.5">
        <div className="model-service-identity flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1.5 [&>h4]:m-0 [&>h4]:wrap-anywhere [&>h4]:text-base [&>h4]:font-medium">
          <h4>{title}</h4>
          <div className="model-badges flex flex-wrap gap-1 empty:hidden">
            {status}
          </div>
        </div>
        <div className="model-service-actions ms-auto flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1.5">
          {actions}
        </div>
      </div>
      {children}
    </article>
  );
}

export function CustomCatalog({
  service,
  profiles,
  onAdd,
}: {
  service: Service;
  profiles: Profile[];
  onAdd: (candidate: NonNullable<Service["catalogModels"]>[number]) => void;
}) {
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(24);
  const models = service.catalogModels!;
  const matching = models.filter((model) =>
    `${model.label} ${model.id}`
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  const added = new Set(profiles.map((profile) => profile.model));
  const labels = new Map<string, number>();
  for (const model of models)
    labels.set(model.label, (labels.get(model.label) ?? 0) + 1);
  return (
    <section
      className="model-service-detail mt-2.5 max-w-[520px] border-t border-subtle pt-[9px] [&[hidden]]:hidden [&>p]:my-1 [&>p]:wrap-anywhere [&>p]:text-xs [&>p]:text-muted [&>.model-actions]:mt-2.5"
      aria-label={st("查询结果")}
    >
      {models.length > 24 && (
        <Input
          type="search"
          className="model-visibility-search h-[38px] w-full rounded-lg bg-raised px-3"
          aria-label={st("搜索模型")}
          placeholder={st("搜索模型…")}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setLimit(24);
          }}
        />
      )}
      {matching.length === 0 && (
        <p className="model-help mt-[9px] mb-0 wrap-anywhere text-xs leading-[1.8] text-muted">
          {st("没有匹配的模型。")}
        </p>
      )}
      {matching.slice(0, limit).map((model) => (
        <div
          key={model.id}
          className="model-actions flex flex-wrap items-center gap-2"
        >
          <span title={model.id}>
            {labels.get(model.label)! > 1
              ? `${model.label} · ${model.id}`
              : model.label}
          </span>
          {added.has(model.id) ? (
            <span className="model-badge rounded-[5px] border border-subtle bg-raised px-[5px] py-px text-[10px] leading-[1.55] text-muted">
              {st("已添加")}
            </span>
          ) : (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="plain text-muted hover:text-primary"
              onClick={() => onAdd(model)}
            >
              {st("添加")}
            </Button>
          )}
        </div>
      ))}
      {matching.length > limit && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="plain text-muted hover:text-primary"
          onClick={() => setLimit((n) => n + 24)}
        >
          {st("显示更多")}
        </Button>
      )}
    </section>
  );
}
