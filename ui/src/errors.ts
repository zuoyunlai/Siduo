import { SKILL_ERROR_TEXT, translate } from "./i18n";
import { localizeBackendMessage } from "./backendMessages";
import { acpCloseReasonOf } from "./acp/closeReason";

function withCloseReason(message: string, error: unknown): string {
  if (!message.includes("ACP connection closed")) return message;
  const reason = acpCloseReasonOf(error);
  return reason ? translate("后端连接已断开：{reason}", { reason }) : message;
}

function errorData(error: unknown): unknown {
  return error instanceof Error ? (error as { data?: unknown }).data : undefined;
}

function isCreditsExhausted(data: unknown, message: string): boolean {
  if (data && typeof data === "object") {
    const reason = (data as { reason?: unknown }).reason;
    if (reason === "credits_exhausted") return true;
  }
  return /add more credits|insufficient balance/i.test(message);
}

function isAuthRequired(message: string): boolean {
  return /authentication required|invalid api key|incorrect api key/i.test(
    message,
  );
}

function isTurnFailed(data: unknown): boolean {
  return (
    !!data &&
    typeof data === "object" &&
    (data as { reason?: unknown }).reason === "turn_failed"
  );
}

export function errorText(error: unknown): string {
  return localizeBackendMessage(
    localizeSkillError(
      localizeMcpError(
        withCloseReason(
          error instanceof Error ? error.message : String(error),
          error,
        ),
      ),
    ),
    (text, params) => translate(text, params),
  );
}

interface SkillErrorTemplate {
  pattern: RegExp;
  key: string;
  /** Capture group names in order (group i + 1 maps to params[i]). */
  params?: string[];
}

const SKILL_ERROR_TEMPLATES: SkillErrorTemplate[] = [
  {
    pattern: /^导入技能包含需要确认的可执行 frontmatter 字段：(.+)$/,
    key: "导入技能包含需要确认的可执行 frontmatter 字段：{fields}",
    params: ["fields"],
  },
  {
    pattern: /^导入团队资产包含需要确认的可执行 frontmatter 字段：(.+)$/,
    key: "导入团队资产包含需要确认的可执行 frontmatter 字段：{fields}",
    params: ["fields"],
  },
  { pattern: /^无法读取技能目录：(.+)$/, key: "无法读取技能目录：{error}", params: ["error"] },
  {
    pattern: /^技能目录包含符号链接或 junction：(.+)$/,
    key: "技能目录包含符号链接或 junction：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^技能附属文件数量超过上限（(\d+) 个）$/,
    key: "技能附属文件数量超过上限（{max} 个）",
    params: ["max"],
  },
  {
    pattern: /^技能附属文件超过 1 MB 上限：(.+)$/,
    key: "技能附属文件超过 1 MB 上限：{path}",
    params: ["path"],
  },
  {
    pattern: /^技能附属文件总大小超过 (\d+) MB 上限$/,
    key: "技能附属文件总大小超过 {mb} MB 上限",
    params: ["mb"],
  },
  {
    pattern: /^技能附属文件不存在：(.+)$/,
    key: "技能附属文件不存在：{path}",
    params: ["path"],
  },
  {
    pattern: /^无法读取技能附属文件：(.+)$/,
    key: "无法读取技能附属文件：{error}",
    params: ["error"],
  },
  {
    pattern: /^技能附属文件不是有效的 UTF-8 文本：(.+)$/,
    key: "技能附属文件不是有效的 UTF-8 文本：{path}",
    params: ["path"],
  },
  {
    pattern: /^无法生成技能 frontmatter：(.+)$/,
    key: "无法生成技能 frontmatter：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法写入技能：(.+)$/,
    key: "无法写入技能：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法创建技能目录：(.+)$/,
    key: "无法创建技能目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^技能附属文件路径不能是绝对路径：(.+)$/,
    key: "技能附属文件路径不能是绝对路径：{raw}",
    params: ["raw"],
  },
  {
    pattern: /^技能附属文件路径不能包含 \. 或 \.\.：(.+)$/,
    key: "技能附属文件路径不能包含 . 或 ..：{raw}",
    params: ["raw"],
  },
  {
    pattern: /^技能附属文件路径不合法：(.+)$/,
    key: "技能附属文件路径不合法：{raw}",
    params: ["raw"],
  },
  {
    pattern: /^技能附属文件路径是 Windows 保留名：(.+)$/,
    key: "技能附属文件路径是 Windows 保留名：{raw}",
    params: ["raw"],
  },
  {
    pattern: /^技能附属文件路径重复：(.+)$/,
    key: "技能附属文件路径重复：{path}",
    params: ["path"],
  },
  {
    pattern: /^技能附属文件路径包含符号链接或 junction：(.+)$/,
    key: "技能附属文件路径包含符号链接或 junction：{path}",
    params: ["path"],
  },
  {
    pattern: /^技能附属文件路径指向文件夹：(.+)$/,
    key: "技能附属文件路径指向文件夹：{path}",
    params: ["path"],
  },
  {
    pattern: /^无法写入技能附属文件：(.+)$/,
    key: "无法写入技能附属文件：{error}",
    params: ["error"],
  },
  {
    pattern: /^技能附属文件路径冲突：(.+)$/,
    key: "技能附属文件路径冲突：{path}",
    params: ["path"],
  },
  {
    pattern: /^无法创建技能附属目录：(.+)$/,
    key: "无法创建技能附属目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法读取技能附属目录：(.+)$/,
    key: "无法读取技能附属目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法删除技能目录：(.+)$/,
    key: "无法删除技能目录：{error}",
    params: ["error"],
  },
  { pattern: /^无效的技能 JSON：(.+)$/, key: "无效的技能 JSON：{error}", params: ["error"] },
  {
    pattern: /^(.+) 的版本 (\d+) 不受支持$/,
    key: "{path} 的版本 {version} 不受支持",
    params: ["path", "version"],
  },
  {
    pattern: /^投影绑定数量超过上限（(\d+)）$/,
    key: "投影绑定数量超过上限（{max}）",
    params: ["max"],
  },
  {
    pattern: /^技能文件路径必须是技能目录内的相对路径：(.+)$/,
    key: "技能文件路径必须是技能目录内的相对路径：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^技能文件路径不能包含 \.\. 或空路径段：(.+)$/,
    key: "技能文件路径不能包含 .. 或空路径段：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^技能文件路径不合法：(.+)$/,
    key: "技能文件路径不合法：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^技能目录深度超过上限（(\d+) 层）$/,
    key: "技能目录深度超过上限（{depth} 层）",
    params: ["depth"],
  },
  {
    pattern: /^无法读取规范技能目录：(.+)$/,
    key: "无法读取规范技能目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法读取规范技能文件：(.+)$/,
    key: "无法读取规范技能文件：{error}",
    params: ["error"],
  },
  {
    pattern: /^规范技能目录包含符号链接或 junction（重解析点）：(.+)$/,
    key: "规范技能目录包含符号链接或 junction（重解析点）：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^无法解析规范技能文件：(.+)$/,
    key: "无法解析规范技能文件：{error}",
    params: ["error"],
  },
  {
    pattern: /^规范技能文件越出了技能目录：(.+)$/,
    key: "规范技能文件越出了技能目录：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^技能目录文件数量超过上限（(\d+) 个）$/,
    key: "技能目录文件数量超过上限（{max} 个）",
    params: ["max"],
  },
  {
    pattern: /^技能文件超过 512 KiB 上限：(.+)$/,
    key: "技能文件超过 512 KiB 上限：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^技能目录总大小超过上限（(\d+) MiB）$/,
    key: "技能目录总大小超过上限（{mb} MiB）",
    params: ["mb"],
  },
  {
    pattern: /^无法读取规范技能文件：(.+)$/,
    key: "无法读取规范技能文件：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^规范技能目录包含非普通文件：(.+)$/,
    key: "规范技能目录包含非普通文件：{relative}",
    params: ["relative"],
  },
  {
    pattern: /^无法读取技能投影 manifest：(.+)$/,
    key: "无法读取技能投影 manifest：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法创建共享技能目录：(.+)$/,
    key: SKILL_ERROR_TEXT.createSharedSkillDirFailed,
    params: ["error"],
  },
  {
    pattern: /^无法写入共享技能：(.+)$/,
    key: SKILL_ERROR_TEXT.writeSharedSkillFailed,
    params: ["error"],
  },
  {
    pattern: /^无法删除共享技能目录：(.+)$/,
    key: SKILL_ERROR_TEXT.deleteSharedSkillDirFailed,
    params: ["error"],
  },
  {
    pattern: /^无法创建投影目录：(.+)$/,
    key: "无法创建投影目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法写入技能投影：(.+)$/,
    key: "无法写入技能投影：{error}",
    params: ["error"],
  },
  {
    pattern: /^技能投影计划条目路径不合法：(.+)$/,
    key: "技能投影计划条目路径不合法：{path}",
    params: ["path"],
  },
  {
    pattern: /^技能投影计划引用了不存在的文件：(.+)$/,
    key: "技能投影计划引用了不存在的文件：{path}",
    params: ["path"],
  },
  {
    pattern: /^无法定位当前工作区：(.+)$/,
    key: "无法定位当前工作区：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法定位技能目录：(.+)$/,
    key: "无法定位技能目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法读取 (.+)：文件不存在$/,
    key: "无法读取 {path}：文件不存在",
    params: ["path"],
  },
  {
    pattern: /^无法创建探测技能目录：(.+)$/,
    key: "无法创建探测技能目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法写入探测技能：(.+)$/,
    key: "无法写入探测技能：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法创建探测配置目录：(.+)$/,
    key: "无法创建探测配置目录：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法复制探测配置 (.+?)：(.+)$/,
    key: "无法复制探测配置 {name}：{error}",
    params: ["name", "error"],
  },
  {
    pattern: /^无法恢复随包技能：(.+)$/,
    key: "无法恢复随包技能：{error}",
    params: ["error"],
  },
  { pattern: /^无法创建目录：(.+)$/, key: "无法创建目录：{error}", params: ["error"] },
  { pattern: /^无法读取目录：(.+)$/, key: "无法读取目录：{error}", params: ["error"] },
  {
    pattern: /^无法复制文件 (.+?)：(.+)$/,
    key: "无法复制文件 {path}：{error}",
    params: ["path", "error"],
  },
  {
    pattern: /^无法准备探测配置：(.+)$/,
    key: "无法准备探测配置：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法写入探测工作区技能：(.+)$/,
    key: "无法写入探测工作区技能：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法启动探测引擎：(.+)$/,
    key: "无法启动探测引擎：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法启动探测代理：(.+)$/,
    key: "无法启动探测代理：{error}",
    params: ["error"],
  },
  { pattern: /^资产路径不合法：(.+)$/, key: "资产路径不合法：{path}", params: ["path"] },
  {
    pattern: /^资产路径包含不允许的部分：(.+)$/,
    key: "资产路径包含不允许的部分：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产路径必须位于 \.siduo 内：(.+)$/,
    key: "资产路径必须位于 .siduo 内：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产路径不在受支持范围：(.+)$/,
    key: "资产路径不在受支持范围：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产文件数量超过上限 (\d+)$/,
    key: "资产文件数量超过上限 {max}",
    params: ["max"],
  },
  {
    pattern: /^资产文件必须是普通文件：(.+)$/,
    key: "资产文件必须是普通文件：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产文件超过 2 MiB：(.+)$/,
    key: "资产文件超过 2 MiB：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产文件逃出 \.siduo 目录：(.+)$/,
    key: "资产文件逃出 .siduo 目录：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产目录不能是符号链接：(.+)$/,
    key: "资产目录不能是符号链接：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产目录逃出 \.siduo 目录：(.+)$/,
    key: "资产目录逃出 .siduo 目录：{path}",
    params: ["path"],
  },
  {
    pattern: /^资产目录内不允许符号链接：(.+)$/,
    key: "资产目录内不允许符号链接：{path}",
    params: ["path"],
  },
  { pattern: /^资产路径重复：(.+)$/, key: "资产路径重复：{path}", params: ["path"] },
  {
    pattern: /^团队资产包不是合法 JSON：(.+)$/,
    key: "团队资产包不是合法 JSON：{error}",
    params: ["error"],
  },
  {
    pattern: /^不支持的团队资产包版本：(.+)$/,
    key: "不支持的团队资产包版本：{version}",
    params: ["version"],
  },
  {
    pattern: /^资产校验和不匹配：(.+)$/,
    key: "资产校验和不匹配：{path}",
    params: ["path"],
  },
  {
    pattern: /^MCP 条目字段不合法：(.+)$/,
    key: "MCP 条目字段不合法：{id}",
    params: ["id"],
  },
  {
    pattern: /^资产路径包含符号链接或 junction：(.+)$/,
    key: "资产路径包含符号链接或 junction：{path}",
    params: ["path"],
  },
  { pattern: /^无法备份资产：(.+)$/, key: "无法备份资产：{error}", params: ["error"] },
  { pattern: /^无效的地址：(.+)$/, key: "无效的地址：{error}", params: ["error"] },
  {
    pattern: /^无法解析主机名：(.+)$/,
    key: "无法解析主机名：{error}",
    params: ["error"],
  },
  {
    pattern: /^无法创建请求：(.+)$/,
    key: "无法创建请求：{error}",
    params: ["error"],
  },
  {
    pattern: /^重定向地址无效：(.+)$/,
    key: "重定向地址无效：{error}",
    params: ["error"],
  },
  {
    pattern: /^下载失败：HTTP (\d+)$/,
    key: "下载失败：HTTP {status}",
    params: ["status"],
  },
  { pattern: /^下载失败：(.+)$/, key: "下载失败：{error}", params: ["error"] },
  { pattern: /^读取失败：(.+)$/, key: "读取失败：{error}", params: ["error"] },
];

const SKILL_ERROR_KEYS = new Set([
  "工作区不是文件夹",
  "无法定位用户目录",
  "当前后端没有原生技能目录",
  "技能内容不能为空",
  "技能内容超过 1 MB",
  "技能名称无法生成目录名",
  "技能名称生成的目录名过长",
  "技能名称是 Windows 保留名",
  "技能文件超过 1 MB",
  "写入后无法读取技能",
  "技能目录是符号链接或 junction",
  "同名技能已存在",
  "技能附属文件路径不能为空",
  "技能附属文件路径不能包含控制字符",
  "技能附属文件路径过长",
  "技能附属文件路径不能覆盖 SKILL.md",
  "技能附属文件逃出了技能目录",
  "技能附属文件总大小超过上限",
  "技能路径不在允许的技能目录内",
  "技能路径不是文件夹",
  "技能目录缺少 SKILL.md",
  "技能目录不存在",
  SKILL_ERROR_TEXT.sharedContentEmpty,
  SKILL_ERROR_TEXT.sharedContentTooLarge,
  SKILL_ERROR_TEXT.sharedFileTooLarge,
  SKILL_ERROR_TEXT.sharedNameTaken,
  SKILL_ERROR_TEXT.canonicalDirLinkRefused,
  SKILL_ERROR_TEXT.canonicalFileNotUtf8,
  "技能名称包含不允许的字符或连续空格",
  "不支持的技能导出格式版本",
  "只支持导入技能类型的 JSON",
  "技能名称不能为空",
  "技能描述不能为空",
  "技能名称不能包含控制字符",
  "技能描述不能包含控制字符",
  "技能名称过长",
  "技能描述过长",
  "技能名称不能包含换行",
  "技能描述不能包含换行",
  "投影绑定的 hostId 或 backendId 不合法",
  "投影绑定的 workspaceId 不能为空",
  "投影绑定的 workspaceId 过长或包含控制字符",
  "投影方式只能是 copy 或 junction",
  "投影绑定状态只能是 on 或 off",
  "远端 host 只能使用复制投影，不能使用链接",
  "技能名称不合法",
  "技能内容包含秘密或秘密引用，不能复制到远端",
  "技能投影 manifest 过大",
  "规范技能不存在",
  "规范技能目录包含链接或 junction，拒绝投影",
  "规范技能路径包含链接，拒绝投影",
  "规范技能目录逃出了工作区",
  "规范技能目录包含非 UTF-8 文件名",
  "规范技能目录包含不合法的文件名",
  "技能目录总大小超过上限",
  "工作区未受信任，不能投影技能",
  "投影绑定已关闭该目标",
  "目标路径位于符号链接或 junction 内",
  "无法读取目标目录",
  "目标链接指向已变化或不是司舵管理的链接",
  "目标位置已有同名文件夹，保持原样",
  "目标路径是符号链接",
  "目标文件超过 512 KiB 上限",
  "用户修改过该副本或该文件不是司舵写入的",
  "无法读取目标文件",
  "技能投影目标位于符号链接或 junction 内，拒绝写入",
  "技能投影目标逃出了工作区，拒绝写入",
  "尚未确定活动工作区，拒绝访问技能目录",
  "技能目录不在当前活动工作区内",
  "技能目录不是文件夹",
  "目录缺少 SKILL.md",
  "技能附属文件过大",
  "探测技能名称不能为空",
  "探测技能名称过长或包含控制字符",
  "探测技能描述过长或包含控制字符",
  "探测技能内容不能为空",
  "探测技能内容超过 1 MB",
  "探测状态不可用",
  "同时最多运行两个技能探测",
  "探测引擎启动超时",
  "资产路径为空或过长",
  "资产路径不是 UTF-8",
  "资产文件不是 UTF-8",
  "无法计算资产相对路径",
  "资产目录层级过深",
  "团队资产包超过 16 MiB 上限",
  SKILL_ERROR_TEXT.teamAssetChanged,
  ".siduo 目录不能是符号链接或 junction",
  ".siduo 不是目录",
  ".siduo 目录逃出工作区",
  "资产路径必须位于 .siduo 内",
  "资产路径逃出工作区",
  "只支持 http/https 地址",
  "地址缺少主机名",
  "地址不能包含用户名或密码",
  "不允许从本机或内网地址导入",
  "无法解析主机名",
  "重定向缺少地址",
  "远程文件超过 1 MB",
  "远程文件不是 UTF-8 文本",
  "重定向次数过多",
]);

function localizeSkillError(message: string): string {
  for (const template of SKILL_ERROR_TEMPLATES) {
    const match = template.pattern.exec(message);
    if (match) {
      const params: Record<string, string> = {};
      for (const [index, name] of (template.params ?? []).entries()) {
        params[name] = match[index + 1];
      }
      return translate(template.key, params);
    }
  }
  if (SKILL_ERROR_KEYS.has(message)) return translate(message);
  return message;
}

const MCP_ERROR_TEMPLATES: Array<{
  pattern: RegExp;
  key: string;
  param: string;
}> = [
  {
    pattern: /^同一 host 下 MCP 服务器名称必须唯一：(.+)$/,
    key: "同一 host 下 MCP 服务器名称必须唯一：{name}",
    param: "name",
  },
  {
    pattern: /^同一 host 下 MCP 服务器名称已存在或重复：(.+)$/,
    key: "同一 host 下 MCP 服务器名称已存在或重复：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 服务器不存在：(.+)$/,
    key: "MCP 服务器不存在：{target}",
    param: "target",
  },
  {
    pattern: /^MCP 服务器 id 已存在：(.+)$/,
    key: "MCP 服务器 id 已存在：{id}",
    param: "id",
  },
  {
    pattern: /^未授权的 MCP 条目：(.+)$/,
    key: "未授权的 MCP 条目：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 条目未授权或授权目标已变化：(.+)$/,
    key: "MCP 条目未授权或授权目标已变化：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 请求目标与已确认条目不一致：(.+)$/,
    key: "MCP 请求目标与已确认条目不一致：{name}",
    param: "name",
  },
  {
    pattern: /^缺少 MCP 凭据：(.+)$/,
    key: "缺少 MCP 凭据：{name}",
    param: "name",
  },
  {
    pattern: /^MCP OAuth 尚未授权：(.+)$/,
    key: "MCP OAuth 尚未授权：{name}",
    param: "name",
  },
  {
    pattern: /^远端 host 未确认凭据投递：(.+)$/,
    key: "远端 host 未确认凭据投递：{name}",
    param: "name",
  },
  {
    pattern: /^MCP 条目名称重复，拒绝注入：(.+)$/,
    key: "MCP 条目名称重复，拒绝注入：{name}",
    param: "name",
  },
];

const MCP_ERROR_KEYS = new Set([
  "MCP 服务器 id 不合法",
  "MCP host id 不合法",
  "siduo 为保留的 MCP 标识，仅内置条目可用",
  "MCP 服务器名称不能为空且不超过 200 个字符",
  "MCP 服务器名称包含控制字符",
  "MCP 服务器状态值不合法",
  "MCP 服务器来源值不合法",
  "MCP 工作目录不合法",
  "stdio MCP 必须填写命令",
  "MCP 命令包含控制字符",
  "MCP 参数数量或长度超限",
  "HTTP MCP 地址必须以 http:// 或 https:// 开头",
  "HTTP MCP 地址不是有效的 URL",
  "HTTP MCP 地址缺少主机",
  "HTTP MCP 地址不能包含用户名或密码",
  "非本机 HTTP MCP 地址必须使用 HTTPS",
  "MCP transport 只能是 stdio 或 http",
  "MCP 环境变量或 header 名称不合法",
  "MCP 环境变量名称重复",
  "MCP header 名称重复",
  "工作区覆盖缺少 workspaceId",
  "内置 MCP 条目不可修改",
  "内置 MCP 条目不可删除",
  "MCP 授权标识不合法",
  "MCP 服务器不存在",
  "mcpServers 必须是数组",
  "MCP 条目缺少 name",
  "只有 HTTP MCP 服务器支持 OAuth",
  "OAuth 客户端 ID 不合法",
  "MCP OAuth 目标标识不合法",
  "OAuth 授权目标已变化，需要重新授权",
  "授权服务器不支持动态客户端注册",
  "导入模式只能是 copy 或 move",
  "导入前需要逐条确认",
  "导入候选存在重复条目",
  "来源配置已变化，请重新扫描后再导入",
  "未受信任的工作区配置不能导入",
  "MCP 凭据目标标识不合法",
  "MCP 凭据字段不合法",
  "MCP 凭据目标不合法",
  "MCP OAuth 凭据目标不合法",
]);

/** Translates the Rust MCP command errors the UI surfaces via `t()`. */
function localizeMcpError(message: string): string {
  for (const template of MCP_ERROR_TEMPLATES) {
    const match = template.pattern.exec(message);
    if (match) {
      return translate(template.key, { [template.param]: match[1] });
    }
  }
  if (MCP_ERROR_KEYS.has(message)) {
    return translate(message);
  }
  return message;
}

export function errorMessage(error: unknown): string {
  const message = withCloseReason(
    error instanceof Error ? error.message : String(error),
    error,
  );
  const localized = localizeMcpError(message);
  const data = errorData(error);
  // The engine forwards provider errors verbatim in English; show Chinese
  // hints for the recognizable cases instead of stacking the raw JSON reason.
  if (isCreditsExhausted(data, message)) {
    return translate("模型服务额度不足，请确认服务商账户余额后重新发送。");
  }
  if (isAuthRequired(message)) {
    return translate("需要登录模型服务商，请检查设置中的 API Key 与账户状态后重试。");
  }
  if (/rate limit|too many requests/i.test(message)) {
    return translate("模型服务请求过于频繁（被限流），请稍后重试。");
  }
  if (/maximum context|context length|context window|too many tokens/i.test(message)) {
    return translate("输入超出模型上下文上限，请压缩上下文或减少附件后重试。");
  }
  if (/network error|connection (refused|reset)|ECONNREFUSED|timed out/i.test(message)) {
    return translate("网络连接异常，请检查网络后重试。");
  }
  if (isTurnFailed(data)) {
    return localized.trim() || translate("本轮处理失败，请稍后重试。");
  }
  if (data === undefined || data === null || data === "") {
    return localized;
  }
  const detail = typeof data === "string" ? data : JSON.stringify(data);
  return `${localized}: ${detail}`;
}
