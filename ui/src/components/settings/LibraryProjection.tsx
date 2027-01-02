import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../i18n";
import { logError } from "../../log";
import { errorText } from "../../errors";
import { useConfirmDelete } from "../../settings/useConfirmDelete";
import {
  applyLibraryPlan,
  deleteLibrarySkill,
  getLibrarySkill,
  listLibraryBindings,
  listLibrarySkills,
  planLibrarySkill,
  removeLibrarySkill,
  saveLibrarySkill,
  setLibraryBinding,
  type LibraryPlanAction,
  type LibraryProjectionBinding,
  type LibraryUpdatePlan,
} from "../../library";

import {
  cachedNativeSkillTargets,
  type NativeSkillTarget,
} from "../../nativeSkills";

interface BindingRow {
  backendId: string;
  label: string;
  target: string;
}

const DEFAULT_BINDING_ROWS: readonly BindingRow[] = [
  { backendId: "shared", label: "共享根（.agents/skills）", target: ".agents/skills" },
  { backendId: "claude-code", label: "Claude Code（.claude/skills）", target: ".claude/skills" },
];

function bindingRows(): readonly BindingRow[] {
  const targets = cachedNativeSkillTargets().filter(
    (target): target is NativeSkillTarget & {
      projectionDir: string;
      bindingId: string;
    } => target.projectable && Boolean(target.projectionDir) && Boolean(target.bindingId),
  );
  if (targets.length === 0) return DEFAULT_BINDING_ROWS;
  return targets.map((target) => ({
    backendId: target.bindingId,
    label:
      target.bindingId === "shared"
        ? `共享根（${target.projectionDir}）`
        : `${target.displayName}（${target.projectionDir}）`,
    target: target.projectionDir,
  }));
}

function targetBackendLabel(target: string, t: (text: string) => string): string {
  const row = bindingRows().find((entry) => entry.target === target);
  return row ? t(row.label) : target;
}

function actionLabel(action: LibraryPlanAction, t: (text: string) => string): string {
  switch (action) {
    case "will-update":
      return t("将更新");
    case "will-link":
      return t("将链接");
    case "left-alone":
      return t("保持原样");
    default:
      return t("无需更改");
  }
}

/**
 * Shared Library skill projection panel (P2 T034): list canonical skills under
 * `.siduo/library/skills`, preview a plan per target, apply the exact reviewed
 * digest, and remove only untouched Siduo-owned copies.
 */
export function LibraryProjection({ workspace }: { workspace: string }) {
  const t = useT();
  const { confirmDelete } = useConfirmDelete();
  const [path, setPath] = useState(workspace);
  const [junction, setJunction] = useState(false);
  const [skills, setSkills] = useState<string[]>([]);
  const [bindings, setBindings] = useState<LibraryProjectionBinding[]>([]);
  const [plan, setPlan] = useState<LibraryUpdatePlan | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [editor, setEditor] = useState<{
    originalName: string | null;
    name: string;
    description: string;
    content: string;
  } | null>(null);
  const [pending, setPending] = useState<Record<string, number>>({});
  const [autoProject, setAutoProject] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem("siduo.libraryAutoProject") === "1";
    } catch {
      return false;
    }
  });
  const junctionRef = useRef(junction);
  junctionRef.current = junction;
  const autoProjectRef = useRef(autoProject);
  autoProjectRef.current = autoProject;
  const autoRunningRef = useRef(false);

  useEffect(() => {
    setPath(workspace);
    setPlan(null);
    setEditor(null);
  }, [workspace]);

  const actionableCount = (entries: Array<{ action: string }>) =>
    entries.filter(
      (entry) => entry.action === "will-update" || entry.action === "will-link",
    ).length;

  async function computePending(nextSkills: string[], target: string) {
    const next: Record<string, number> = {};
    await Promise.all(
      nextSkills.map(async (skill) => {
        try {
          const plan = await planLibrarySkill(target, skill, junctionRef.current);
          const count = actionableCount(plan.entries);
          if (count > 0) next[skill] = count;
        } catch {
          // Unplannable skills are reported by the manual plan action.
        }
      }),
    );
    return next;
  }

  async function refreshPending(nextSkills: string[], target: string) {
    const next = await computePending(nextSkills, target);
    setPending(next);
    const pendingNames = Object.keys(next);
    if (
      !autoProjectRef.current ||
      pendingNames.length === 0 ||
      autoRunningRef.current
    ) {
      return;
    }
    autoRunningRef.current = true;
    try {
      let applied = 0;
      for (const skill of pendingNames) {
        try {
          const plan = await planLibrarySkill(
            target,
            skill,
            junctionRef.current,
          );
          if (actionableCount(plan.entries) === 0) continue;
          await applyLibraryPlan(target, skill, plan.digest, junctionRef.current);
          applied += 1;
        } catch (autoError) {
          logError("library-auto-project", autoError);
          setError(errorText(autoError));
        }
      }
      if (applied > 0) {
        setNotice(t("已自动投影 {count} 个技能", { count: applied }));
        setPending(await computePending(pendingNames, target));
      }
    } finally {
      autoRunningRef.current = false;
    }
  }

  async function applyAllPending() {
    const target = path.trim();
    if (!target) return;
    const pendingNames = Object.keys(pending);
    if (pendingNames.length === 0) return;
    setBusy("project-pending");
    setError(null);
    setNotice(null);
    try {
      let applied = 0;
      for (const skill of pendingNames) {
        const plan = await planLibrarySkill(target, skill, junction);
        if (actionableCount(plan.entries) === 0) continue;
        await applyLibraryPlan(target, skill, plan.digest, junction);
        applied += 1;
      }
      setNotice(t("已更新 {count} 个待投影技能", { count: applied }));
      await load();
    } catch (projectError) {
      logError("library-project-pending", projectError);
      setError(errorText(projectError));
    } finally {
      setBusy(null);
    }
  }

  const load = useCallback(async () => {
    const target = path.trim();
    if (!target) {
      setSkills([]);
      setBindings([]);
      setPending({});
      return;
    }
    try {
      const [nextSkills, nextBindings] = await Promise.all([
        listLibrarySkills(target),
        listLibraryBindings(target).catch(() => []),
      ]);
      setSkills(nextSkills);
      setBindings(nextBindings);
      setError(null);
      await refreshPending(nextSkills, target);
    } catch (loadError) {
      logError("library-load", loadError);
      setError(errorText(loadError));
    }
  }, [path]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!path.trim() || skills.length === 0) return;
    void refreshPending(skills, path.trim());
  }, [junction]);

  async function run(key: string, action: () => Promise<void>) {
    setBusy(key);
    setError(null);
    setNotice(null);
    try {
      await action();
    } catch (actionError) {
      logError("library-action", actionError);
      setError(errorText(actionError));
    } finally {
      setBusy(null);
    }
  }

  function openCreate() {
    setEditor({ originalName: null, name: "", description: "", content: "" });
    setError(null);
    setNotice(null);
  }

  async function openEdit(skill: string) {
    await run(`edit-skill:${skill}`, async () => {
      const detail = await getLibrarySkill(path.trim(), skill);
      setEditor({
        originalName: skill,
        name: detail.name || skill,
        description: detail.description,
        content: detail.content,
      });
    });
  }

  async function saveEditor() {
    if (!editor) return;
    setBusy("save-canonical");
    setError(null);
    setNotice(null);
    try {
      await saveLibrarySkill(path.trim(), {
        name: editor.name.trim(),
        description: editor.description,
        content: editor.content,
        create: editor.originalName === null,
      });
      setEditor(null);
      setNotice(t("已保存共享技能"));
      await load();
    } catch (saveError) {
      logError("library-action", saveError);
      setError(errorText(saveError));
    } finally {
      setBusy(null);
    }
  }

  async function deleteCanonical(skill: string) {
    await confirmDelete(
      {
        title: t(
          "删除共享技能“{name}”？已投影的未改动副本会按投影规则清理，用户修改过的副本保留。",
          { name: skill },
        ),
        confirmLabel: t("删除"),
      },
      async () => {
        await run(`delete-skill:${skill}`, async () => {
          await deleteLibrarySkill(path.trim(), skill);
          if (plan?.skill === skill) setPlan(null);
          if (editor?.originalName === skill) setEditor(null);
          setNotice(t("已删除共享技能“{name}”", { name: skill }));
          await load();
        });
      },
    );
  }

  async function saveBinding(
    backendId: string,
    patch: Partial<Pick<LibraryProjectionBinding, "delivery" | "state">>,
  ) {
    const target = path.trim();
    if (!target) return;
    const existing = bindings.find(
      (binding) =>
        binding.hostId === "local" &&
        binding.backendId === backendId &&
        !binding.workspaceId,
    );
    const next: LibraryProjectionBinding = {
      hostId: "local",
      backendId,
      delivery: patch.delivery ?? existing?.delivery ?? "copy",
      state: patch.state ?? existing?.state ?? "on",
    };
    await run(`binding:${backendId}`, async () => {
      const saved = await setLibraryBinding(target, next);
      setBindings(saved);
      setNotice(t("已保存投影绑定"));
    });
  }

  return (
    <section className="space-y-3 rounded-md border border-border p-3">
      <div className="flex items-start justify-between gap-2">
        <div>
          <h3 className="font-medium">{t("共享技能库投影")}</h3>
          <p className="text-xs text-muted-foreground">
            {t("以工作区 .siduo/library/skills 为规范来源；更新前先查看计划，只覆盖司舵写入且未被改动的副本。")}
          </p>
        </div>
        <button
          type="button"
          disabled={busy !== null}
          onClick={openCreate}
          className="shrink-0 rounded border border-border px-2 py-1 text-xs disabled:opacity-50"
        >
          {t("新建共享技能")}
        </button>
      </div>
      <label className="block text-xs">
        <span>{t("工作区路径")}</span>
        <input
          className="mt-1 w-full rounded border border-border bg-background px-2 py-1"
          value={path}
          onChange={(event) => {
            setPath(event.target.value);
            setPlan(null);
          }}
          aria-label={t("工作区路径")}
        />
      </label>
      {editor ? (
        <div className="space-y-2 rounded border border-border p-2 text-xs">
          <label className="block">
            <span>{t("共享技能名称")}</span>
            <input
              aria-label={t("共享技能名称")}
              value={editor.name}
              disabled={editor.originalName !== null}
              onChange={(event) =>
                setEditor({ ...editor, name: event.target.value })
              }
              className="mt-1 w-full rounded border border-input bg-background px-2 py-1 disabled:opacity-60"
            />
          </label>
          <label className="block">
            <span>{t("共享技能描述")}</span>
            <input
              aria-label={t("共享技能描述")}
              value={editor.description}
              onChange={(event) =>
                setEditor({ ...editor, description: event.target.value })
              }
              className="mt-1 w-full rounded border border-input bg-background px-2 py-1"
            />
          </label>
          <label className="block">
            <span>{t("共享技能内容")}</span>
            <textarea
              aria-label={t("共享技能内容")}
              value={editor.content}
              onChange={(event) =>
                setEditor({ ...editor, content: event.target.value })
              }
              rows={6}
              className="mt-1 w-full resize-y rounded border border-input bg-background px-2 py-1 font-mono"
            />
          </label>
          <div className="flex justify-end gap-2">
            <button
              type="button"
              disabled={busy !== null}
              onClick={() => setEditor(null)}
              className="rounded border border-border px-2 py-1 disabled:opacity-50"
            >
              {t("取消")}
            </button>
            <button
              type="button"
              disabled={busy !== null}
              onClick={() => void saveEditor()}
              className="rounded bg-primary px-2 py-1 text-primary-foreground disabled:opacity-50"
            >
              {t("保存共享技能")}
            </button>
          </div>
        </div>
      ) : null}
      <label className="flex items-start gap-1 text-xs">
        <input
          type="checkbox"
          aria-label={t("使用链接（junction，默认关闭）")}
          checked={junction}
          onChange={(event) => {
            setJunction(event.target.checked);
            setPlan(null);
          }}
        />
        <span>
          {t("使用链接（junction，默认关闭）")}
          <span className="block text-[11px] text-muted-foreground">
            {t("链接不可用时自动回退为复制；仅链接司舵管理的目标，不覆盖已有同名文件夹。")}
          </span>
        </span>
      </label>
      <label className="flex items-start gap-1 text-xs">
        <input
          type="checkbox"
          aria-label={t("自动投影可安全更新的副本")}
          checked={autoProject}
          disabled={busy !== null}
          onChange={(event) => {
            const next = event.target.checked;
            setAutoProject(next);
            try {
              window.localStorage.setItem(
                "siduo.libraryAutoProject",
                next ? "1" : "0",
              );
            } catch {
              // Best-effort preference storage.
            }
            if (next && Object.keys(pending).length > 0) {
              void applyAllPending();
            }
          }}
        />
        <span>
          {t("自动投影可安全更新的副本")}
          <span className="block text-[11px] text-muted-foreground">
            {t("自动投影只应用可安全更新的计划，不覆盖用户修改或冲突副本。")}
          </span>
        </span>
      </label>
      {Object.keys(pending).length > 0 ? (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-warning/30 bg-warning/10 p-2 text-xs">
          <span role="status">
            {t("有 {count} 个技能有待投影更新", {
              count: Object.keys(pending).length,
            })}
          </span>
          <button
            type="button"
            disabled={busy !== null}
            onClick={() => void applyAllPending()}
            className="rounded border border-border px-2 py-1 disabled:opacity-50"
          >
            {t("投影全部待更新")}
          </button>
        </div>
      ) : null}
      <div className="space-y-2 rounded border border-border p-2">
        <h4 className="text-xs font-medium">{t("投影绑定")}</h4>
        <p className="text-[11px] text-muted-foreground">
          {t("按后端控制是否投影及投递方式；复制为默认，链接使用目录 junction 并在不可用时回退。")}
        </p>
        {bindingRows().map((row) => {
          const existing = bindings.find(
            (binding) =>
              binding.hostId === "local" &&
              binding.backendId === row.backendId &&
              !binding.workspaceId,
          );
          const enabled = existing ? existing.state === "on" : true;
          const delivery = existing?.delivery ?? "copy";
          return (
            <div key={row.backendId} className="flex flex-wrap items-center gap-2 text-xs">
              <label className="flex items-center gap-1">
                <input
                  type="checkbox"
                  aria-label={t("启用投影：{backend}", { backend: t(row.label) })}
                  checked={enabled}
                  disabled={busy !== null}
                  onChange={(event) =>
                    void saveBinding(row.backendId, {
                      state: event.target.checked ? "on" : "off",
                    })
                  }
                />
                {t(row.label)}
              </label>
              <select
                aria-label={t("投影方式：{backend}", { backend: t(row.label) })}
                value={delivery}
                disabled={busy !== null || !enabled}
                onChange={(event) =>
                  void saveBinding(row.backendId, {
                    delivery: event.target.value as "copy" | "junction",
                  })
                }
                className="rounded border border-input bg-background px-1.5 py-0.5"
              >
                <option value="copy">{t("复制")}</option>
                <option value="junction">{t("链接（junction）")}</option>
              </select>
            </div>
          );
        })}
      </div>
      {error ? <p role="alert" className="text-xs text-destructive">{error}</p> : null}
      {notice ? <p role="status" className="text-xs text-muted-foreground">{notice}</p> : null}
      {skills.length === 0 ? (
        <p className="text-xs text-muted-foreground">{t("未找到可投影的规范技能")}</p>
      ) : (
        <>
          <button
            type="button"
            disabled={busy !== null}
            onClick={() =>
              void run("remove:all", async () => {
                let removed = 0;
                let kept = 0;
                for (const skill of skills) {
                  const outcome = await removeLibrarySkill(path.trim(), skill);
                  removed += outcome.removed;
                  kept += outcome.retainedModified;
                }
                setPlan(null);
                setNotice(
                  t("已撤销全部投影：移除 {removed} 份副本，保留 {kept} 份已修改副本")
                    .replace("{removed}", String(removed))
                    .replace("{kept}", String(kept)),
                );
                await load();
              })
            }
            className="rounded border border-border px-2 py-1 text-xs"
          >
            {t("撤销全部投影")}
          </button>
          <ul className="space-y-2">
          {skills.map((skill) => (
            <li key={skill} className="rounded border border-border p-2">
              <div className="flex items-center justify-between gap-2">
                <span className="flex items-center gap-2">
                  <span className="font-mono text-xs">{skill}</span>
                  {pending[skill] > 0 ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("待投影 {count}", { count: pending[skill] })}
                    </span>
                  ) : null}
                </span>
                <div className="flex gap-2">
                  <button
                    type="button"
                    aria-label={t("编辑共享技能 {name}", { name: skill })}
                    className="rounded border border-border px-2 py-1 text-xs"
                    disabled={busy !== null}
                    onClick={() => void openEdit(skill)}
                  >
                    {t("编辑")}
                  </button>
                  <button
                    type="button"
                    aria-label={t("删除共享技能 {name}", { name: skill })}
                    className="rounded border border-border px-2 py-1 text-xs text-destructive"
                    disabled={busy !== null}
                    onClick={() => void deleteCanonical(skill)}
                  >
                    {t("删除")}
                  </button>
                  <button
                    type="button"
                    className="rounded border border-border px-2 py-1 text-xs"
                    disabled={busy !== null}
                    onClick={() =>
                      void run(`plan:${skill}`, async () => {
                        setPlan(await planLibrarySkill(path.trim(), skill, junction));
                      })
                    }
                  >
                    {t("查看计划")}
                  </button>
                  <button
                    type="button"
                    className="rounded border border-border px-2 py-1 text-xs"
                    disabled={busy !== null}
                    onClick={() =>
                      void run(`remove:${skill}`, async () => {
                        const outcome = await removeLibrarySkill(path.trim(), skill);
                        setPlan(null);
                        setNotice(
                          t("已移除 {removed} 份副本，保留 {kept} 份已修改副本")
                            .replace("{removed}", String(outcome.removed))
                            .replace("{kept}", String(outcome.retainedModified)),
                        );
                        await load();
                      })
                    }
                  >
                    {t("移除投影")}
                  </button>
                </div>
              </div>
              {plan?.skill === skill ? (
                <div className="mt-2 space-y-2">
                  <ul className="space-y-1 text-xs">
                    {plan.entries.map((entry, index) => (
                      <li key={`${entry.target}:${entry.relativeFile}:${index}`} className="flex flex-wrap items-center gap-2">
                        <span className="font-mono">{entry.target}</span>
                        <span className="font-mono text-muted-foreground">
                          {entry.relativeFile}
                        </span>
                        <span className="text-muted-foreground">
                          {t("后端")}：{targetBackendLabel(entry.target, t)}
                        </span>
                        <span>{actionLabel(entry.action, t)}</span>
                        {entry.reason ? (
                          <span className="text-muted-foreground">{entry.reason}</span>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                  <p aria-label={t("计划摘要")} className="break-all font-mono text-[11px] text-muted-foreground">
                    {plan.digest}
                  </p>
                  {plan.entries.some(
                    (entry) =>
                      entry.action === "will-update" || entry.action === "will-link",
                  ) ? (
                    <button
                      type="button"
                      className="rounded bg-primary px-2 py-1 text-xs text-primary-foreground"
                      disabled={busy !== null}
                      onClick={() =>
                        void run(`apply:${skill}`, async () => {
                          const outcome = await applyLibraryPlan(
                            path.trim(),
                            skill,
                            plan.digest,
                            junction,
                          );
                          setPlan(null);
                          setNotice(
                            t("已更新 {updated} 个目标，链接 {linked} 个，回退复制 {fallback} 个，跳过 {skipped} 个")
                              .replace("{updated}", String(outcome.updated))
                              .replace("{linked}", String(outcome.linked))
                              .replace("{fallback}", String(outcome.fallbackCopied))
                              .replace("{skipped}", String(outcome.skipped)),
                          );
                          await load();
                        })
                      }
                    >
                      {t("应用此计划")}
                    </button>
                  ) : null}
                </div>
              ) : null}
            </li>
          ))}
          </ul>
        </>
      )}
    </section>
  );
}
