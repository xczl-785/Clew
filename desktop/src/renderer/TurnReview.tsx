import type { PatchDetails } from "../transcript-facts";
import { useI18n } from "./i18n";

export type TurnReview = {
  id: string;
  kind: "turn";
  diff: string | null;
  paths: string[];
  truncated: boolean;
  turnKey?: string;
};

export function turnReview(
  id: string,
  tool: string,
  patch: PatchDetails | null,
  turnKey?: string,
): TurnReview | null {
  if (!patch?.confirmed) return null;
  const diff =
    tool === "get_turn_diff" && patch.exact
      ? patch.diff
      : tool === "apply_patch" && patch.turnExact
        ? patch.turnDiff
        : undefined;
  if (diff === undefined) return null;
  return {
    id: "turn:" + id,
    kind: "turn",
    diff,
    paths: patch.paths.slice(),
    truncated: patch.truncated,
    turnKey,
  };
}

// Existing receipts include the exact recorded text. Unlike worktree review,
// this snapshot does not open paths, run Git, or replace a later file delta.
export function StaticTurnDiff({ report }: { report: TurnReview }) {
  const t = useI18n();
  return (
    <div className="right-turn-diff grid gap-3 p-3.5 [&_header]:grid [&_header]:gap-1 [&_small]:text-muted [&_p]:text-muted [&_pre]:m-0 [&_pre]:max-w-full [&_pre]:overflow-auto [&_pre]:border [&_pre]:border-workbench-rule [&_pre]:bg-workbench-review [&_pre]:p-2.5 [&_pre]:font-mono [&_pre]:text-xs [&_pre]:leading-[1.6]">
      <header>
        <strong>{t("本轮净差异", "Turn diff", "本輪淨差異")}</strong>
        <small>
          {t(
            "这是回执记录时的差异，不是当前工作树。",
            "Captured when this tool finished, not the current worktree.",
            "這是回執記錄時的差異，不是目前工作樹。",
          )}
        </small>
      </header>
      {report.truncated && (
        <p role="status">
          {t(
            "此报告仅保留部分内容。",
            "This report contains a retained preview only.",
            "此報告僅保留部分內容。",
          )}
        </p>
      )}
      {report.diff ? (
        <pre
          tabIndex={0}
          aria-label={t("本轮差异文本", "Recorded turn diff", "本輪差異文字")}
        >
          {report.diff}
        </pre>
      ) : (
        <p>
          {t(
            "本轮没有净文本差异。",
            "This turn has no net text diff.",
            "本輪沒有淨文字差異。",
          )}
        </p>
      )}
    </div>
  );
}
