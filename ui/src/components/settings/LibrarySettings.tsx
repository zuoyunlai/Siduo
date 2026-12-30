import { useEffect, useState } from "react";
import { useT } from "../../i18n";
import { logError } from "../../log";
import { errorText as errorMessage } from "../../errors";
import { LibraryProjection } from "./LibraryProjection";
import { cachedNativeSkillTargets } from "../../nativeSkills";
import {
  listLibrarySkills,
  planLibrarySkill,
  type LibraryPlanAction,
  type LibraryPlanEntry,
  type LibraryUpdatePlan,
} from "../../library";

interface MatrixRow {
  backend: string;
  nativeSwitch: boolean;
  status: string;
  detail?: string;
}

function targetFact(target: string) {
  return cachedNativeSkillTargets().find(
    (item) => (item.projectionDir ?? item.projectDir) === target,
  );
}

function targetBackend(target: string, t: (text: string) => string): string {
  const fact = targetFact(target);
  if (fact) return t(fact.displayName);
  if (target === ".claude/skills") return t("Claude Code");
  if (target === ".agents/skills") return t("goose（共享目录）");
  return t("不支持（未核实目录）");
}

function nativeSwitchFor(target: string): boolean {
  const fact = targetFact(target);
  if (fact) return fact.nativeSwitch;
  return target === ".claude/skills";
}

function entryStatus(entry: LibraryPlanEntry, t: (text: string) => string): string {
  switch (entry.action) {
    case "no-change":
      return t("无需更改");
    case "will-update":
      return t("将更新");
    case "will-link":
      return t("将链接");
    default:
      return entry.reason?.includes("用户修改过") || entry.reason?.includes("已有同名")
        ? t("Left alone（冲突/保持原样）")
        : t("Left alone");
  }
}

function rowsForPlan(plan: LibraryUpdatePlan, t: (text: string) => string): MatrixRow[] {
  const groups = new Map<string, LibraryPlanEntry[]>();
  for (const entry of plan.entries) {
    const list = groups.get(entry.target) ?? [];
    list.push(entry);
    groups.set(entry.target, list);
  }
  return [...groups.entries()].map(([target, entries]) => {
    const actions = entries.map((entry) => entry.action);
    const action: LibraryPlanAction = actions.includes("will-update")
      ? "will-update"
      : actions.includes("will-link")
        ? "will-link"
        : actions.every((item) => item === "no-change")
          ? "no-change"
          : "left-alone";
    const reason = entries.find((entry) => entry.action === "left-alone")?.reason;
    const files = entries.map((entry) => entry.relativeFile).join("、");
    return {
      backend: targetBackend(target, t),
      nativeSwitch: nativeSwitchFor(target),
      status: entryStatus(
        { target, relativeFile: files, action, ...(reason ? { reason } : {}) },
        t,
      ),
      detail: reason ?? (entries.length > 1 ? files : undefined),
    };
  });
}

/**
 * Shared Library settings (P2 T034): skill matrix across projection targets
 * and backends (conflict / Left alone / unsupported honestly labelled), native
 * switch priority notes, plus the plan review / apply / junction panel.
 */
export function LibrarySettings({ workspace }: { workspace: string }) {
  const t = useT();
  const [matrix, setMatrix] = useState<Array<{ skill: string; plan: LibraryUpdatePlan }>>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const target = workspace.trim();
    if (!target) {
      setMatrix([]);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        const listed = await listLibrarySkills(target);
        const skills = Array.isArray(listed) ? listed : [];
        const plans = [];
        const failures: string[] = [];
        for (const skill of skills) {
          try {
            plans.push({ skill, plan: await planLibrarySkill(target, skill, false) });
          } catch (planError) {
            failures.push(`${skill}: ${errorMessage(planError)}`);
          }
        }
        if (!cancelled) {
          setMatrix(plans);
          setError(
            failures.length > 0
              ? t("部分技能计划生成失败：{failures}", {
                  failures: failures.join("；"),
                })
              : null,
          );
        }
      } catch (loadError) {
        logError("library-matrix", loadError);
        if (!cancelled) setError(errorMessage(loadError));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [workspace]);

  return (
    <div className="space-y-4">
      <section className="space-y-2 rounded-md border border-border p-3">
        <h3 className="text-sm font-medium">{t("技能投影矩阵")}</h3>
        <p className="text-[11px] text-muted-foreground">
          {t("有原生技能开关的后端优先使用原生开关；没有原生开关的后端按已核实的投影目录生效，未核实目录如实标注为不支持。")}
        </p>
        {error ? (
          <p role="alert" className="text-xs text-destructive">
            {error}
          </p>
        ) : null}
        {matrix.length === 0 ? (
          <p className="text-xs text-muted-foreground">{t("暂无规范技能可显示矩阵")}</p>
        ) : (
          <table className="w-full text-left text-xs">
            <thead className="text-muted-foreground">
              <tr>
                <th className="py-1">{t("来源技能")}</th>
                <th>{t("后端")}</th>
                <th>{t("原生开关")}</th>
                <th>{t("状态")}</th>
              </tr>
            </thead>
            <tbody>
              {matrix.flatMap(({ skill, plan }) => {
                const rows = rowsForPlan(plan, t);
                rows.push({
                  backend: t("其他后端（未核实目录）"),
                  nativeSwitch: false,
                  status: t("不支持"),
                });
                return rows.map((row, index) => (
                  <tr key={`${skill}:${index}`} className="border-t border-border">
                    <td className="py-1 font-mono">{index === 0 ? skill : ""}</td>
                    <td>{row.backend}</td>
                    <td>
                      {row.nativeSwitch
                        ? t("原生开关优先")
                        : row.status === t("不支持")
                          ? t("无原生开关")
                          : t("无原生开关，按目录生效")}
                    </td>
                    <td>
                      {row.status}
                      {row.detail ? (
                        <span className="block text-[11px] text-muted-foreground">
                          {row.detail}
                        </span>
                      ) : null}
                    </td>
                  </tr>
                ));
              })}
            </tbody>
          </table>
        )}
      </section>
      <LibraryProjection workspace={workspace} />
    </div>
  );
}
