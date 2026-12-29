import type { TranscriptItem } from "./acp/transcript";
import { transcriptText } from "./acp/transcript";

export interface MessageEstimate {
  label: string;
  tokens: number;
}

function kindLabel(
  kind: string,
  translate: (key: string) => string,
): string {
  switch (kind) {
    case "user":
      return translate("用户消息");
    case "assistant":
      return translate("助手消息");
    case "tool":
      return translate("工具调用");
    case "thought":
      return translate("思考");
    case "error":
      return translate("错误");
    default:
      return kind;
  }
}

const MAX_ESTIMATES = 50;

export function estimateMessages(
  items: TranscriptItem[],
  translate: (key: string) => string,
  limit = MAX_ESTIMATES,
): MessageEstimate[] {
  const estimates: MessageEstimate[] = [];
  let index = 0;
  for (const item of items) {
    const text = transcriptText(item);
    if (!text.trim()) continue;
    index += 1;
    estimates.push({
      label: `${index}. ${kindLabel(item.kind, translate)}`,
      tokens: Math.ceil(text.length / 4),
    });
  }
  return estimates.slice(-limit);
}
