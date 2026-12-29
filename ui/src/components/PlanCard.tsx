import { useT } from "../i18n";
import type {
  PlanEntryItem,
  PlanEntryPriority,
  PlanEntryStatus,
  TranscriptItem,
} from "../acp/transcript";
import { MarkdownMessage } from "./MarkdownMessage";

type PlanItem = Extract<TranscriptItem, { kind: "plan" }>;

const STATUS_LABEL: Record<PlanEntryStatus, string> = {
  pending: "待办",
  in_progress: "进行中",
  completed: "已完成",
};

const PRIORITY_LABEL: Record<PlanEntryPriority, string> = {
  high: "高优先级",
  medium: "中优先级",
  low: "低优先级",
};

const STATUS_GLYPH: Record<PlanEntryStatus, string> = {
  pending: "○",
  in_progress: "◐",
  completed: "✓",
};

const STATUS_CLASS: Record<PlanEntryStatus, string> = {
  pending: "text-muted-foreground",
  in_progress: "text-info",
  completed: "text-success",
};

export function PlanCard({ item }: { item: PlanItem }) {
  const t = useT();
  const markdown =
    typeof item.markdown === "string" && item.markdown.trim().length > 0
      ? item.markdown
      : null;
  if (markdown === null && item.entries.length === 0) return null;
  const completed = item.entries.filter(
    (entry) => entry.status === "completed",
  ).length;

  return (
    <section
      data-item-id={item.id}
      data-item-kind="plan"
      aria-label={t("执行计划")}
      className="my-2 rounded-xl border border-border/80 bg-card/70 px-3.5 py-2.5 text-sm shadow-sm"
    >
      <header className="mb-1.5 flex items-center gap-2 text-xs font-medium text-muted-foreground">
        <span>{t("执行计划")}</span>
        {item.entries.length > 0 ? (
          <span className="tabular-nums">
            {t("{done}/{total} 已完成", {
              done: completed,
              total: item.entries.length,
            })}
          </span>
        ) : null}
      </header>
      {markdown !== null ? (
        <div className="text-[13px]">
          <MarkdownMessage text={markdown} />
        </div>
      ) : (
        <ul className="space-y-1.5">
          {item.entries.map((entry: PlanEntryItem, index: number) => (
            <li
              key={`${item.id}-${index}`}
              className="flex items-start gap-2"
              data-status={entry.status}
            >
              <span
                aria-hidden="true"
                className={`mt-0.5 w-4 shrink-0 text-center leading-5 ${STATUS_CLASS[entry.status]}`}
              >
                {STATUS_GLYPH[entry.status]}
              </span>
              <span
                className={`min-w-0 flex-1 break-words leading-5 ${
                  entry.status === "completed"
                    ? "text-muted-foreground line-through"
                    : ""
                }`}
              >
                {entry.content}
              </span>
              <span className="shrink-0 rounded-full border border-border/70 px-1.5 py-0.5 text-[10px] leading-4 text-muted-foreground">
                {t(STATUS_LABEL[entry.status])}
              </span>
              <span className="shrink-0 rounded-full bg-muted px-1.5 py-0.5 text-[10px] leading-4 text-muted-foreground">
                {t(PRIORITY_LABEL[entry.priority])}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
