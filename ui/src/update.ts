import { invoke, isTauri } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { translate } from "./i18n";
import { getUpdateChannel, type UpdateChannel } from "./preferences";

export interface ReleaseInfo {
  version: string;
  url: string;
  name: string;
  notes: string;
  publishedAt: string;
  installable?: boolean;
}

const RELEASE_API =
  "https://api.github.com/repos/zuoyunlai/Siduo/releases/latest";
const RELEASE_FALLBACK = "https://github.com/zuoyunlai/Siduo/releases/latest";
const NATIVE_UPDATE_TIMEOUT_MS = 10_000;

interface NativeUpdate {
  version: string;
  currentVersion: string;
  body: string;
}

export function normalizeVersion(value: string): string {
  return value.trim().replace(/^v/i, "");
}

function coreSegments(value: string): number[] {
  return normalizeVersion(value)
    .split("-")[0]
    .split(".")
    .map((part) => {
      const number = Number.parseInt(part, 10);
      return Number.isFinite(number) ? number : 0;
    });
}

export function compareVersions(left: string, right: string): number {
  const a = coreSegments(left);
  const b = coreSegments(right);
  const length = Math.max(a.length, b.length);
  for (let index = 0; index < length; index += 1) {
    const difference = (a[index] ?? 0) - (b[index] ?? 0);
    if (difference !== 0) return difference;
  }
  return 0;
}

export function isNewerVersion(latest: string, current: string): boolean {
  return compareVersions(latest, current) > 0;
}

/**
 * The native updater may hang, so the call races a timeout.
 *
 * Two things have to be cleaned up: the timer must not outlive the check (it
 * used to fire ten seconds after a successful answer), and a result that
 * arrives after the timeout already won has to be ignored explicitly instead
 * of surfacing as an unhandled rejection.
 */
async function checkNativeUpdate(
  channel: UpdateChannel,
): Promise<NativeUpdate | null> {
  const nativeUpdate = invoke<NativeUpdate | null>("check_update", { channel });
  // A late failure arrives after the timeout already rejected; it is marked
  // as handled here so it never reaches the caller as an unhandled rejection.
  nativeUpdate.catch(() => undefined);

  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      nativeUpdate,
      new Promise<never>((_, reject) => {
        timer = setTimeout(
          () => reject(new Error(translate("更新检查超时"))),
          NATIVE_UPDATE_TIMEOUT_MS,
        );
      }),
    ]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

export async function fetchLatestRelease(
  fetcher: typeof fetch = fetch,
  channel: UpdateChannel = getUpdateChannel(),
): Promise<ReleaseInfo> {
  if (isTauri()) {
    try {
      const update = await checkNativeUpdate(channel);
      const version = update?.version ?? (await getVersion().catch(() => "0.0.0"));
      return {
        version: normalizeVersion(version),
        url: RELEASE_FALLBACK,
        name: "",
        notes: update?.body ?? "",
        publishedAt: "",
        installable: Boolean(update),
      };
    } catch (error) {
      if (channel !== "stable") {
        throw error instanceof Error ? error : new Error(String(error));
      }
      // The stable channel may fall back to the public release feed.
    }
  }
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 8000);
  try {
    const response = await fetcher(RELEASE_API, {
      headers: { Accept: "application/vnd.github+json" },
      signal: controller.signal,
    });
    if (!response.ok) {
      throw new Error(
        translate("检查更新失败（HTTP {status}）", {
          status: response.status,
        }),
      );
    }

    const data = (await response.json()) as Record<string, unknown>;
    if (typeof data.tag_name !== "string" || !data.tag_name.trim()) {
      throw new Error(translate("无效的版本信息"));
    }

    return {
      version: normalizeVersion(data.tag_name),
      url:
        typeof data.html_url === "string" && data.html_url
          ? data.html_url
          : RELEASE_FALLBACK,
      name: typeof data.name === "string" ? data.name : "",
      notes: typeof data.body === "string" ? data.body : "",
      publishedAt:
        typeof data.published_at === "string" ? data.published_at : "",
      installable: false,
    };
  } finally {
    clearTimeout(timer);
  }
}

export async function installNativeUpdate(
  channel: UpdateChannel = getUpdateChannel(),
): Promise<void> {
  if (!isTauri()) {
    throw new Error(translate("仅桌面端支持自动安装更新"));
  }
  await invoke("install_update", { channel });
}
