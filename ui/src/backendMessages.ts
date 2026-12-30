export type BackendMessageTranslator = (
  text: string,
  params?: Record<string, string | number>,
) => string;

type Matcher = {
  pattern: RegExp;
  key: string;
  params?: (match: RegExpExecArray) => Record<string, string | number>;
};

const exact = (text: string): Matcher => ({
  pattern: new RegExp(`^${escapeRegExp(text)}(?=$|；)`),
  key: text,
});

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

const EXACT_MESSAGES: string[] = [
  "后端名称不能为空",
  "后端名称包含控制字符",
  "stdio 后端的命令不能为空",
  "stdio 后端的命令包含控制字符",
  "stdio 后端的工作目录包含控制字符",
  "WebSocket URL 不能包含用户名或密码",
  "WebSocket URL 不能包含片段（#）",
  "WebSocket URL 缺少主机名",
  "WebSocket URL 不能在查询参数里携带 token；token 应保存在凭据里，这里只填引用名",
  "明文 ws:// 只允许本机回环地址；远程后端请使用 wss://",
  "WebSocket URL 无法解析",
  "SSH 后端的主机不能为空",
  "SSH 后端的用户名不能为空",
  "SSH 后端的端口必须在 1–65535 之间",
  "SSH 后端的远程命令不能为空",
  "SSH 后端的私钥路径包含控制字符",
  "SSH 后端的私钥路径不能以 - 开头",
  "SSH 后端的私钥路径不存在，或不是普通文件",
  "SSH 后端的用户名只允许字母、数字、点、下划线和连字符",
  "SSH 后端的主机名只能填写 DNS 名或 IPv4/IPv6 字面量",
  "SSH 后端的远程工作目录必须是 POSIX 绝对路径",
  "SSH 后端的远程工作目录不能是文件系统根目录",
  "后端配置超过 64 KiB 上限",
  "外部后端在握手前关闭了连接",
  "外部后端输出过多",
  "外部后端未提供标准输入输出管道",
  "无法解析握手响应",
  "未知错误",
  "无法启动握手进程",
  "未选择工作区",
  "工作区不是目录",
  "SSH 远程工作目录必须是 POSIX 绝对路径",
  "SSH 远程工作目录包含控制字符",
  "SSH 终端工作目录必须位于远程工作区之内",
  "此操作在远程工作区模式下不可用",
  "此操作只在远程工作区模式下可用",
  "远程文件访问只能使用当前已连接的后端配置",
  "远程文件访问仅支持 SSH 后端配置",
  "remote_connect 仅支持 SSH 后端配置",
  "远程目标不是文件",
  "远程路径在打开前发生变化，已拒绝读取",
  "远程目录在打开前发生变化，已拒绝列出",
  "远程文件会话已断开，请重新连接",
  "远程文件通道状态不可用",
  "远程文件通道不可用",
  "SSH 后端配置缺少传输信息",
  "terminal_start_ssh 仅支持 SSH 后端配置",
  "后端配置已变更，请重新确认信任",
  "终端数量已达上限",
  "终端未启动",
  "单次终端输入超过 64 KB",
  "SSH 终端不支持直接输入",
  "SSH 终端不支持调整尺寸",
  "无法创建终端输入管道",
  "无法创建终端输出管道",
  "无法创建终端错误输出管道",
  "无法初始化终端属性",
  "无法绑定终端属性",
  "终端状态不可用",
  "仅 SSH 终端支持输出线程",
  "无法复制终端输入句柄",
  "无法写入终端",
  "终端未接受输入",
  "SSH 终端缺少后端配置引用",
  "终端缓冲不可用",
  "未找到 OpenSSH 客户端：PATH 中没有 ssh.exe，请安装 Windows OpenSSH 客户端后重试",
  "测试连接超时（5 秒）",
  "测试已取消",
  "测试连接暂不支持该传输（WebSocket 凭据接入后启用）",
  "测试连接暂不支持该传输（SSH 在 remote-workspace 规格中启用）",
  "终端托管后端不使用 ACP 测试连接，请在原始终端中确认 CLI 可用",
  "goose（内置）无需测试连接",
  "终端托管后端的命令不能为空",
  "终端托管后端的命令包含控制字符",
  "终端托管后端的工作目录包含控制字符",
  "后端正在切换或重启，请稍候",
  "应用正在退出",
  "WebSocket 后端缺少凭据：请先在设置中保存 token",
  "外部后端已退出",
  "SSH 后端已退出",
  "后端配置尚未确认信任，或命令/目标已变更，请先重新确认后再使用",
  "后端配置的信任指纹与当前命令/目标不一致，请重新确认",
  "找不到 SSH 后端配置",
].sort((left, right) => right.length - left.length);

const PATTERN_MESSAGES: Matcher[] = [
  {
    pattern: /^后端 id 只能使用小写字母、数字、点、下划线和连字符，以字母或数字开头，不超过 (\d+) 个字符(?=$|；)/,
    key: "后端 id 只能使用小写字母、数字、点、下划线和连字符，以字母或数字开头，不超过 {count} 个字符",
    params: (match) => ({ count: match[1] }),
  },
  {
    pattern: /^「(.+?)」是 goose（内置）的保留 id，不能用作自定义后端(?=$|；)/,
    key: "「{id}」是 goose（内置）的保留 id，不能用作自定义后端",
    params: (match) => ({ id: match[1] }),
  },
  {
    pattern: /^后端名称不能超过 (\d+) 个字符(?=$|；)/,
    key: "后端名称不能超过 {count} 个字符",
    params: (match) => ({ count: match[1] }),
  },
  {
    pattern: /^stdio 后端的第 (\d+) 个参数包含控制字符(?=$|；)/,
    key: "stdio 后端的第 {index} 个参数包含控制字符",
    params: (match) => ({ index: match[1] }),
  },
  {
    pattern: /^环境变量名 (.+?) 不合法：不能为空，也不能包含 = 或 NUL(?=$|；)/,
    key: "环境变量名 {name} 不合法：不能为空，也不能包含 = 或 NUL",
    params: (match) => ({ name: match[1] }),
  },
  {
    pattern: /^WebSocket 后端只支持 ws:\/\/ 或 wss:\/\/，当前是 (.+?):\/\/(?=$|；)/,
    key: "WebSocket 后端只支持 ws:// 或 wss://，当前是 {scheme}://",
    params: (match) => ({ scheme: match[1] }),
  },
  {
    pattern: /^token 引用不是合法的凭据名：只允许字母、数字和 \. _ - :，长度 1–(\d+)；这里只能填引用名，不能填 token 明文(?=$|；)/,
    key: "token 引用不是合法的凭据名：只允许字母、数字和 . _ - :，长度 1–{max}；这里只能填引用名，不能填 token 明文",
    params: (match) => ({ max: match[1] }),
  },
  {
    pattern: /^SSH 后端的(.+?)包含控制字符(?=$|；)/,
    key: "SSH 后端的{label}包含控制字符",
    params: (match) => ({ label: match[1] }),
  },
  {
    pattern: /^SSH 后端的(.+?)不能以 - 开头(?=$|；)/,
    key: "SSH 后端的{label}不能以 - 开头",
    params: (match) => ({ label: match[1] }),
  },
  {
    pattern: /^「(.+?)」是 goose（内置），不能删除(?=$|；)/,
    key: "「{id}」是 goose（内置），不能删除",
    params: (match) => ({ id: match[1] }),
  },
  {
    pattern: /^不存在的后端配置 id：(.+?)(?=$|；)/,
    key: "不存在的后端配置 id：{id}",
    params: (match) => ({ id: match[1] }),
  },
  {
    pattern: /^无法读取后端配置：(.+?)(?=$|；)/,
    key: "无法读取后端配置：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法序列化后端配置：(.+?)(?=$|；)/,
    key: "无法序列化后端配置：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法创建数据目录：(.+?)(?=$|；)/,
    key: "无法创建数据目录：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法写入后端配置：(.+?)(?=$|；)/,
    key: "无法写入后端配置：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法连接 WebSocket 后端：(.+?)(?=$|；)/,
    key: "无法连接 WebSocket 后端：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^SSH 后端启动失败：(.+?)(?=$|；)/,
    key: "SSH 后端启动失败：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^SSH 后端已退出：(.+?)(?=$|；)/,
    key: "SSH 后端已退出：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^终端托管后端的第 (\d+) 个参数包含控制字符(?=$|；)/,
    key: "终端托管后端的第 {index} 个参数包含控制字符",
    params: (match) => ({ index: match[1] }),
  },
  {
    pattern: /^外部后端启动失败：(.+?)(?=$|；)/,
    key: "外部后端启动失败：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法定位工作区：(.+?)(?=$|；)/,
    key: "无法定位工作区：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法创建终端会话（HRESULT (-?\d+)）(?=$|；)/,
    key: "无法创建终端会话（HRESULT {result}）",
    params: (match) => ({ result: match[1] }),
  },
  {
    pattern: /^无法启动终端进程（错误 (\d+)）(?=$|；)/,
    key: "无法启动终端进程（错误 {error}）",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法复制终端进程句柄：(.+?)(?=$|；)/,
    key: "无法复制终端进程句柄：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法启动终端读取线程：(.+?)(?=$|；)/,
    key: "无法启动终端读取线程：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法启动终端输出线程：(.+?)(?=$|；)/,
    key: "无法启动终端输出线程：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法启动 SSH 输出线程：(.+?)(?=$|；)/,
    key: "无法启动 SSH 输出线程：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法启动 SSH 刷新线程：(.+?)(?=$|；)/,
    key: "无法启动 SSH 刷新线程：{error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^无法调整终端尺寸（HRESULT (-?\d+)）(?=$|；)/,
    key: "无法调整终端尺寸（HRESULT {result}）",
    params: (match) => ({ result: match[1] }),
  },
  {
    pattern: /^远程文件超过 (\d+) KB(?=$|；)/,
    key: "远程文件超过 {kb} KB",
    params: (match) => ({ kb: match[1] }),
  },
  {
    pattern: /^SFTP 请求包过大（(\d+) 字节），已拒绝发送(?=$|；)/,
    key: "SFTP 请求包过大（{bytes} 字节），已拒绝发送",
    params: (match) => ({ bytes: match[1] }),
  },
  {
    pattern: /^远程文件不是 UTF-8 文本: (.+?)(?=$|；)/,
    key: "远程文件不是 UTF-8 文本: {error}",
    params: (match) => ({ error: match[1] }),
  },
  {
    pattern: /^功能开关未开启：(.+?)(?=$|；)/,
    key: "功能开关未开启：{id}",
    params: (match) => ({ id: match[1] }),
  },
];

const MATCHERS: Matcher[] = [
  ...EXACT_MESSAGES.map(exact),
  ...PATTERN_MESSAGES,
];

function matchAtStart(text: string): { matcher: Matcher; length: number; params?: Record<string, string | number> } | null {
  for (const matcher of MATCHERS) {
    const match = matcher.pattern.exec(text);
    if (match) {
      return {
        matcher,
        length: match[0].length,
        params: matcher.params ? matcher.params(match) : undefined,
      };
    }
  }
  return null;
}

/**
 * Localizes the Chinese sentences the Rust backend returns verbatim (profile
 * validation, operations and terminal errors). Unknown text — process output,
 * OS errors — is returned unchanged so diagnosis is never lost.
 */
export function localizeBackendMessage(
  message: string,
  t: BackendMessageTranslator,
): string {
  if (!message) return message;
  const parts: string[] = [];
  let rest = message;
  let matched = false;
  while (rest.length > 0) {
    const hit = matchAtStart(rest);
    if (hit) {
      matched = true;
      const params =
        hit.params && typeof hit.params.label === "string"
          ? { ...hit.params, label: t(hit.params.label) }
          : hit.params;
      const localized = t(hit.matcher.key, params);
      parts.push(localized);
      rest = rest.slice(hit.length);
      if (rest.startsWith("；")) rest = rest.slice(1);
      continue;
    }
    const separator = rest.indexOf("；");
    if (separator === -1) {
      parts.push(rest);
      break;
    }
    parts.push(rest.slice(0, separator));
    rest = rest.slice(separator + 1);
  }
  if (!matched) return message;
  return parts.join(t("；"));
}
