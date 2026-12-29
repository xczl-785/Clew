import { settingsText as st } from "./settings-locales";
import { Badge } from "./ui";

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
    <Badge
      intent={positive ? "positive" : warning ? "warn" : "neutral"}
      className={
        "clew-plugin-badge flex-none gap-[5px] whitespace-nowrap border-0 px-[7px] py-[3px] text-[11px] font-normal leading-[1.15] before:size-[5px] before:rounded-full before:bg-current before:content-['']" +
        (positive ? " positive" : warning ? " warning" : "")
      }
    >
      {st(text)}
    </Badge>
  );
}
