import { translate } from "./i18n";
import { missingToolNames } from "./toolCoverage";

export interface SkillEntry {
  type: string;
  name: string;
  description: string;
  content: string;
  path: string;
  global: boolean;
  writable: boolean;
  supportingFiles?: string[];
  properties?: Record<string, unknown>;
  /** Set by the Host-first goose merge; never written to SKILL.md. */
  hostManaged?: boolean;
}

export interface SkillInput {
  name: string;
  description: string;
  content: string;
  global: boolean;
}

export interface SkillImportOptions {
  allowRiskyProperties?: boolean;
}

export type SkillLintLevel = "error" | "warning";

export interface SkillLintIssue {
  level: SkillLintLevel;
  field: "name" | "description" | "content";
  message: string;
}

const WORKFLOW_WORDS =
  /(步骤|流程|第[一二三四五]步|首先|然后|最后|step\s*\d|first,|then|workflow)/i;
const TRIGGER_PREFIX = /^(当|用于|需要|Use when|Use this when|when\b)/i;
const TOOL_NAMES = /\b(load_skill|read_file|write_file|apply_patch|bash|shell)\b/i;
const CHANGELOG_HEADING =
  /^#{1,6}\s+.*(?:更新日志|版本历史|变更记录|changelog|release notes)/i;
const HAN = /\p{Script=Han}/u;
const ASCII_SPACE = /[ \t\n\r\f\v]/;

/**
 * 粗略估算技能正文占用的上下文 Token，只用于发现异常增长和横向比较。
 * 汉字与全角标点按 1.5、ASCII 非空白按 4 字符 1 个、其余字符按 1 个估算。
 */
export function estimateSkillTokens(text: string): number {
  if (!text) return 0;
  let cjk = 0;
  let ascii = 0;
  let other = 0;
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0;
    if (
      HAN.test(char) ||
      (code >= 0x3000 && code <= 0x303f) ||
      (code >= 0xff00 && code <= 0xffef)
    ) {
      cjk += 1;
    } else if (code <= 0x7f) {
      if (!ASCII_SPACE.test(char)) ascii += 1;
    } else {
      other += 1;
    }
  }
  return Math.ceil(cjk * 1.5 + ascii / 4 + other);
}

function hasChangelogHeading(content: string): boolean {
  return content
    .split(/\r?\n/)
    .some((line) => CHANGELOG_HEADING.test(line.trim()));
}

export function lintSkill(
  input: Pick<SkillInput, "name" | "description" | "content">,
): SkillLintIssue[] {
  const issues: SkillLintIssue[] = [];
  const name = input.name.trim();
  const description = input.description.trim();
  const content = input.content.trim();

  if (!name) {
    issues.push({
      level: "error",
      field: "name",
      message: translate("技能名称不能为空"),
    });
  } else if (!/^[A-Za-z0-9-]+$/.test(name)) {
    issues.push({
      level: "warning",
      field: "name",
      message: translate("技能名称建议只使用字母、数字和连字符"),
    });
  }

  if (!description) {
    issues.push({
      level: "warning",
      field: "description",
      message: translate("建议填写描述，模型靠描述判断何时加载"),
    });
  } else {
    if (description.length > 1024) {
      issues.push({
        level: "warning",
        field: "description",
        message: translate("描述过长，建议控制在 1024 字符以内"),
      });
    }
    if (WORKFLOW_WORDS.test(description)) {
      issues.push({
        level: "warning",
        field: "description",
        message: translate("描述只写何时使用，不要总结流程"),
      });
    } else if (!TRIGGER_PREFIX.test(description)) {
      issues.push({
        level: "warning",
        field: "description",
        message: translate("描述建议以“当…时使用”开头，写清触发条件"),
      });
    }
  }

  if (!content) {
    issues.push({
      level: "error",
      field: "content",
      message: translate("技能内容不能为空"),
    });
  } else {
    if (content.split("\n").length > 300) {
      issues.push({
        level: "warning",
        field: "content",
        message: translate("技能内容较长，建议拆分到支持文件"),
      });
    }
    if (TOOL_NAMES.test(content)) {
      issues.push({
        level: "warning",
        field: "content",
        message: translate(
          "技能正文建议描述动作而不是具体工具名，便于跨后端复用",
        ),
      });
    }
    if (hasChangelogHeading(content)) {
      issues.push({
        level: "warning",
        field: "content",
        message: translate(
          "正文疑似包含更新日志，建议移到 CHANGELOG，避免持续占用上下文",
        ),
      });
    }
  }

  return issues;
}

export interface SkillHealthIssue {
  skill: string;
  level: SkillLintLevel;
  message: string;
  params?: Record<string, string | number>;
}

/**
 * 对生效技能做只读体检：复用草稿 lint，并在工具列表可知时补上不可用工具提醒。
 * 被覆盖的技能不应传给这里（它们由分层查询单独展示）。
 */
export function skillHealth(
  entries: SkillEntry[],
  toolNames: ReadonlySet<string> | null,
): SkillHealthIssue[] {
  const issues: SkillHealthIssue[] = [];
  for (const entry of entries) {
    for (const issue of lintSkill(entry)) {
      issues.push({
        skill: entry.name,
        level: issue.level,
        message: issue.message,
      });
    }
    const missing = missingToolNames(
      skillMeta(entry).allowedTools,
      toolNames,
    );
    if (missing.length > 0) {
      issues.push({
        skill: entry.name,
        level: "warning",
        message: translate("工具不可用：{names}"),
        params: { names: missing.join("、") },
      });
    }
  }
  return issues;
}

export interface SkillHealthGroup {
  /** Stable key for the rule (level + message + params). */
  key: string;
  level: SkillLintLevel;
  message: string;
  params?: Record<string, string | number>;
  /** Distinct skill names that hit this rule. */
  skills: string[];
}

/**
 * Groups the read-only health issues by lint rule so the settings panel can
 * show each rule once with a count and list the affected skills on demand.
 * Errors sort before warnings; within a level, the most widespread rule first.
 */
export function groupSkillHealth(
  issues: SkillHealthIssue[],
): SkillHealthGroup[] {
  const groups = new Map<string, SkillHealthGroup>();
  for (const issue of issues) {
    const key = `${issue.level}\u0000${issue.message}\u0000${JSON.stringify(issue.params ?? null)}`;
    let group = groups.get(key);
    if (!group) {
      group = {
        key,
        level: issue.level,
        message: issue.message,
        ...(issue.params ? { params: issue.params } : {}),
        skills: [],
      };
      groups.set(key, group);
    }
    if (!group.skills.includes(issue.skill)) {
      group.skills.push(issue.skill);
    }
  }
  return [...groups.values()].sort((left, right) => {
    if (left.level !== right.level) return left.level === "error" ? -1 : 1;
    return right.skills.length - left.skills.length;
  });
}

export interface SkillMeta {
  userInvocable: boolean;
  modelInvocable: boolean;
  argumentHint: string | null;
  allowedTools: string[];
  disallowedTools: string[];
  paths: string[];
  model: string | null;
  effort: string | null;
  fork: boolean;
  agent: string | null;
}

export type SkillFieldSupport = "enforced" | "stored" | "ignored";

/** Imported frontmatter fields that need explicit confirmation before writing. */
export const RISKY_SKILL_FIELDS = [
  "hooks",
  "allowed-tools",
  "disallowed-tools",
  "model",
  "effort",
  "context",
  "agent",
  "shell",
  "background",
] as const;

/**
 * Reads the risky frontmatter field names from a skill import payload without
 * trusting its shape; malformed JSON has no risky fields to confirm here (the
 * backend will reject it with a parse error).
 */
export function riskySkillProperties(data: string): string[] {
  try {
    const parsed: unknown = JSON.parse(data);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return [];
    }
    const properties = (parsed as { properties?: unknown }).properties;
    if (!properties || typeof properties !== "object" || Array.isArray(properties)) {
      return [];
    }
    const risky = new Set<string>(RISKY_SKILL_FIELDS);
    return Object.keys(properties).filter((key) =>
      risky.has(key.trim().toLowerCase()),
    );
  } catch {
    return [];
  }
}

const FIELD_SUPPORT: Record<string, SkillFieldSupport> = {
  name: "enforced",
  description: "enforced",
  "argument-hint": "enforced",
  "user-invocable": "enforced",
  "disable-model-invocation": "enforced",
  "allowed-tools": "enforced",
  "disallowed-tools": "enforced",
  paths: "enforced",
  model: "enforced",
  effort: "enforced",
  context: "enforced",
  agent: "enforced",
};

export function skillFieldSupport(field: string): SkillFieldSupport {
  return FIELD_SUPPORT[field] ?? "ignored";
}

function readBoolean(value: unknown): boolean | null {
  if (typeof value === "boolean") return value;
  if (typeof value === "number") {
    if (value === 1) return true;
    if (value === 0) return false;
    return null;
  }
  if (typeof value === "string") {
    const normalized = value.trim().toLowerCase();
    if (["true", "1", "yes", "on"].includes(normalized)) return true;
    if (["false", "0", "no", "off"].includes(normalized)) return false;
  }
  return null;
}

function readString(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed ? trimmed : null;
}

// Tool names may contain spaces inside parentheses, e.g. Bash(git status:*).
function splitOutsideParens(value: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let current = "";
  for (const char of value) {
    if (char === "(") depth += 1;
    if (char === ")") depth = Math.max(0, depth - 1);
    if (depth === 0 && (char === "," || /\s/.test(char))) {
      if (current.trim()) parts.push(current.trim());
      current = "";
    } else {
      current += char;
    }
  }
  if (current.trim()) parts.push(current.trim());
  return parts;
}

function readList(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.flatMap((item) =>
      typeof item === "string" ? splitOutsideParens(item) : [],
    );
  }
  if (typeof value === "string") return splitOutsideParens(value);
  return [];
}

export function skillMeta(
  entry: Pick<SkillEntry, "properties">,
): SkillMeta {
  const properties = entry.properties ?? {};
  return {
    userInvocable: readBoolean(properties["user-invocable"]) ?? true,
    modelInvocable:
      !(readBoolean(properties["disable-model-invocation"]) ?? false),
    argumentHint: readString(properties["argument-hint"]),
    allowedTools: readList(properties["allowed-tools"]),
    disallowedTools: readList(properties["disallowed-tools"]),
    paths: readList(properties["paths"]),
    model: readString(properties.model),
    effort: readString(properties.effort),
    fork: readString(properties.context) === "fork",
    agent: readString(properties.agent),
  };
}

export function filterUserInvocableCommands<T extends { name: string }>(
  commands: T[],
  skills: SkillEntry[],
): T[] {
  if (skills.length === 0) return commands;
  const hidden = new Set<string>();
  for (const skill of skills) {
    if (skillMeta(skill).userInvocable) continue;
    hidden.add(skill.name);
    hidden.add(skill.name.split(":").pop() ?? skill.name);
  }
  if (hidden.size === 0) return commands;
  return commands.filter((command) => {
    if (hidden.has(command.name)) return false;
    const short = command.name.split(":").pop() ?? command.name;
    return !hidden.has(short);
  });
}
