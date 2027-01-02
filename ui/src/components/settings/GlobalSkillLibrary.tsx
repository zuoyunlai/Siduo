import { useEffect, useState } from "react";
import { useT } from "../../i18n";
import { logError } from "../../log";
import { errorText } from "../../errors";
import { useConfirmDelete } from "../../settings/useConfirmDelete";
import {
  copyGlobalLibrarySkillToWorkspace,
  deleteGlobalLibrarySkill,
  getGlobalLibrarySkill,
  listGlobalLibrarySkills,
  saveGlobalLibrarySkill,
} from "../../library";

interface EditorState {
  originalName: string | null;
  name: string;
  description: string;
  content: string;
}

/**
 * User-level canonical skill library in `~/.siduo/library/skills`. Skills here
 * are shared across workspaces and can be copied into the current workspace
 * library before projection.
 */
export function GlobalSkillLibrary({
  workspace,
  onCopied,
}: {
  workspace: string;
  onCopied?: () => void;
}) {
  const t = useT();
  const { confirmDelete } = useConfirmDelete();
  const [skills, setSkills] = useState<string[]>([]);
  const [editor, setEditor] = useState<EditorState | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function load() {
    try {
      setSkills(await listGlobalLibrarySkills());
      setError(null);
    } catch (loadError) {
      logError("global-library-load", loadError);
      setError(errorText(loadError));
    }
  }

  useEffect(() => {
    void load();
  }, []);

  function openCreate() {
    setEditor({ originalName: null, name: "", description: "", content: "" });
    setError(null);
    setNotice(null);
  }

  async function openEdit(skill: string) {
    setBusy(`edit:${skill}`);
    setError(null);
    setNotice(null);
    try {
      const detail = await getGlobalLibrarySkill(skill);
      setEditor({
        originalName: skill,
        name: detail.name || skill,
        description: detail.description,
        content: detail.content,
      });
    } catch (editError) {
      setError(errorText(editError));
    } finally {
      setBusy(null);
    }
  }

  async function saveEditor() {
    if (!editor) return;
    setBusy("save");
    setError(null);
    setNotice(null);
    try {
      await saveGlobalLibrarySkill({
        name: editor.name.trim(),
        description: editor.description,
        content: editor.content,
        create: editor.originalName === null,
      });
      setEditor(null);
      setNotice(t("已保存全局技能"));
      await load();
    } catch (saveError) {
      logError("global-library-save", saveError);
      setError(errorText(saveError));
    } finally {
      setBusy(null);
    }
  }

  async function deleteSkill(skill: string) {
    await confirmDelete(
      {
        title: t("删除全局技能“{name}”？", { name: skill }),
        confirmLabel: t("删除"),
      },
      async () => {
        setBusy(`delete:${skill}`);
        setError(null);
        setNotice(null);
        try {
          await deleteGlobalLibrarySkill(skill);
          if (editor?.originalName === skill) setEditor(null);
          setNotice(t("已删除全局技能“{name}”", { name: skill }));
          await load();
        } catch (deleteError) {
          setError(errorText(deleteError));
        } finally {
          setBusy(null);
        }
      },
    );
  }

  async function copyToWorkspace(skill: string) {
    if (!workspace.trim()) {
      setError(t("请先选择工作区"));
      return;
    }
    setBusy(`copy:${skill}`);
    setError(null);
    setNotice(null);
    try {
      await copyGlobalLibrarySkillToWorkspace(workspace.trim(), skill);
      setNotice(t("已复制共享技能到工作区：{name}", { name: skill }));
      onCopied?.();
    } catch (copyError) {
      setError(errorText(copyError));
    } finally {
      setBusy(null);
    }
  }

  return (
    <section className="space-y-3 rounded-md border border-border p-3">
      <div className="flex items-start justify-between gap-2">
        <div>
          <h3 className="font-medium">{t("全局共享技能库")}</h3>
          <p className="text-xs text-muted-foreground">
            {t(
              "保存在用户目录 ~/.siduo/library/skills；可复制到当前工作区后再投影到各后端。",
            )}
          </p>
        </div>
        <button
          type="button"
          disabled={busy !== null}
          onClick={openCreate}
          className="shrink-0 rounded border border-border px-2 py-1 text-xs disabled:opacity-50"
        >
          {t("新建全局共享技能")}
        </button>
      </div>

      {editor ? (
        <div className="space-y-2 rounded border border-border p-2 text-xs">
          <label className="block">
            <span>{t("全局技能名称")}</span>
            <input
              aria-label={t("全局技能名称")}
              value={editor.name}
              disabled={editor.originalName !== null}
              onChange={(event) =>
                setEditor({ ...editor, name: event.target.value })
              }
              className="mt-1 w-full rounded border border-input bg-background px-2 py-1 disabled:opacity-60"
            />
          </label>
          <label className="block">
            <span>{t("全局技能描述")}</span>
            <input
              aria-label={t("全局技能描述")}
              value={editor.description}
              onChange={(event) =>
                setEditor({ ...editor, description: event.target.value })
              }
              className="mt-1 w-full rounded border border-input bg-background px-2 py-1"
            />
          </label>
          <label className="block">
            <span>{t("全局技能内容")}</span>
            <textarea
              aria-label={t("全局技能内容")}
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
              {t("保存全局技能")}
            </button>
          </div>
        </div>
      ) : null}

      {error ? (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : null}
      {notice ? (
        <p role="status" className="text-xs text-muted-foreground">
          {notice}
        </p>
      ) : null}
      {skills.length === 0 ? (
        <p className="text-xs text-muted-foreground">
          {t("还没有全局共享技能。")}
        </p>
      ) : (
        <ul className="space-y-2">
          {skills.map((skill) => (
            <li
              key={skill}
              className="flex items-center justify-between gap-2 rounded border border-border p-2"
            >
              <span className="font-mono text-xs">{skill}</span>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  aria-label={t("复制全局技能 {name} 到工作区", {
                    name: skill,
                  })}
                  disabled={busy !== null || !workspace.trim()}
                  onClick={() => void copyToWorkspace(skill)}
                  className="rounded border border-border px-2 py-1 text-xs disabled:opacity-50"
                >
                  {t("复制到工作区")}
                </button>
                <button
                  type="button"
                  aria-label={t("编辑全局技能 {name}", { name: skill })}
                  disabled={busy !== null}
                  onClick={() => void openEdit(skill)}
                  className="rounded border border-border px-2 py-1 text-xs disabled:opacity-50"
                >
                  {t("编辑")}
                </button>
                <button
                  type="button"
                  aria-label={t("删除全局技能 {name}", { name: skill })}
                  disabled={busy !== null}
                  onClick={() => void deleteSkill(skill)}
                  className="rounded border border-border px-2 py-1 text-xs text-destructive disabled:opacity-50"
                >
                  {t("删除")}
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
