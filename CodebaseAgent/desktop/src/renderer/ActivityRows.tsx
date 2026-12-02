import type { ReactNode } from "react";
import type { Item } from "./session";
import {
  groupActivity,
  activityHintLabel,
  type ActivityHint,
} from "./activity";
import { useI18n } from "./i18n";
import "./activity.css";
/** Default open preserves established transcript/search visibility; the user
 * can fold a turn's work without folding its delivered answer. */
export function ActivityRows({
  items,
  render,
}: {
  items: Item[];
  render: (item: Item) => ReactNode;
}) {
  const t = useI18n();
  return groupActivity(items).map((group) =>
    group.activity ? (
      <details key={group.id} className="turn-work" open>
        <summary>
          {t("工作过程", "Work process", "工作過程")}{" "}
          <small>{group.items.length}</small>
        </summary>
        <div>{group.items.map(render)}</div>
      </details>
    ) : (
      <div key={group.id}>{group.items.map(render)}</div>
    ),
  );
}

export function RuntimeActivityHint({ hint }: { hint: ActivityHint }) {
  const t = useI18n();
  return (
    <p className="activity-runtime-hint" role="status">
      {activityHintLabel(hint, t)}
    </p>
  );
}
