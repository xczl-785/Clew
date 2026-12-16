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
      className="model-service-row"
      data-testid={service ? "model-service-row" : "model-provider-row"}
      data-service={service?.id}
      data-backend={service?.backend ?? provider?.backend}
    >
      <div className="model-service-line">
        <div className="model-service-identity">
          <h4>{title}</h4>
          <div className="model-badges">{status}</div>
        </div>
        <div className="model-service-actions">{actions}</div>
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
    <section className="model-service-detail" aria-label={st("查询结果")}>
      {models.length > 24 && (
        <input
          type="search"
          className="model-visibility-search"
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
        <p className="model-help">{st("没有匹配的模型。")}</p>
      )}
      {matching.slice(0, limit).map((model) => (
        <div key={model.id} className="model-actions">
          <span title={model.id}>
            {labels.get(model.label)! > 1
              ? `${model.label} · ${model.id}`
              : model.label}
          </span>
          {added.has(model.id) ? (
            <span className="model-badge">{st("已添加")}</span>
          ) : (
            <button
              type="button"
              className="plain"
              onClick={() => onAdd(model)}
            >
              {st("添加")}
            </button>
          )}
        </div>
      ))}
      {matching.length > limit && (
        <button
          type="button"
          className="plain"
          onClick={() => setLimit((n) => n + 24)}
        >
          {st("显示更多")}
        </button>
      )}
    </section>
  );
}
