import type { AppState } from "./store";
import {
  isTransientAttentionKind,
  markAllAttentionRead,
  markAttentionRead,
  removeAttentionItem,
  removeReadAttentionItems,
  type AttentionItem,
} from "./attention";

export type AttentionReadActions = Pick<
  AppState,
  "markAttentionRead" | "markAllAttentionRead" | "clearReadAttention" | "dismissAttention"
>;

interface AttentionReadDeps {
  getItems: () => AttentionItem[];
  setItems: (items: AttentionItem[]) => void;
  publish: () => void;
}

/**
 * Read/dismiss transitions for the attention inbox. The store still owns the
 * closure variable and replaces it through these callbacks; `publish` persists
 * and projects the new list into `attention`.
 */
export function createAttentionReadActions({
  getItems,
  setItems,
  publish,
}: AttentionReadDeps): AttentionReadActions {
  return {
    markAttentionRead(id) {
      setItems(markAttentionRead(getItems(), id));
      publish();
    },
    markAllAttentionRead() {
      setItems(markAllAttentionRead(getItems()));
      publish();
    },
    clearReadAttention() {
      setItems(removeReadAttentionItems(getItems()));
      publish();
    },
    dismissAttention(id) {
      const item = getItems().find((entry) => entry.id === id);
      if (!item || isTransientAttentionKind(item.kind)) return;
      setItems(removeAttentionItem(getItems(), id));
      publish();
    },
  };
}
