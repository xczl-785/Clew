import { settingsText as st } from "./settings-locales";

export function PluginStatusBadge({
  text,
  positive,
  warning,
}: {
  text: string;
  positive?: boolean;
  warning?: boolean;
}) {
  return (
    <span
      className={
        "clew-plugin-badge" +
        (positive ? " positive" : warning ? " warning" : "")
      }
    >
      {st(text)}
    </span>
  );
}
