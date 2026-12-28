import { useEffect, useState } from "react";
import { useAppStore } from "./state/store";
import {
  nativeSkillScope,
  type NativeSkillProviderState,
  type NativeSkillScope,
} from "./nativeSkills";

/**
 * Resolves whether the active runtime backend has a host-owned native skill
 * directory. Keyed by workspace and the runtime identity so a backend switch
 * or reconnect drops a previous backend's answer.
 */
export function useNativeSkillScope(
  workspace: string | null | undefined,
): NativeSkillProviderState {
  const backendStatus = useAppStore((state) => state.backendStatus);
  const key = [
    workspace ?? "",
    backendStatus?.activeId ?? "",
    backendStatus?.generation ?? 0,
    backendStatus?.incarnation ?? 0,
  ].join("\u0000");
  const [state, setState] = useState<{
    key: string;
    scope: NativeSkillScope | null;
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    if (!workspace) {
      setState({ key, scope: null });
      return;
    }
    void nativeSkillScope(workspace).then((scope) => {
      if (!cancelled) setState({ key, scope });
    });
    return () => {
      cancelled = true;
    };
  }, [key, workspace]);

  if (state?.key === key) return { loading: false, scope: state.scope };
  return { loading: true, scope: null };
}
