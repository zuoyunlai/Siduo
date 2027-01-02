import { useEffect, useRef, useState } from "react";
import { errorText } from "../../errors";
import { invoke } from "@tauri-apps/api/core";
import {
  Copy,
  Download,
  GraduationCap,
  Pencil,
  Plus,
  Search,
  ShieldCheck,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { useAppStore } from "../../state/store";
import { getPlatformCapabilities } from "../../platform/policy";
import { BUILTIN_SKILL_COLLECTION } from "../../builtinSkillCollection";
import { useCapability } from "../../backendCapabilities";
import {
  nativeSkillBackendName,
  skillPageDisabled,
} from "../../nativeSkills";
import { useNativeSkillScope } from "../../useNativeSkillScope";
import { useT } from "../../i18n";
import { confirmDialog } from "../ConfirmDialog";
import { useConfirmDelete } from "../../settings/useConfirmDelete";
import {
  estimateSkillTokens,
  groupSkillHealth,
  lintSkill,
  riskySkillProperties,
  skillHealth,
  skillMeta,
  type SkillEntry,
} from "../../skills";
import { missingToolNames } from "../../toolCoverage";
import { skillLayer, skillLayerKey } from "../../skillLayers";
import { skillUsage } from "../../skillUsage";
import { loadSkillUsage, totalFor } from "../../skillUsageStore";
import {
  loadSkillFeedback,
  recordSkillOutcome,
  skillOutcomeStats,
  type SkillFeedbackMap,
  type SkillOutcome,
} from "../../skillFeedback";
import {
  buildSkillsLock,
  compareSkillsLock,
  loadSkillsLock,
  recordSkillLock,
  recordSkillLocks,
  removeSkillLock,
  replaceSkillsLock,
  skillNameConflict,
  type SkillLockStatus,
} from "../../skillsLock";
import { SessionRenameDialog } from "../SessionRenameDialog";
import { UnsupportedNotice } from "../UnsupportedNotice";
import { useFeature } from "../../features";
import { LibrarySettings } from "./LibrarySettings";
import { GlobalSkillLibrary } from "./GlobalSkillLibrary";
import { listLibrarySkills } from "../../library";
import { runSkillProbe, type SkillProbeVerdict } from "../../skillProbe";
import {
  DEFAULT_PROBE_PROMPT,
  probeVerdictLabel,
  configOptionValue,
  draftFrom,
  emptyDraft,
  isInsideWorkspace,
  loadCollectionCache,
  saveCollectionCache,
  type Draft,
} from "./skillSettingsHelpers";


export function SkillSettings() {
  const t = useT();
  const { confirmDelete } = useConfirmDelete();
  const listSkills = useAppStore((state) => state.listSkills);
  const listSkillLayers = useAppStore((state) => state.listSkillLayers);
  const createSkill = useAppStore((state) => state.createSkill);
  const updateSkill = useAppStore((state) => state.updateSkill);
  const deleteSkill = useAppStore((state) => state.deleteSkill);
  const exportSkill = useAppStore((state) => state.exportSkill);
  const importSkill = useAppStore((state) => state.importSkill);
  const workspace = useAppStore((state) => state.workspace);
  const items = useAppStore((state) => state.items);
  const configOptions = useAppStore((state) => state.configOptions);
  const currentId = useAppStore((state) => state.currentId);
  const listTools = useAppStore((state) => state.listTools);
  const native = useNativeSkillScope(workspace);
  const disabled = skillPageDisabled(useCapability("skills"), native);
  const nativeMode = native.scope !== null;
  // goose keeps its layer view, skill locks and trigger probe: its Host-first
  // mode only moves CRUD/list ownership to Host. Other presets use a pure
  // native directory view without goose-only controls.
  const externalNativeMode = nativeMode && native.scope?.preset !== "goose";
  const sharedLibrary = useFeature("SharedLibrary");
  const usageCounts = skillUsage(items);
  const [usageTotals, setUsageTotals] = useState(() => loadSkillUsage());
  const [feedback, setFeedback] = useState<SkillFeedbackMap>(() =>
    loadSkillFeedback(),
  );
  const [toolNames, setToolNames] = useState<Set<string> | null>(null);
  const [unusedOnly, setUnusedOnly] = useState(false);
  const [expandedHealth, setExpandedHealth] = useState<Set<string>>(
    () => new Set(),
  );

  useEffect(() => {
    setUsageTotals(loadSkillUsage());
    setFeedback(loadSkillFeedback());
  }, [items]);

  function markOutcome(name: string, outcome: SkillOutcome) {
    setFeedback(recordSkillOutcome(name, outcome));
  }

  useEffect(() => {
    let cancelled = false;
    setToolNames(null);
    if (disabled) return;
    if (!currentId) return;
    void listTools(currentId)
      .then((tools) => {
        if (cancelled) return;
        setToolNames(
          tools.length > 0 ? new Set(tools.map((tool) => tool.name)) : null,
        );
      })
      .catch(() => {
        if (!cancelled) setToolNames(null);
      });
    return () => {
      cancelled = true;
    };
  }, [currentId, listTools, disabled]);

  const [skills, setSkills] = useState<SkillEntry[]>([]);
  const [layers, setLayers] = useState<SkillEntry[]>([]);
  const [librarySkillNames, setLibrarySkillNames] = useState<Set<string>>(
    () => new Set(),
  );
  const [lockStatus, setLockStatus] = useState<SkillLockStatus[]>([]);
  const [lockExists, setLockExists] = useState(false);
  const [lockBusy, setLockBusy] = useState(false);
  const [query, setQuery] = useState("");
  const [collectionUrl, setCollectionUrl] = useState("");
  const [fetching, setFetching] = useState(false);
  const [importing, setImporting] = useState<{
    data: string;
    global: boolean;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [saving, setSaving] = useState(false);
  const [duplicating, setDuplicating] = useState<SkillEntry | null>(null);
  const [probePrompt, setProbePrompt] = useState(() => t(DEFAULT_PROBE_PROMPT));
  const [probeState, setProbeState] = useState<
    "idle" | "running" | "done" | "cancelled" | "failed"
  >("idle");
  const [probeVerdict, setProbeVerdict] = useState<SkillProbeVerdict | null>(
    null,
  );
  const [probeError, setProbeError] = useState<string | null>(null);
  const activeProbe = useRef<string | null>(null);
  const probeCancelled = useRef(false);
  const draftKey = draft
    ? (draft.entry?.path ?? draft.entry?.name ?? "new")
    : null;

  useEffect(() => {
    return () => {
      const probeId = activeProbe.current;
      if (!probeId) return;
      activeProbe.current = null;
      void invoke("stop_skill_probe", { probeId });
    };
  }, []);

  useEffect(() => {
    const probeId = activeProbe.current;
    if (probeId) {
      activeProbe.current = null;
      void invoke("stop_skill_probe", { probeId });
    }
    setProbeState("idle");
    setProbeVerdict(null);
    setProbeError(null);
  }, [draftKey]);

  async function startProbe() {
    if (!draft) return;
    const name = draft.name.trim();
    const content = draft.content.trim();
    if (!name || !content) {
      setError(t("技能名称和内容不能为空"));
      return;
    }
    setError(null);
    setProbeError(null);
    setProbeVerdict(null);
    setProbeState("running");
    probeCancelled.current = false;
    let probeId: string | null = null;
    try {
      const session = await invoke<{
        probeId: string;
        acpUrl: string;
        ticket: string;
        cwd: string;
        timeoutSecs: number;
      }>("start_skill_probe", {
        request: {
          name,
          description: draft.description.trim(),
          content,
          provider: configOptionValue(configOptions, "provider"),
          model: configOptionValue(configOptions, "model"),
        },
      });
      probeId = session.probeId;
      if (probeCancelled.current) {
        setProbeState("cancelled");
        return;
      }
      activeProbe.current = probeId;
      const result = await runSkillProbe({
        acpUrl: session.acpUrl,
        ticket: session.ticket,
        cwd: session.cwd,
        prompt: probePrompt,
        skillName: name,
        timeoutMs: session.timeoutSecs * 1000,
      });
      if (activeProbe.current !== probeId) return;
      setProbeVerdict(result.verdict);
      setProbeState("done");
    } catch (probeFailure) {
      if (probeCancelled.current) return;
      if (activeProbe.current === probeId) {
        setProbeError(errorText(probeFailure));
        setProbeState("failed");
      }
    } finally {
      if (probeId) {
        await invoke("stop_skill_probe", { probeId }).catch(() => {});
      }
      if (activeProbe.current === probeId) activeProbe.current = null;
    }
  }

  async function cancelProbe() {
    probeCancelled.current = true;
    const probeId = activeProbe.current;
    if (!probeId) {
      setProbeState("cancelled");
      return;
    }
    activeProbe.current = null;
    setProbeState("cancelled");
    await invoke("stop_skill_probe", { probeId }).catch(() => {});
  }

  async function refreshLock(entries: SkillEntry[]) {
    if (externalNativeMode) {
      setLockStatus([]);
      setLockExists(false);
      return;
    }
    if (!workspace) {
      setLockStatus([]);
      setLockExists(false);
      return;
    }
    const lock = await loadSkillsLock(workspace);
    setLockExists(lock !== null);
    setLockStatus(lock ? await compareSkillsLock(entries, lock) : []);
  }

  async function refresh() {
    setLoading(true);
    try {
      const entries = await listSkills();
      setSkills(entries);
      try {
        setLayers(await listSkillLayers());
      } catch {
        setLayers(entries);
      }
      if (sharedLibrary && workspace && getPlatformCapabilities().desktop) {
        try {
          setLibrarySkillNames(new Set(await listLibrarySkills(workspace)));
        } catch {
          setLibrarySkillNames(new Set());
        }
      } else {
        setLibrarySkillNames(new Set());
      }
      setError(null);
      await refreshLock(entries);
    } catch (loadError) {
      setError(errorText(loadError));
    } finally {
      setLoading(false);
    }
  }

  async function updateLock() {
    if (!workspace) return;
    setLockBusy(true);
    setError(null);
    setMessage(null);
    try {
      const entries = await listSkills();
      setSkills(entries);
      const previous = await loadSkillsLock(workspace);
      const lock = await buildSkillsLock(entries, previous ?? undefined);
      await replaceSkillsLock(workspace, lock);
      setLockExists(true);
      setLockStatus(await compareSkillsLock(entries, lock));
      setMessage(t("技能锁已更新"));
    } catch (lockError) {
      setError(errorText(lockError));
    } finally {
      setLockBusy(false);
    }
  }

  const scopeKey = native.scope
    ? `${native.scope.preset}\u0000${native.scope.projectDir}\u0000${native.scope.globalDir}`
    : native.loading
      ? "loading"
      : "none";
  useEffect(() => {
    if (disabled || native.loading) return;
    void refresh();
  }, [disabled, nativeMode, native.loading, workspace, scopeKey]);

  const projectSkillCount = skills.filter((skill) => !skill.global).length;
  const lockedCount = lockStatus.filter(
    (status) => status.state === "locked",
  ).length;
  const changedCount = lockStatus.filter(
    (status) => status.state === "changed",
  ).length;
  const missingCount = lockStatus.filter(
    (status) => status.state === "missing",
  ).length;

  async function save() {
    if (!draft) return;
    const name = draft.name.trim();
    const content = draft.content.trim();
    if (!name || !content) {
      setError(t("技能名称和内容不能为空"));
      return;
    }
    const nameChanged = !draft.entry || draft.entry.name !== name;
    if (nameChanged) {
      const conflict = skillNameConflict(skills, name, draft.global);
      if (conflict) {
        setError(
          t("同名技能已存在于{scope}", {
            scope: conflict.global ? t("全局") : t("工作区"),
          }),
        );
        return;
      }
    }
    const changedLock =
      draft.entry && !draft.entry.global && !externalNativeMode
        ? lockStatus.find((status) => status.name === draft.entry?.name)
        : undefined;
    if (changedLock?.state === "changed") {
      if (
        !(await confirmDialog({
          title: t("技能“{name}”已被外部修改。继续保存会覆盖这些改动。", {
            name: draft.entry?.name ?? name,
          }),
          confirmLabel: t("确认"),
          destructive: true,
        }))
      ) {
        return;
      }
    }
    setSaving(true);
    setError(null);
    setMessage(null);
    try {
      if (draft.entry) {
        await updateSkill(draft.entry, {
          name,
          description: draft.description.trim(),
          content,
        });
      } else {
        await createSkill({
          name,
          description: draft.description.trim(),
          content,
          global: draft.global,
        });
      }
      const entries = await listSkills();
      let lockError: unknown = null;
      if (workspace && !externalNativeMode) {
        try {
          const saved = entries.find(
            (entry) => entry.name === name && !entry.global,
          );
          if (saved) {
            if (draft.entry) {
              await recordSkillLock(workspace, saved);
            } else {
              await recordSkillLock(workspace, saved, "create");
            }
          }
          if (
            draft.entry &&
            !draft.entry.global &&
            draft.entry.name !== name
          ) {
            await removeSkillLock(workspace, draft.entry.name);
          }
        } catch (error) {
          lockError = error;
        }
      }
      setSkills(entries);
      try {
        setLayers(await listSkillLayers());
      } catch {
        setLayers(entries);
      }
      await refreshLock(entries);
      setDraft(null);
      setMessage(t("技能已保存"));
      if (lockError) {
        setError(
          t("技能已保存，但技能锁更新失败：{error}", {
            error: errorText(lockError),
          }),
        );
      }
    } catch (saveError) {
      setError(errorText(saveError));
    } finally {
      setSaving(false);
    }
  }

  async function remove(entry: SkillEntry) {
    const changedLock = lockStatus.find((status) => status.name === entry.name);
    const question =
      !entry.global && changedLock?.state === "changed"
        ? t("技能“{name}”已被外部修改。删除会一并丢失这些改动，仍要删除吗？", {
            name: entry.name,
          })
      : t("删除技能“{name}”？", { name: entry.name });
    await confirmDelete(
      {
        title: question,
        confirmLabel: t("删除"),
      },
      async () => {
        setError(null);
        try {
          await deleteSkill(entry);
          let lockError: unknown = null;
          if (workspace && !entry.global && !externalNativeMode) {
            try {
              await removeSkillLock(workspace, entry.name);
            } catch (error) {
              lockError = error;
            }
          }
          await refresh();
          setMessage(t("已删除技能“{name}”", { name: entry.name }));
          if (lockError) {
            setError(
              t("技能已删除，但技能锁更新失败：{error}", {
                error: errorText(lockError),
              }),
            );
          }
        } catch (deleteError) {
          setError(errorText(deleteError));
        }
      },
    );
  }

  async function restoreBundledSkills() {
    setError(null);
    setMessage(null);
    try {
      await invoke("restore_bundled_skills");
      await refresh();
      setMessage(t("已恢复随包技能"));
    } catch (restoreError) {
      setError(errorText(restoreError));
    }
  }

  async function exportOne(entry: SkillEntry) {
    setError(null);
    try {
      const exported = await exportSkill(entry);
      await navigator.clipboard.writeText(exported.json);
      setMessage(t("已复制技能 JSON（{name}）", { name: exported.filename }));
    } catch (exportError) {
      setError(errorText(exportError));
    }
  }

  async function fetchCollection() {
    const url = collectionUrl.trim();
    if (!url) return;
    if (!getPlatformCapabilities().desktop) {
      setError(t("仅桌面版支持从 URL 导入"));
      return;
    }
    setFetching(true);
    setError(null);
    try {
      const text = await invoke<string>("fetch_skill_collection", { url });
      saveCollectionCache(url, text);
      setImporting((current) => (current ? { ...current, data: text } : current));
    } catch (fetchError) {
      const cached = loadCollectionCache(url);
      if (
        cached &&
        (await confirmDialog({
          title: t("下载失败：{error}。是否使用上次缓存的合集？", {
            error: errorText(fetchError),
          }),
          confirmLabel: t("确认"),
        }))
      ) {
        setImporting((current) =>
          current ? { ...current, data: cached.text } : current,
        );
        setMessage(
          t("已载入上次缓存的合集（{time}）", {
            time: new Date(cached.savedAt).toLocaleString(),
          }),
        );
      } else {
        setError(errorText(fetchError));
      }
    } finally {
      setFetching(false);
    }
  }

  async function runImport() {
    if (!importing) return;
    if (!importing.data.trim()) {
      setError(t("请粘贴技能 JSON 或选择文件"));
      return;
    }
    const riskyFields = riskySkillProperties(importing.data);
    if (riskyFields.length > 0) {
      const confirmed = await confirmDialog({
        title: t("导入技能包含可执行 frontmatter 字段：{fields}", {
          fields: riskyFields.join(", "),
        }),
        description: t(
          "这些字段可能在技能加载时执行命令或扩大工具权限。确认仅导入你信任的来源。",
        ),
        confirmLabel: t("确认"),
        destructive: true,
      });
      if (!confirmed) return;
    }
    setBusy(true);
    setError(null);
    try {
      const imported =
        riskyFields.length > 0
          ? await importSkill(importing.data, importing.global, {
              allowRiskyProperties: true,
            })
          : await importSkill(importing.data, importing.global);
      const invalid = imported.find((entry) =>
        importing.global
          ? !entry.global
          : entry.global ||
            (workspace ? !isInsideWorkspace(entry.path, workspace) : false),
      );
      let lockError: unknown = null;
      if (!invalid && workspace && !importing.global && !externalNativeMode) {
        try {
          await recordSkillLocks(
            workspace,
            imported,
            collectionUrl.trim() || "import",
          );
        } catch (error) {
          lockError = error;
        }
      }
      setImporting(null);
      setMessage(t("已导入 {count} 个技能", { count: imported.length }));
      await refresh();
      if (invalid) {
        setError(
          t("导入返回了工作区外的技能路径：{path}", { path: invalid.path }),
        );
      } else if (lockError) {
        setError(
          t("已导入技能，但技能锁更新失败：{error}", {
            error: errorText(lockError),
          }),
        );
      }
    } catch (importError) {
      setError(errorText(importError));
    } finally {
      setBusy(false);
    }
  }

  if (disabled) {
    return (
      <div className="space-y-4">
        <div>
          <h3 className="flex items-center gap-2 text-sm font-medium">
            <GraduationCap className="h-4 w-4 text-muted-foreground" />
            {t("技能")}
          </h3>
          <p className="mt-1 text-xs text-muted-foreground">
            {t("技能会在相关任务中作为提示词加载，可保存到当前工作区或全局。")}
          </p>
          <p className="mt-1 text-[11px] text-muted-foreground">
            {t(
              "同名技能按 项目 → 插件 → 全局 → 内置 的优先级加载；列表只显示生效的一份。",
            )}
          </p>
        </div>
        <UnsupportedNotice capability="skills" />
      </div>
    );
  }

  if (importing) {
    return (
      <div className="space-y-4">
        <div className="flex items-center justify-between">
          <h3 className="flex items-center gap-2 text-sm font-medium">
            <Upload className="h-4 w-4 text-muted-foreground" />
            {t("导入技能")}
          </h3>
          <button
            type="button"
            aria-label={t("关闭")}
            onClick={() => {
              setImporting(null);
              setError(null);
            }}
            className="rounded p-1 text-muted-foreground hover:text-foreground"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <p className="text-xs text-muted-foreground">
          {t("选择技能 JSON 文件，或直接粘贴导出内容。")}
        </p>
        <div className="flex gap-2">
          <input
            aria-label={t("技能合集地址")}
            value={collectionUrl}
            onChange={(event) => setCollectionUrl(event.target.value)}
            placeholder="https://example.com/skills.json"
            className="min-w-0 flex-1 rounded-md border border-input bg-background p-2 text-xs"
          />
          <button
            type="button"
            onClick={() => void fetchCollection()}
            disabled={fetching || !collectionUrl.trim()}
            className="shrink-0 rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
          >
            {fetching ? t("下载中…") : t("从 URL 导入")}
          </button>
          <button
            type="button"
            onClick={() => {
              setImporting({ ...importing, data: BUILTIN_SKILL_COLLECTION });
              setError(null);
              setMessage(t("已载入内置示例技能"));
            }}
            className="shrink-0 rounded-md border border-border px-3 py-1.5 text-sm"
          >
            {t("内置示例")}
          </button>
        </div>
        <label className="inline-flex w-fit cursor-pointer items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm hover:bg-accent">
          <Upload className="h-3.5 w-3.5" />
          {t("选择技能文件")}
          <input
            type="file"
            accept=".json,application/json"
            aria-label={t("选择技能文件")}
            className="sr-only"
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (!file) return;
              void file
                .text()
                .then((text) =>
                  setImporting((previous) =>
                    previous ? { ...previous, data: text } : previous,
                  ),
                );
            }}
          />
        </label>
        <textarea
          aria-label={t("技能 JSON")}
          value={importing.data}
          onChange={(event) =>
            setImporting({ ...importing, data: event.target.value })
          }
          rows={8}
          placeholder="{ … }"
          className="w-full resize-y rounded-md border border-input bg-background p-2 font-mono text-xs"
        />
        <label className="block text-sm">
          <span>{t("导入到")}</span>
          <select
            aria-label={t("导入到")}
            value={importing.global ? "global" : "project"}
            onChange={(event) =>
              setImporting({
                ...importing,
                global: event.target.value === "global",
              })
            }
            className="mt-1 w-full rounded-md border border-input bg-background p-2 text-sm"
          >
            <option value="project">{t("当前工作区")}</option>
            <option value="global">{t("全局")}</option>
          </select>
        </label>
        {error ? (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        ) : null}
        {message ? (
          <p className="text-sm text-muted-foreground">{message}</p>
        ) : null}
        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={() => {
              setImporting(null);
              setError(null);
            }}
            className="rounded-md border border-border px-4 py-1.5 text-sm"
          >
            {t("取消")}
          </button>
          <button
            type="button"
            onClick={() => void runImport()}
            disabled={busy}
            className="rounded-md bg-primary px-4 py-1.5 text-sm text-primary-foreground disabled:opacity-50"
          >
            {busy ? t("导入中…") : t("导入")}
          </button>
        </div>
      </div>
    );
  }

  if (draft) {
    const lintIssues = lintSkill(draft);
    const tokenEstimate = estimateSkillTokens(draft.content);
    const tokenDelta = draft.entry
      ? tokenEstimate - estimateSkillTokens(draft.entry.content)
      : null;
    const changedLock =
      draft.entry && !draft.entry.global
        ? lockStatus.find((status) => status.name === draft.entry?.name)
        : undefined;
    return (
      <div className="space-y-4">
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <GraduationCap className="h-4 w-4 text-muted-foreground" />
          {draft.entry ? t("编辑技能") : t("新建技能")}
        </h3>
        {draft.entry &&
        !draft.entry.global &&
        librarySkillNames.has(draft.entry.name) ? (
          <p className="rounded-md border border-warning/30 bg-warning/10 p-2 text-xs">
            {t(
              "该技能是共享技能库的投影副本；在这里直接修改会让副本与规范源分叉（之后投影计划将保持原样）。",
            )}
          </p>
        ) : null}

        <label className="block text-sm">
          <span>{t("名称")}</span>
          <input
            aria-label={t("技能名称")}
            value={draft.name}
            onChange={(event) =>
              setDraft({ ...draft, name: event.target.value })
            }
            placeholder={t("例如 代码审查")}
            className="mt-1 w-full rounded-md border border-input bg-background p-2 text-sm"
          />
        </label>
        <label className="block text-sm">
          <span>{t("描述")}</span>
          <input
            aria-label={t("技能描述")}
            value={draft.description}
            onChange={(event) =>
              setDraft({ ...draft, description: event.target.value })
            }
            placeholder={t("这个技能何时使用")}
            className="mt-1 w-full rounded-md border border-input bg-background p-2 text-sm"
          />
        </label>
        <label className="block text-sm">
          <span>{t("内容")}</span>
          <textarea
            aria-label={t("技能内容")}
            value={draft.content}
            onChange={(event) =>
              setDraft({ ...draft, content: event.target.value })
            }
            rows={8}
            placeholder={t("技能说明与步骤（Markdown）")}
            className="mt-1 w-full resize-y rounded-md border border-input bg-background p-2 text-sm"
          />
        </label>
        {lintIssues.length > 0 ? (
          <ul
            aria-label={t("技能检查")}
            className="space-y-1 text-[11px] text-muted-foreground"
          >
            {lintIssues.map((issue) => (
              <li
                key={`${issue.field}-${issue.message}`}
                className={
                  issue.level === "error" ? "text-destructive" : undefined
                }
              >
                {t(issue.message)}
              </li>
            ))}
          </ul>
        ) : null}
        <p className="text-[11px] text-muted-foreground">
          {t("正文预计占用约 {tokens} tokens", { tokens: tokenEstimate })}
          {tokenDelta === null
            ? null
            : tokenDelta === 0
              ? ` · ${t("较原文无变化")}`
              : tokenDelta > 0
                ? ` · ${t("较原文 +{delta} tokens", { delta: tokenDelta })}`
                : ` · ${t("较原文 {delta} tokens", { delta: tokenDelta })}`}
        </p>
        {!externalNativeMode && getPlatformCapabilities().desktop ? (
        <div className="rounded-md border border-border p-3 text-xs">
          <p className="font-medium">{t("测试触发")}</p>
          <label className="mt-2 block">
            <span className="text-muted-foreground">{t("测试提示词")}</span>
            <textarea
              aria-label={t("测试提示词")}
              value={probePrompt}
              onChange={(event) => setProbePrompt(event.target.value)}
              rows={2}
              className="mt-1 w-full resize-y rounded-md border border-input bg-background p-2 text-xs"
            />
            <p className="mt-1 text-[11px] text-muted-foreground">
              {t("用与技能描述相符的任务测试；默认提示词只是示例。")}
            </p>
          </label>
          <div className="mt-2 flex items-center gap-2">
            <button
              type="button"
              onClick={() => void startProbe()}
              disabled={probeState === "running"}
              className="rounded-md border border-border px-3 py-1 text-xs disabled:opacity-50"
            >
              {t("开始测试")}
            </button>
            {probeState === "running" ? (
              <button
                type="button"
                onClick={() => void cancelProbe()}
                className="rounded-md border border-border px-3 py-1 text-xs"
              >
                {t("取消测试")}
              </button>
            ) : null}
            {probeState === "running" ? (
              <span className="text-muted-foreground">{t("测试运行中…")}</span>
            ) : null}
          </div>
          {probeState === "done" && probeVerdict ? (
            <p className="mt-2 font-medium">
              {probeVerdictLabel(probeVerdict)}
            </p>
          ) : null}
          {probeState === "cancelled" ? (
            <p className="mt-2 text-muted-foreground">{t("已取消")}</p>
          ) : null}
          {probeState === "failed" ? (
            <p role="alert" className="mt-2 text-destructive">
              {t("测试失败：{error}", { error: probeError ?? "" })}
            </p>
          ) : null}
        </div>
        ) : null}
        {draft.entry === null ? (
          <label className="block text-sm">
            <span>{t("保存位置")}</span>
            <select
              aria-label={t("保存位置")}
              value={draft.global ? "global" : "project"}
              onChange={(event) =>
                setDraft({ ...draft, global: event.target.value === "global" })
              }
              className="mt-1 w-full rounded-md border border-input bg-background p-2 text-sm"
            >
              <option value="project">{t("当前工作区")}</option>
              <option value="global">{t("全局")}</option>
            </select>
          </label>
        ) : null}
        {changedLock?.state === "changed" ? (
          <div className="rounded-md border border-destructive/30 bg-destructive/10 p-3 text-xs">
            <p className="text-muted-foreground">
              {t("该技能在技能锁之外被修改过。保存会覆盖这些改动。")}
            </p>
            <button
              type="button"
              onClick={() => {
                const entry = draft.entry;
                if (!entry) return;
                setDuplicating({
                  ...entry,
                  name: draft.name.trim() || entry.name,
                  description: draft.description.trim(),
                  content: draft.content.trim(),
                });
                setDraft(null);
              }}
              className="mt-2 rounded-md border border-border px-3 py-1 text-xs"
            >
              {t("另存为副本")}
            </button>
          </div>
        ) : null}

        {error ? (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        ) : null}

        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={() => {
              setDraft(null);
              setError(null);
            }}
            className="rounded-md border border-border px-4 py-1.5 text-sm"
          >
            {t("取消")}
          </button>
          <button
            type="button"
            onClick={() => void save()}
            disabled={saving}
            className="rounded-md bg-primary px-4 py-1.5 text-sm text-primary-foreground disabled:opacity-50"
          >
            {t("保存技能")}
          </button>
        </div>
      </div>
    );
  }

  const needle = query.trim().toLowerCase();
  const unusedCount = skills.filter(
    (skill) => totalFor(usageTotals, skill.name) === 0,
  ).length;
  const visibleSkills = (needle
    ? skills.filter(
        (skill) =>
          skill.name.toLowerCase().includes(needle) ||
          (skill.description ?? "").toLowerCase().includes(needle),
      )
    : skills
  ).filter(
    (skill) => !unusedOnly || totalFor(usageTotals, skill.name) === 0,
  );
  const shadowedSkills = layers.filter(
    (entry) => entry.properties?.shadowed === true,
  );
  const healthIssues = skillHealth(skills, toolNames);
  const healthGroups = groupSkillHealth(healthIssues);
  const healthSkillCount = new Set(
    healthIssues.map((issue) => issue.skill),
  ).size;

  function toggleHealthGroup(key: string) {
    setExpandedHealth((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }

  return (
    <div className="space-y-4">
        {sharedLibrary && getPlatformCapabilities().desktop ? (
          <>
            <LibrarySettings workspace={workspace ?? ""} />
            <GlobalSkillLibrary
              workspace={workspace ?? ""}
              onCopied={() => void refresh()}
            />
          </>
        ) : null}
      <div className="flex items-start justify-between gap-2">
        <div>
          <h3 className="flex items-center gap-2 text-sm font-medium">
            <GraduationCap className="h-4 w-4 text-muted-foreground" />
            {t("技能")}
          </h3>
          <p className="mt-1 text-xs text-muted-foreground">
            {t("技能会在相关任务中作为提示词加载，可保存到当前工作区或全局。")}
          </p>
          {externalNativeMode ? (
            <p className="mt-1 text-[11px] text-muted-foreground">
              {t(
                "当前为 {name} 原生技能：保存在 {project}（工作区）与 {global}（全局），由 {name} 自行加载。",
                {
                  name: nativeSkillBackendName(
                    native.scope?.preset ?? "",
                    native.targets,
                    native.scope?.displayName,
                  ),
                  project: native.scope?.projectDir ?? "",
                  global: native.scope?.globalDir ?? "",
                },
              )}
            </p>
          ) : (
            <p className="mt-1 text-[11px] text-muted-foreground">
              {t(
                "同名技能按 项目 → 插件 → 全局 → 内置 的优先级加载；列表只显示生效的一份。",
              )}
            </p>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {getPlatformCapabilities().desktop ? (
            <button
              type="button"
              onClick={() => void restoreBundledSkills()}
              className="shrink-0 rounded-md border border-border px-3 py-1.5 text-xs"
            >
              {t("恢复随包技能")}
            </button>
          ) : null}
          <button
            type="button"
            onClick={() => {
              setImporting({ data: "", global: false });
              setError(null);
              setMessage(null);
            }}
            className="flex items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm"
          >
            <Upload className="h-4 w-4" />
            {t("导入技能")}
          </button>
          <button
            type="button"
            onClick={() => {
              setDraft(emptyDraft());
              setError(null);
              setMessage(null);
            }}
            className="flex shrink-0 items-center gap-1.5 rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground"
          >
            <Plus className="h-4 w-4" />
            {t("新建技能")}
          </button>
        </div>
      </div>

      {!externalNativeMode ? (
      <div className="rounded-md border border-border p-3 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="flex items-center gap-1.5 font-medium">
            <ShieldCheck className="h-3.5 w-3.5 text-muted-foreground" />
            {t("技能锁")}
          </span>
          <button
            type="button"
            onClick={() => void updateLock()}
            disabled={lockBusy || projectSkillCount === 0}
            className="rounded-md border border-border px-2 py-0.5 text-[11px] disabled:opacity-50"
          >
            {lockBusy ? t("更新中…") : t("更新技能锁")}
          </button>
        </div>
        <p className="mt-1 text-muted-foreground">
          {lockExists
            ? t("已锁定 {locked}/{total} 个项目技能", {
                locked: lockedCount,
                total: projectSkillCount,
              })
            : t("尚未锁定项目技能。")}
        </p>
        <p className="mt-1 text-[11px] text-muted-foreground">
          {t(
            "新建、编辑或导入项目技能时会自动记录哈希；修改后的技能在编辑或删除前会先确认。",
          )}
        </p>
        {changedCount > 0 ? (
          <p className="text-warning">
            {t("{count} 个技能已修改", { count: changedCount })}
          </p>
        ) : null}
        {missingCount > 0 ? (
          <p className="text-warning">
            {t("{count} 个锁定技能已缺失", { count: missingCount })}
          </p>
        ) : null}
      </div>
      ) : null}

      <div className="relative">
        <Search className="pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder={t("搜索技能…")}
          aria-label={t("搜索技能…")}
          className="w-full rounded-md border border-input bg-background py-1.5 pl-7 pr-2 text-sm"
        />
      </div>

      {skills.length > 0 ? (
        <div className="space-y-1">
          <div className="flex items-center justify-between text-[11px] text-muted-foreground">
            <span>
              {t("共 {total} 个技能，{unused} 个未记录调用", {
                total: skills.length,
                unused: unusedCount,
              })}
            </span>
            <button
              type="button"
              onClick={() => setUnusedOnly((value) => !value)}
              className="rounded-md border border-border px-2 py-1"
            >
              {unusedOnly ? t("显示全部") : t("只看未记录")}
            </button>
          </div>
          <p className="text-[11px] text-muted-foreground">
            {t(
              "调用记录仅来自本机司舵会话中的技能工具调用，不回溯历史或其他客户端。",
            )}
          </p>
        </div>
      ) : null}

      {!loading && skills.length > 0 ? (
        <div
          aria-label={t("技能体检")}
          className="rounded-md border border-border p-3 text-xs"
        >
          <p className="flex flex-wrap items-center justify-between gap-2">
            <span className="flex items-center gap-1.5 font-medium">
              <ShieldCheck className="h-3.5 w-3.5 text-muted-foreground" />
              {t("技能体检")}
            </span>
            <span
              className={
                healthIssues.length > 0
                  ? "text-warning"
                  : "text-muted-foreground"
              }
            >
              {healthIssues.length === 0
                ? t("未发现需要关注的技能")
                : t("{count} 项待关注（涉及 {skills} 个技能）", {
                    count: healthIssues.length,
                    skills: healthSkillCount,
                  })}
            </span>
          </p>
          {healthIssues.length > 0 ? (
            <>
              <p className="mt-1 text-[11px] text-muted-foreground">
                {t(
                  "体检只给编写建议，不修改也不阻止加载技能；全局或第三方技能同样参与检查，可忽略无关提示。",
                )}
              </p>
              <ul className="mt-2 space-y-1 text-[11px] text-muted-foreground">
                {healthGroups.map((group) => {
                  const expanded = expandedHealth.has(group.key);
                  return (
                    <li
                      key={group.key}
                      className={
                        group.level === "error" ? "text-destructive" : undefined
                      }
                    >
                      <button
                        type="button"
                        aria-expanded={expanded}
                        onClick={() => toggleHealthGroup(group.key)}
                        className="w-full text-left"
                      >
                        {t(group.message, group.params)} × {group.skills.length}
                      </button>
                      {expanded ? (
                        <p className="mt-0.5 pl-2">{group.skills.join("、")}</p>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            </>
          ) : null}
        </div>
      ) : null}

      {loading ? (
        <p className="text-xs text-muted-foreground">{t("加载中…")}</p>
      ) : visibleSkills.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {query.trim()
            ? t("未找到技能")
            : unusedOnly
              ? t("所有技能都有调用记录")
              : t("还没有技能。")}
        </p>
      ) : (
        <ul className="space-y-2">
          {visibleSkills.map((skill) => {
            const meta = skillMeta(skill);
            const layer = skillLayer(skill);
            const missingTools = missingToolNames(
              meta.allowedTools,
              toolNames,
            );
            const outcome = skillOutcomeStats(feedback, skill.name);
            return (
            <li
              key={skill.path}
              className="rounded-lg border border-border bg-background/60 px-3 py-2.5"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="flex min-w-0 items-center gap-2">
                  <span className="truncate text-sm font-medium">
                    {skill.name}
                  </span>
                  <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                    {t(skillLayerKey(layer))}
                  </span>
                  {!skill.global && librarySkillNames.has(skill.name) ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("共享库投影")}
                    </span>
                  ) : null}
                  {!skill.writable ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("只读")}
                    </span>
                  ) : null}
                  {!meta.userInvocable ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("不在 / 菜单")}
                    </span>
                  ) : null}
                  {!meta.modelInvocable ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("仅手动调用")}
                    </span>
                  ) : null}
                  {meta.allowedTools.length > 0 ? (
                    <span
                      className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground"
                      title={meta.allowedTools.join("\n")}
                    >
                      {t("工具受限")}
                    </span>
                  ) : null}
                  {missingTools.length > 0 ? (
                    <span
                      className="rounded bg-warning/15 px-1.5 py-0.5 text-[10px] text-warning"
                      title={missingTools.join("\n")}
                    >
                      {t("工具不可用：{names}", {
                        names: missingTools.join("、"),
                      })}
                    </span>
                  ) : null}
                  {(usageCounts.get(skill.name) ?? 0) > 0 ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("本会话调用 {count} 次", {
                        count: usageCounts.get(skill.name) ?? 0,
                      })}
                    </span>
                  ) : null}
                  {totalFor(usageTotals, skill.name) > 0 ? (
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t("本地累计 {count} 次", {
                        count: totalFor(usageTotals, skill.name),
                      })}
                    </span>
                  ) : null}
                </span>
                {skill.writable ? (
                  <span className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      aria-label={t("复制技能")}
                      title={t("复制技能")}
                      onClick={() => {
                        setDuplicating(skill);
                        setError(null);
                        setMessage(null);
                      }}
                      className="rounded-md border border-border px-2 py-1 text-xs"
                    >
                      <Copy className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      aria-label={t("导出 {name}", { name: skill.name })}
                      title={t("导出 JSON")}
                      onClick={() => void exportOne(skill)}
                      className="rounded-md border border-border px-2 py-1 text-xs"
                    >
                      <Download className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      aria-label={t("编辑 {name}", { name: skill.name })}
                      title={t("编辑")}
                      onClick={() => {
                        setDraft(draftFrom(skill));
                        setError(null);
                        setMessage(null);
                      }}
                      className="flex items-center gap-1 rounded-md border border-border px-2 py-1 text-xs"
                    >
                      <Pencil className="h-3 w-3" />
                      {t("编辑")}
                    </button>
                    <button
                      type="button"
                      aria-label={t("删除 {name}", { name: skill.name })}
                      title={t("删除")}
                      onClick={() => void remove(skill)}
                      className="rounded-md border border-border px-2 py-1 text-xs text-destructive"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  </span>
                ) : null}
              </div>
              {skill.description ? (
                <p className="mt-1 text-xs text-muted-foreground">
                  {skill.description}
                </p>
              ) : null}
              {meta.argumentHint ? (
                <p className="mt-1 text-[11px] text-muted-foreground">
                  {t("参数提示：{hint}", { hint: meta.argumentHint })}
                </p>
              ) : null}
              <div className="mt-2 flex flex-wrap items-center gap-1.5 text-[10px] text-muted-foreground">
                <span>
                  {outcome.total === 0
                    ? t("暂无使用结果")
                    : t("有用 {useful} · 部分有效 {partial} · 没帮上 {failed}", {
                        useful: outcome.useful,
                        partial: outcome.partial,
                        failed: outcome.failed,
                      })}
                </span>
                {outcome.successRate !== null ? (
                  <span>
                    {t("有效率 {rate}%", {
                      rate: Math.round(outcome.successRate * 100),
                    })}
                  </span>
                ) : null}
                <span className="flex items-center gap-1">
                  <button
                    type="button"
                    aria-label={t("标记 {name} 结果为有用", {
                      name: skill.name,
                    })}
                    onClick={() => markOutcome(skill.name, "useful")}
                    className="rounded border border-border px-1.5 py-0.5"
                  >
                    {t("有用")}
                  </button>
                  <button
                    type="button"
                    aria-label={t("标记 {name} 结果为部分有效", {
                      name: skill.name,
                    })}
                    onClick={() => markOutcome(skill.name, "partial")}
                    className="rounded border border-border px-1.5 py-0.5"
                  >
                    {t("部分有效")}
                  </button>
                  <button
                    type="button"
                    aria-label={t("标记 {name} 结果为没帮上", {
                      name: skill.name,
                    })}
                    onClick={() => markOutcome(skill.name, "failed")}
                    className="rounded border border-border px-1.5 py-0.5"
                  >
                    {t("没帮上")}
                  </button>
                </span>
              </div>
            </li>
            );
          })}
        </ul>
      )}

      {shadowedSkills.length ? (
        <section className="space-y-2">
          <h4 className="text-xs font-medium text-muted-foreground">
            {t("被覆盖的技能（{count}）", { count: shadowedSkills.length })}
          </h4>
          <ul className="space-y-1">
            {shadowedSkills.map((skill) => (
              <li
                key={skill.path}
                className="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-1.5 text-xs"
              >
                <span className="truncate">{skill.name}</span>
                <span className="flex shrink-0 items-center gap-1.5 text-muted-foreground">
                  <span>{t(skillLayerKey(skillLayer(skill)))}</span>
                  <span className="rounded bg-muted px-1.5 py-0.5 text-[10px]">
                    {t("被覆盖")}
                  </span>
                </span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      <p className="text-[11px] text-muted-foreground">
        {externalNativeMode
          ? t(
              "技能 frontmatter 字段由当前后端按各自规则解析；未识别字段会保留在文件中。",
            )
          : t(
              "user-invocable、disable-model-invocation、paths、allowed-tools、model、effort、context: fork、agent 已由后端执行。",
            )}
      </p>

      {error ? (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      ) : null}
      {message ? (
        <p className="text-sm text-muted-foreground">{message}</p>
      ) : null}

      <SessionRenameDialog
        open={duplicating !== null}
        initialTitle={
          duplicating ? `${duplicating.name} ${t("副本")}` : ""
        }
        heading={t("新建技能")}
        label={t("名称")}
        emptyError={t("名称不能为空")}
        onClose={() => setDuplicating(null)}
        onSubmit={async (name) => {
          if (!duplicating) return;
          if (
            skills.some(
              (skill) =>
                skill.name.toLowerCase() === name.trim().toLowerCase(),
            )
          ) {
            throw new Error(t("同名技能已存在"));
          }
          const exported = await exportSkill(duplicating);
          const payload = JSON.parse(exported.json) as Record<string, unknown>;
          payload.name = name.trim();
          payload.description = duplicating.description;
          payload.content = duplicating.content;
          const data = JSON.stringify(payload);
          const riskyFields = riskySkillProperties(data);
          const imported =
            riskyFields.length > 0
              ? await importSkill(data, duplicating.global, {
                  allowRiskyProperties: true,
                })
              : await importSkill(data, duplicating.global);
          const entries = await listSkills();
          if (workspace && !duplicating.global && !externalNativeMode) {
            const saved = entries.find(
              (entry) => entry.name === name && !entry.global,
            );
            if (saved) {
              try {
                await recordSkillLock(workspace, saved, "duplicate");
              } catch (error) {
                setError(
                  t("技能已保存，但技能锁更新失败：{error}", {
                    error: errorText(error),
                  }),
                );
              }
            }
          }
          void imported;
          setSkills(entries);
          try {
            setLayers(await listSkillLayers());
          } catch {
            setLayers(entries);
          }
          await refreshLock(entries);
          setMessage(t("技能已保存"));
        }}
      />
    </div>
  );
}
