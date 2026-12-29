import { translate, type Language } from "../i18n";

const PATTERNS: Array<{
  pattern: RegExp;
  format: (subject: string, language: Language) => string;
}> = [
  {
    pattern: /^the link does not point to a Ztheme theme$/,
    format: (_subject, language) =>
      translate("链接没有指向 Ztheme 主题", undefined, language),
  },
  {
    pattern: /^could not read the theme from the link$/,
    format: (_subject, language) =>
      translate("无法从链接读取主题", undefined, language),
  },
  {
    pattern: /^the theme link did not return JSON$/,
    format: (_subject, language) =>
      translate("主题链接没有返回 JSON", undefined, language),
  },
  {
    pattern: /^the theme is too large$/,
    format: (_subject, language) =>
      translate("主题数据过大", undefined, language),
  },
  {
    pattern: /^theme contains no supported variables$/,
    format: (_subject, language) =>
      translate("没有可用的主题变量", undefined, language),
  },
  {
    pattern: /^(.*) is not a supported theme variable$/,
    format: (subject, language) =>
      translate("{subject} 不是支持的主题变量", { subject }, language),
  },
  {
    pattern: /^(.*) is not a supported section$/,
    format: (subject, language) =>
      translate("{subject} 不是支持的分区", { subject }, language),
  },
  {
    pattern: /^(.*) is not allowed$/,
    format: (subject, language) =>
      translate("{subject} 不允许使用", { subject }, language),
  },
  {
    pattern: /^(.*) must be an oklch\(\) colour$/,
    format: (subject, language) =>
      translate("{subject} 必须是 oklch() 颜色", { subject }, language),
  },
  {
    pattern: /^(.*) must be a rem or px length$/,
    format: (subject, language) =>
      translate("{subject} 必须是 rem 或 px 长度", { subject }, language),
  },
  {
    pattern: /^(.*) must be an em or rem length$/,
    format: (subject, language) =>
      translate("{subject} 必须是 em 或 rem 长度", { subject }, language),
  },
  {
    pattern: /^(.*) is not a safe font stack$/,
    format: (subject, language) =>
      translate("{subject} 不是安全的字体栈", { subject }, language),
  },
  {
    pattern: /^(.*) is not a safe shadow value$/,
    format: (subject, language) =>
      translate("{subject} 不是安全的阴影值", { subject }, language),
  },
  {
    pattern: /^(.*) is not a safe shadow colour$/,
    format: (subject, language) =>
      translate("{subject} 不是安全的阴影颜色", { subject }, language),
  },
  {
    pattern: /^(.*) must be a number between 0 and 1$/,
    format: (subject, language) =>
      translate("{subject} 必须是 0 到 1 之间的数", { subject }, language),
  },
  {
    pattern: /^(.*) must be a px or rem length$/,
    format: (subject, language) =>
      translate("{subject} 必须是 px 或 rem 长度", { subject }, language),
  },
  {
    pattern: /^(.*) must be a string$/,
    format: (subject, language) =>
      translate("{subject} 必须是字符串", { subject }, language),
  },
  {
    pattern: /^(.*) must be an object$/,
    format: (subject, language) =>
      translate("{subject} 必须是对象", { subject }, language),
  },
];

export function localizeThemeIssue(
  issue: string,
  language: Language,
): string {
  if (language !== "zh") return issue;
  for (const { pattern, format } of PATTERNS) {
    const match = pattern.exec(issue);
    if (match) return format(match[1], language);
  }
  return issue;
}
