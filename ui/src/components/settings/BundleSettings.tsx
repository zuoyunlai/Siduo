import { useState } from "react";
import { errorText as errorMessage } from "../../errors";
import { invoke } from "@tauri-apps/api/core";
import { getPlatformCapabilities } from "../../platform/policy";
import { Package, Upload } from "lucide-react";
import { useCapability } from "../../backendCapabilities";
import { skillPageDisabled } from "../../nativeSkills";
import { useNativeSkillScope } from "../../useNativeSkillScope";
import { useT } from "../../i18n";
import { useAppStore } from "../../state/store";
import {
  bundleManifest,
  parseBundle,
  parseCatalog,
  recipeBundleItem,
  skillBundleItem,
  verifyBundle,
  type CatalogBundle,
  type CatalogManifest,
  type BundleItem,
} from "../../bundles";
import { recordRecipeImport } from "../../recipeSources";
import { recordSkillLocks } from "../../skillsLock";
import { riskySkillProperties, type SkillEntry } from "../../skills";
import { confirmDialog } from "../ConfirmDialog";
import { UnsupportedNotice } from "../UnsupportedNotice";

interface BundlePreviewItem {
  kind: "skill" | "recipe";
  name: string;
  description: string;
  riskyFields: string[];
}

interface BundlePreview {
  text: string;
  name: string;
  title: string;
  items: BundlePreviewItem[];
}

function skillPreviewDescription(data: string): string {
  try {
    const parsed: unknown = JSON.parse(data);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const description = (parsed as { description?: unknown }).description;
      if (typeof description === "string") return description.trim();
    }
  } catch {
    // Malformed payload is reported by verify/import.
  }
  return "";
}

export function BundleSettings() {
  const t = useT();
  const listSkills = useAppStore((state) => state.listSkills);
  const exportSkill = useAppStore((state) => state.exportSkill);
  const importSkill = useAppStore((state) => state.importSkill);
  const listRecipes = useAppStore((state) => state.listRecipes);
  const saveRecipe = useAppStore((state) => state.saveRecipe);
  const workspace = useAppStore((state) => state.workspace);
  const native = useNativeSkillScope(workspace);
  const disabled = skillPageDisabled(useCapability("skills"), native);

  const [name, setName] = useState("team");
  const [title, setTitle] = useState(() => t("团队集合包"));
  const [description, setDescription] = useState("");
  const [bundleText, setBundleText] = useState("");
  const [importText, setImportText] = useState("");
  const [globalSkills, setGlobalSkills] = useState(false);
  const [busy, setBusy] = useState(false);
  const [catalogUrl, setCatalogUrl] = useState("");
  const [catalog, setCatalog] = useState<CatalogManifest | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<BundlePreview | null>(null);

  async function exportBundle() {
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      const items: BundleItem[] = [];
      const failures: string[] = [];
      for (const skill of await listSkills()) {
        if (!skill.writable) continue;
        try {
          const exported = await exportSkill(skill);
          items.push(await skillBundleItem(skill.name, exported.json));
        } catch (skillError) {
          failures.push(`${skill.name}: ${errorMessage(skillError)}`);
        }
      }
      try {
        for (const entry of await listRecipes()) {
          items.push(await recipeBundleItem(entry.recipe.title, entry.recipe));
        }
      } catch {
        // Recipes are a goose-native asset. A backend with Host-managed skills
        // can still export/import a skills-only bundle.
      }
      if (items.length === 0) {
        setError(
          failures.length > 0
            ? t("没有可导出的技能或配方：{failures}", {
                failures: failures.join("；"),
              })
            : t("没有可导出的技能或配方"),
        );
        return;
      }
      setBundleText(
        JSON.stringify(
          bundleManifest({ name: name.trim(), title: title.trim(), description }, items),
          null,
          2,
        ),
      );
      setMessage(
        t("已生成集合包（{count} 个条目）", { count: items.length }),
      );
      if (failures.length > 0) {
        setError(
          t("部分技能未能导出：{failures}", {
            failures: failures.join("；"),
          }),
        );
      }
    } catch (exportError) {
      setError(errorMessage(exportError));
    } finally {
      setBusy(false);
    }
  }

  async function buildPreview(text: string): Promise<BundlePreview> {
    const bundle = parseBundle(text);
    await verifyBundle(bundle);
    return {
      text,
      name: bundle.name,
      title: bundle.title,
      items: bundle.items.map((item) =>
        item.kind === "skill"
          ? {
              kind: "skill",
              name: item.name,
              description: skillPreviewDescription(item.data),
              riskyFields: riskySkillProperties(item.data),
            }
          : {
              kind: "recipe",
              name: item.name,
              description: item.recipe.description ?? "",
              riskyFields: [],
            },
      ),
    };
  }

  async function previewBundle() {
    if (!importText.trim()) return;
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      setPreview(await buildPreview(importText));
    } catch (previewError) {
      setPreview(null);
      setError(errorMessage(previewError));
    } finally {
      setBusy(false);
    }
  }

  async function confirmPreview() {
    if (!preview) return;
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      const applied = await importBundleText(preview.text);
      if (applied) setPreview(null);
    } catch (importError) {
      setError(errorMessage(importError));
    } finally {
      setBusy(false);
    }
  }

  async function importBundleText(text: string): Promise<boolean> {
    const bundle = parseBundle(text);
    await verifyBundle(bundle);
    const riskyFields = bundle.items.flatMap((item) =>
      item.kind === "skill"
        ? riskySkillProperties(item.data).map(
            (field) => `${item.name}: ${field}`,
          )
        : [],
    );
    if (riskyFields.length > 0) {
      const confirmed = await confirmDialog({
        title: t("导入集合包包含可执行 frontmatter 字段：{fields}", {
          fields: riskyFields.join("；"),
        }),
        description: t(
          "这些字段可能在技能加载时执行命令或扩大工具权限。确认仅导入你信任的来源。",
        ),
        confirmLabel: t("确认"),
        destructive: true,
      });
      if (!confirmed) return false;
    }
    let skills = 0;
    let recipes = 0;
    const failures: string[] = [];
    const importedSkills: SkillEntry[] = [];
    for (const item of bundle.items) {
      try {
        if (item.kind === "skill") {
          const fields = riskySkillProperties(item.data);
          const entries =
            fields.length > 0
              ? await importSkill(item.data, globalSkills, {
                  allowRiskyProperties: true,
                })
              : await importSkill(item.data, globalSkills);
          importedSkills.push(...entries);
          skills += entries.length;
        } else {
          const id = await saveRecipe(item.recipe);
          recipes += 1;
          try {
            await recordRecipeImport(
              id,
              item.recipe,
              `bundle:${bundle.name}`,
              "content",
            );
          } catch {
            // The recipe is imported; provenance failure must not undo it.
          }
        }
      } catch (itemError) {
        failures.push(`${item.name}: ${errorMessage(itemError)}`);
      }
    }
    if (workspace && importedSkills.length > 0) {
      try {
        await recordSkillLocks(
          workspace,
          importedSkills,
          `bundle:${bundle.name}`,
        );
      } catch {
        // The skills are imported; lock failure must not undo them.
      }
    }
    setMessage(
      t("已导入集合包：{skills} 个技能，{recipes} 个配方", {
        skills,
        recipes,
      }),
    );
    if (failures.length > 0) {
      setError(t("部分条目导入失败：{failures}", { failures: failures.join("；") }));
    }
    return true;
  }

  async function importBundle() {
    await previewBundle();
  }

  async function loadCatalog() {
    if (!catalogUrl.trim()) return;
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      const text = await invoke<string>("fetch_remote_text", {
        url: catalogUrl.trim(),
      });
      setCatalog(parseCatalog(text));
    } catch (catalogError) {
      setError(errorMessage(catalogError));
    } finally {
      setBusy(false);
    }
  }

  async function importFromCatalog(entry: CatalogBundle) {
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      const text = await invoke<string>("fetch_remote_text", {
        url: entry.url,
      });
      setImportText(text);
      setPreview(await buildPreview(text));
    } catch (importError) {
      setPreview(null);
      setError(errorMessage(importError));
    } finally {
      setBusy(false);
    }
  }

  if (disabled) {
    return (
      <div className="space-y-4">
        <div>
          <h3 className="flex items-center gap-2 text-sm font-medium">
            <Package className="h-4 w-4 text-muted-foreground" />
            {t("集合包")}
          </h3>
          <p className="mt-1 text-xs text-muted-foreground">
            {t(
              "集合包把技能与配方打成一个带哈希的 JSON；导入时逐个校验哈希。集合包未签名，只代表内容未被改动。",
            )}
          </p>
        </div>
        <UnsupportedNotice capability="skills" />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div>
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <Package className="h-4 w-4 text-muted-foreground" />
          {t("集合包")}
        </h3>
        <p className="mt-1 text-xs text-muted-foreground">
          {t(
            "集合包把技能与配方打成一个带哈希的 JSON；导入时逐个校验哈希。集合包未签名，只代表内容未被改动。",
          )}
        </p>
      </div>

      <div className="space-y-2 rounded-md border border-border bg-background/60 p-3">
        <p className="text-sm font-medium">{t("导出集合包")}</p>
        <div className="grid gap-2 md:grid-cols-2">
          <input
            aria-label={t("集合包名称")}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="team"
            className="rounded-md border border-input bg-background p-2 text-sm"
          />
          <input
            aria-label={t("集合包标题")}
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            placeholder={t("团队集合包")}
            className="rounded-md border border-input bg-background p-2 text-sm"
          />
        </div>
        <input
          aria-label={t("集合包描述")}
          value={description}
          onChange={(event) => setDescription(event.target.value)}
          placeholder={t("可选描述")}
          className="w-full rounded-md border border-input bg-background p-2 text-sm"
        />
        <button
          type="button"
          onClick={() => void exportBundle()}
          disabled={busy || !name.trim() || !title.trim()}
          className="rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground disabled:opacity-50"
        >
          {busy ? t("处理中…") : t("导出全部技能与配方")}
        </button>
        {bundleText ? (
          <textarea
            aria-label={t("集合包 JSON")}
            value={bundleText}
            readOnly
            rows={8}
            className="w-full resize-y rounded-md border border-input bg-background p-2 font-mono text-xs"
          />
        ) : null}
      </div>

      <div className="space-y-2 rounded-md border border-border bg-background/60 p-3">
        <p className="text-sm font-medium">{t("导入集合包")}</p>
        <textarea
          aria-label={t("导入集合包 JSON")}
          value={importText}
          onChange={(event) => {
            setImportText(event.target.value);
            setPreview(null);
          }}
          rows={7}
          className="w-full resize-y rounded-md border border-input bg-background p-2 font-mono text-xs"
        />
        {preview ? (
          <div className="space-y-2 rounded border border-border p-2 text-xs">
            <p className="font-medium">{t("导入预览")}</p>
            <p className="text-muted-foreground">
              {t("共 {skills} 个技能、{recipes} 个配方；目标：{scope}", {
                skills: preview.items.filter((item) => item.kind === "skill")
                  .length,
                recipes: preview.items.filter((item) => item.kind === "recipe")
                  .length,
                scope: globalSkills ? t("全局") : t("当前工作区"),
              })}
            </p>
            <ul className="space-y-1">
              {preview.items.map((item, index) => (
                <li
                  key={`${item.kind}:${item.name}:${index}`}
                  className="rounded border border-border px-2 py-1"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                      {t(item.kind === "skill" ? "技能" : "配方")}
                    </span>
                    <span className="font-mono">{item.name}</span>
                  </div>
                  {item.description ? (
                    <p className="mt-0.5 text-muted-foreground">
                      {item.description}
                    </p>
                  ) : null}
                  {item.riskyFields.length > 0 ? (
                    <p className="mt-0.5 text-warning">
                      {t("可执行 frontmatter：{fields}", {
                        fields: item.riskyFields.join(", "),
                      })}
                    </p>
                  ) : null}
                </li>
              ))}
            </ul>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={() => setPreview(null)}
                className="rounded border border-border px-2 py-1 text-xs disabled:opacity-50"
              >
                {t("取消")}
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void confirmPreview()}
                className="rounded bg-primary px-2 py-1 text-xs text-primary-foreground disabled:opacity-50"
              >
                {t("确认导入")}
              </button>
            </div>
          </div>
        ) : null}
        <label className="flex items-center gap-2 text-xs">
          <input
            type="checkbox"
            checked={globalSkills}
            onChange={(event) => setGlobalSkills(event.target.checked)}
          />
          {t("技能导入到全局")}
        </label>
        <button
          type="button"
          onClick={() => void importBundle()}
          disabled={busy || !importText.trim()}
          className="flex items-center gap-1.5 rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
        >
          <Upload className="h-4 w-4" />
          {t("校验并导入")}
        </button>
      </div>

      {getPlatformCapabilities().desktop ? (
      <div className="space-y-2 rounded-md border border-border bg-background/60 p-3">
        <p className="text-sm font-medium">{t("从 catalog 导入")}</p>
        <div className="flex gap-2">
          <input
            aria-label={t("Catalog 地址")}
            value={catalogUrl}
            onChange={(event) => setCatalogUrl(event.target.value)}
            placeholder="https://example.com/catalog.json"
            className="min-w-0 flex-1 rounded-md border border-input bg-background p-2 text-xs"
          />
          <button
            type="button"
            onClick={() => void loadCatalog()}
            disabled={busy || !catalogUrl.trim()}
            className="shrink-0 rounded-md border border-border px-3 py-1.5 text-sm disabled:opacity-50"
          >
            {t("加载 catalog")}
          </button>
        </div>
        {catalog ? (
          <ul className="space-y-2">
            {catalog.bundles.map((entry) => (
              <li
                key={entry.name}
                className="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-2 text-sm"
              >
                <span className="min-w-0">
                  <span className="block truncate font-medium">
                    {entry.title}
                  </span>
                  {entry.description ? (
                    <span className="block truncate text-xs text-muted-foreground">
                      {entry.description}
                    </span>
                  ) : null}
                </span>
                <button
                  type="button"
                  onClick={() => void importFromCatalog(entry)}
                  disabled={busy}
                  className="shrink-0 rounded-md border border-border px-2 py-1 text-xs disabled:opacity-50"
                >
                  {t("导入")}
                </button>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
      ) : null}

      {error ? (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      ) : null}
      {message ? (
        <p className="text-sm text-muted-foreground">{message}</p>
      ) : null}
    </div>
  );
}
