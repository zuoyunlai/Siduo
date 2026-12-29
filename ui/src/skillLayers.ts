import type { SkillEntry } from "./skills";
import { translate } from "./i18n";

export type SkillLayer = "project" | "plugin" | "global" | "builtin";

const PLUGIN_SEGMENTS = [
  "/.agents/plugins/",
  "/.goose/plugins/",
  "/.claude/plugins/",
];

export function skillLayer(entry: SkillEntry): SkillLayer {
  if (entry.type === "builtinSkill" || entry.path.startsWith("builtin://")) {
    return "builtin";
  }
  const path = entry.path.replace(/\\/g, "/").toLowerCase();
  if (PLUGIN_SEGMENTS.some((segment) => path.includes(segment))) {
    return "plugin";
  }
  return entry.global ? "global" : "project";
}

export function skillLayerKey(layer: SkillLayer): string {
  switch (layer) {
    case "project":
      return translate("工作区");
    case "plugin":
      return translate("插件");
    case "global":
      return translate("全局");
    case "builtin":
      return translate("内置");
  }
}
