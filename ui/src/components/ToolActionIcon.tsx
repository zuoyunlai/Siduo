import {
  ArrowRightLeft,
  Atom,
  FilePlus,
  FileText,
  FolderOpen,
  Globe,
  Pencil,
  Repeat,
  Search,
  Terminal,
  Trash2,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useT } from "../i18n";
import type { ToolAction } from "../toolTitle";

export interface ToolActionIconSpec {
  icon: LucideIcon;
  /** Theme semantic colour; never a hard-coded hex so light/dark and palettes stay consistent. */
  className: string;
  /** i18n key for the tooltip. */
  labelKey: string;
}

/**
 * One icon per tool action. The colour encodes the kind of effect the call has
 * (read-only blue, writing green, editing amber, deleting red, thinking in the
 * theme accent), so a long transcript can be skimmed by colour instead of text.
 */
export const TOOL_ACTION_ICON: Record<ToolAction, ToolActionIconSpec> = {
  read: { icon: FileText, className: "text-info", labelKey: "读取" },
  edit: { icon: Pencil, className: "text-warning", labelKey: "编辑" },
  write: { icon: FilePlus, className: "text-success", labelKey: "写入" },
  delete: { icon: Trash2, className: "text-destructive", labelKey: "删除" },
  move: {
    icon: ArrowRightLeft,
    className: "text-muted-foreground",
    labelKey: "移动",
  },
  list: {
    icon: FolderOpen,
    className: "text-muted-foreground",
    labelKey: "列出",
  },
  search: { icon: Search, className: "text-info", labelKey: "搜索" },
  execute: { icon: Terminal, className: "text-info", labelKey: "执行" },
  fetch: { icon: Globe, className: "text-info", labelKey: "网络请求" },
  think: { icon: Atom, className: "text-primary", labelKey: "思考" },
  switch_mode: {
    icon: Repeat,
    className: "text-muted-foreground",
    labelKey: "切换模式",
  },
};

export interface ToolActionIconProps {
  action?: ToolAction;
  className?: string;
}

/**
 * Decorative action marker for a tool call. Unknown actions render nothing —
 * the tool title stays the only carrier of meaning.
 */
export function ToolActionIcon({ action, className }: ToolActionIconProps) {
  const t = useT();
  if (!action) return null;
  const spec = TOOL_ACTION_ICON[action];
  if (!spec) return null;
  const Icon = spec.icon;
  return (
    <span
      aria-hidden="true"
      title={t(spec.labelKey)}
      className={`flex shrink-0 items-center ${spec.className}${className ? ` ${className}` : ""}`}
    >
      <Icon className="h-3.5 w-3.5" />
    </span>
  );
}
