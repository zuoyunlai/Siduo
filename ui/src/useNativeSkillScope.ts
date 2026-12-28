import { useEffect, useState } from "react";
import { useAppStore } from "./state/store";
import {
  cachedNativeSkillTargets,
  loadNativeSkillTargets,
  nativeSkillScope,
  type NativeSkillProviderState,
  type NativeSkillScope,
  type NativeSkillTarget,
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
    targets: NativeSkillTarget[];
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    if (!workspace) {
      setState({ key, scope: null, targets: [...cachedNativeSkillTargets()] });
      return;
    }
    void Promise.all([nativeSkillScope(workspace), loadNativeSkillTargets()]).then(
      ([scope, targets]) => {
        if (!cancelled) setState({ key, scope, targets });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [key, workspace]);

  if (state?.key === key) {
    return { loading: false, scope: state.scope, targets: state.targets };
  }
  return {
    loading: true,
    scope: null,
    targets: [...cachedNativeSkillTargets()],
  };
}
