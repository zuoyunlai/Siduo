import { storedBootstrap } from "./bootstrap";
import { translate } from "./i18n";

/**
 * True when the page is a browser client paired with `siduo-serve` (a stored
 * bootstrap exists). Tests without a paired session keep the desktop defaults.
 */
export function browserHost(): boolean {
  try {
    return storedBootstrap() !== null;
  } catch {
    return false;
  }
}

/**
 * Reloads the page after a backend switch while keeping the browser paired
 * session's current workspace, so the user returns to the same workspace and
 * (via the last-session record) the same conversation.
 */
export function reloadPreservingWorkspace(workspace: string | null | undefined): void {
  try {
    const boot = storedBootstrap();
    if (boot && workspace) {
      sessionStorage.setItem(
        "siduo.bootstrap",
        JSON.stringify({ ...boot, cwd: workspace }),
      );
    }
  } catch {
    // Storage may be unavailable; a plain reload still works.
  }
  window.location.reload();
}

function serverOrigin(): string {
  const boot = storedBootstrap();
  if (!boot) {
    throw new Error(translate("未找到服务器连接信息，请重新打开访问链接"));
  }
  try {
    return new URL(boot.acpUrl.replace(/^ws/, "http")).origin;
  } catch {
    throw new Error(translate("未找到服务器连接信息，请重新打开访问链接"));
  }
}

/** Authenticated JSON request against the same origin that hosts the ACP WS. */
export async function serverRequest<T>(
  path: string,
  init: { method?: string; body?: unknown } = {},
): Promise<T> {
  const boot = storedBootstrap();
  const origin = serverOrigin();
  const hasBody = init.body !== undefined;
  const response = await fetch(`${origin}${path}`, {
    method: init.method ?? (hasBody ? "POST" : "GET"),
    headers: {
      Authorization: `Bearer ${boot?.token ?? ""}`,
      ...(hasBody ? { "Content-Type": "application/json" } : {}),
    },
    ...(hasBody ? { body: JSON.stringify(init.body) } : {}),
  });
  const payload: unknown = await response.json().catch(() => null);
  if (!response.ok) {
    if (response.status === 401) {
      throw new Error(
        translate("访问令牌已失效，请重新打开服务器启动时打印的访问链接"),
      );
    }
    const message =
      payload &&
      typeof payload === "object" &&
      typeof (payload as { error?: unknown }).error === "string"
        ? (payload as { error: string }).error
        : `HTTP ${response.status}`;
    throw new Error(message);
  }
  return payload as T;
}
