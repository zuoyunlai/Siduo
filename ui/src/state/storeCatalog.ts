import type { ListSessionsResponse } from "@agentclientprotocol/sdk/unstable";
import type {
  AcpConnection,
  AgentMention,
  ContextReport,
  ToolListItem,
} from "../acp/connection";
import type { CapabilityId } from "../backendCapabilities";
import { errorMessage } from "../errors";
import { translate } from "../i18n";
import {
  createNativeSkill,
  deleteNativeSkill,
  exportNativeSkillWithFiles,
  importNativeSkills,
  listNativeSkills,
  nativeSkillScope,
  updateNativeSkill,
} from "../nativeSkills";
import { listGooseSkillLayers } from "../gooseSkills";
import type { GooseApp } from "../apps";
import type { RecipeEntry } from "../recipes";
import {
  deleteNativeApp,
  exportNativeApp,
  gooseAppToHtml,
  hostAppsMigrated,
  hostAppsAvailable,
  importNativeApp,
  listNativeApps,
  markHostAppsMigrated,
  mergeHostAndGooseApps,
} from "../nativeApps";
import {
  deleteHostRecipe,
  hostRecipesMigrated,
  hostRecipesAvailable,
  listHostRecipes,
  markHostRecipesMigrated,
  mergeHostAndGooseRecipes,
  parseRecipeHost,
  recipeToYamlHost,
  saveHostRecipe,
} from "../nativeRecipes";
import { filterUserInvocableCommands, type SkillEntry } from "../skills";
import type { SlashCommand } from "../slashCommands";
import type { AppState } from "./store";

type CatalogKey =
  | "listSchedules"
  | "createSchedule"
  | "updateSchedule"
  | "deleteSchedule"
  | "pauseSchedule"
  | "unpauseSchedule"
  | "runScheduleNow"
  | "listScheduleSessions"
  | "listRecipes"
  | "saveRecipe"
  | "decodeRecipe"
  | "parseRecipe"
  | "encodeRecipe"
  | "recipeToYaml"
  | "deleteRecipe"
  | "listExtensions"
  | "setExtensionEnabled"
  | "addExtension"
  | "removeExtension"
  | "listSkills"
  | "listSkillLayers"
  | "createSkill"
  | "updateSkill"
  | "deleteSkill"
  | "exportSkill"
  | "importSkill"
  | "listApps"
  | "importApp"
  | "exportApp"
  | "deleteApp"
  | "listSlashCommands"
  | "listTools"
  | "listAgentMentions"
  | "loadContextReport"
  | "setToolPermissions";

interface CatalogDeps {
  ensureConnection: () => Promise<AcpConnection>;
  gooseAction: <T>(
    family: CapabilityId | null,
    label: string,
    call: () => Promise<T>,
  ) => Promise<T>;
  gooseOptional: <T>(
    family: CapabilityId | null,
    fallback: T,
    call: () => Promise<T>,
  ) => Promise<T>;
  get: () => Pick<AppState, "workspace" | "currentId" | "backendStatus">;
  set: (partial: Partial<AppState>) => void;
}

export function createCatalogActions(deps: CatalogDeps): Pick<AppState, CatalogKey> {
  const { ensureConnection, gooseAction, gooseOptional, get, set } = deps;

  // The Host library is the single canonical catalog once available. The
  // first catalog call copies legacy goose entries into Host; on failure the
  // call falls back to the merged view and the marker stays unset so the next
  // call retries. A single in-flight attempt avoids duplicate imports.
  let recipeMigration: Promise<boolean> | null = null;
  let appMigration: Promise<boolean> | null = null;

  async function readGooseRecipes(): Promise<RecipeEntry[]> {
    const conn = await ensureConnection();
    if (!conn.listRecipes) return [];
    return gooseOptional<RecipeEntry[]>("recipes", [], () => conn.listRecipes!());
  }

  async function migrateRecipesToHost(): Promise<boolean> {
    try {
      const gooseRecipes = await readGooseRecipes();
      const known = new Set((await listHostRecipes()).map((entry) => entry.id));
      for (const entry of gooseRecipes) {
        if (known.has(entry.id)) continue;
        // host_recipe_save only accepts an explicit id for an existing file,
        // so goose-only recipes are created without one (id from the title).
        const saved = await saveHostRecipe(entry.recipe);
        known.add(saved?.id ?? entry.id);
      }
      markHostRecipesMigrated();
      return true;
    } catch {
      return false;
    }
  }

  async function ensureRecipesMigration(): Promise<boolean> {
    if (hostRecipesMigrated()) return true;
    recipeMigration ??= migrateRecipesToHost().finally(() => {
      recipeMigration = null;
    });
    return recipeMigration;
  }

  async function readGooseApps(): Promise<GooseApp[]> {
    const conn = await ensureConnection();
    if (!conn.listApps) return [];
    return gooseOptional<GooseApp[]>("apps", [], () => conn.listApps!());
  }

  async function migrateAppsToHost(): Promise<boolean> {
    try {
      const gooseApps = await readGooseApps();
      const known = new Set(
        (await listNativeApps()).map((app) => app.name.toLowerCase()),
      );
      for (const app of gooseApps) {
        const key = app.name.toLowerCase();
        if (known.has(key)) continue;
        const html = gooseAppToHtml(app);
        if (html === null) continue;
        const imported = await importNativeApp(html);
        known.add(imported.name.toLowerCase());
      }
      markHostAppsMigrated();
      return true;
    } catch {
      return false;
    }
  }

  async function ensureAppsMigration(): Promise<boolean> {
    if (hostAppsMigrated()) return true;
    appMigration ??= migrateAppsToHost().finally(() => {
      appMigration = null;
    });
    return appMigration;
  }

  return {
    async listSchedules() {
      const conn = await ensureConnection();
      if (!conn.listSchedules) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      return gooseAction("schedules", translate("定时计划"), () => conn.listSchedules!());
    },

    async createSchedule(input) {
      const conn = await ensureConnection();
      if (!conn.createSchedule) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      await gooseAction("schedules", translate("定时计划"), () =>
        conn.createSchedule!(input),
      );
    },

    async updateSchedule(id, cron) {
      const conn = await ensureConnection();
      if (!conn.updateSchedule) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      await gooseAction("schedules", translate("定时计划"), () =>
        conn.updateSchedule!(id, cron),
      );
    },

    async deleteSchedule(id) {
      const conn = await ensureConnection();
      if (!conn.deleteSchedule) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      await gooseAction("schedules", translate("定时计划"), () =>
        conn.deleteSchedule!(id),
      );
    },

    async pauseSchedule(id) {
      const conn = await ensureConnection();
      if (!conn.pauseSchedule) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      await gooseAction("schedules", translate("定时计划"), () => conn.pauseSchedule!(id));
    },

    async unpauseSchedule(id) {
      const conn = await ensureConnection();
      if (!conn.unpauseSchedule) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      await gooseAction("schedules", translate("定时计划"), () =>
        conn.unpauseSchedule!(id),
      );
    },

    async runScheduleNow(id) {
      const conn = await ensureConnection();
      if (!conn.runScheduleNow) {
        throw new Error(translate("当前后端不支持定时计划"));
      }
      return gooseAction("schedules", translate("定时计划"), () =>
        conn.runScheduleNow!(id),
      );
    },

    async listScheduleSessions(id, limit = 5) {
      const conn = await ensureConnection();
      if (!conn.listScheduleSessions) {
        return [];
      }
      const result = await gooseOptional<ListSessionsResponse>(
        "schedules",
        { sessions: [] },
        async () => conn.listScheduleSessions!(id, limit),
      );
      return result.sessions ?? [];
    },

    async listRecipes() {
      if (hostRecipesAvailable()) {
        const migrated = await ensureRecipesMigration();
        const hostRecipes = await listHostRecipes();
        if (migrated) {
          return hostRecipes.map((entry) => ({ ...entry, hostManaged: true }));
        }
        // Migration failed: keep goose entries visible for this call and
        // retry on the next one.
        const collectGoose = async () => {
          try {
            return await readGooseRecipes();
          } catch {
            // The Host library stays usable without a live backend connection.
            return [];
          }
        };
        return mergeHostAndGooseRecipes(hostRecipes, await collectGoose());
      }
      const conn = await ensureConnection();
      if (!conn.listRecipes) {
        throw new Error(translate("当前后端不支持配方"));
      }
      return gooseAction("recipes", translate("配方"), () => conn.listRecipes!());
    },

    async saveRecipe(recipe, id) {
      if (hostRecipesAvailable()) {
        await ensureRecipesMigration();
        const saved = await saveHostRecipe(recipe, id);
        return saved.id;
      }
      const conn = await ensureConnection();
      if (!conn.saveRecipe) {
        throw new Error(translate("当前后端不支持配方"));
      }
      const saved = await gooseAction("recipes", translate("配方"), () =>
        conn.saveRecipe!(recipe, id),
      );
      return saved.id;
    },

    async decodeRecipe(deeplink) {
      const conn = await ensureConnection();
      if (!conn.decodeRecipe) {
        throw new Error(translate("当前后端不支持配方"));
      }
      return gooseAction("recipes", translate("配方"), () =>
        conn.decodeRecipe!(deeplink),
      );
    },

    async parseRecipe(content) {
      if (hostRecipesAvailable()) {
        return parseRecipeHost(content);
      }
      const conn = await ensureConnection();
      if (!conn.parseRecipe) {
        throw new Error(translate("当前后端不支持配方"));
      }
      return gooseAction("recipes", translate("配方"), () => conn.parseRecipe!(content));
    },

    async encodeRecipe(recipe) {
      const conn = await ensureConnection();
      if (!conn.encodeRecipe) {
        throw new Error(translate("当前后端不支持配方"));
      }
      return gooseAction("recipes", translate("配方"), () => conn.encodeRecipe!(recipe));
    },

    async recipeToYaml(recipe) {
      if (hostRecipesAvailable()) {
        return recipeToYamlHost(recipe);
      }
      const conn = await ensureConnection();
      if (!conn.recipeToYaml) {
        throw new Error(translate("当前后端不支持配方"));
      }
      return gooseAction("recipes", translate("配方"), () => conn.recipeToYaml!(recipe));
    },

    async deleteRecipe(id) {
      if (hostRecipesAvailable()) {
        await ensureRecipesMigration();
        const deleted = await deleteHostRecipe(id);
        if (deleted) return;
        throw new Error(translate("配方 “{id}” 不存在", { id }));
      }
      const conn = await ensureConnection();
      if (!conn.deleteRecipe) {
        throw new Error(translate("当前后端不支持配方"));
      }
      await gooseAction("recipes", translate("配方"), () => conn.deleteRecipe!(id));
    },

    async listExtensions() {
      const conn = await ensureConnection();
      if (!conn.listExtensions) {
        throw new Error(translate("当前后端不支持扩展管理"));
      }
      return gooseAction("extensions", translate("扩展管理"), () => conn.listExtensions!());
    },

    async setExtensionEnabled(configKey, enabled) {
      const conn = await ensureConnection();
      if (!conn.setExtensionEnabled) {
        throw new Error(translate("当前后端不支持扩展管理"));
      }
      await gooseAction("extensions", translate("扩展管理"), () =>
        conn.setExtensionEnabled!(configKey, enabled),
      );
    },

    async addExtension(extension, enabled) {
      const conn = await ensureConnection();
      if (!conn.addExtension) {
        throw new Error(translate("当前后端不支持扩展管理"));
      }
      await gooseAction("extensions", translate("扩展管理"), () =>
        conn.addExtension!(extension, enabled),
      );
    },

    async removeExtension(configKey) {
      const conn = await ensureConnection();
      if (!conn.removeExtension) {
        throw new Error(translate("当前后端不支持扩展管理"));
      }
      await gooseAction("extensions", translate("扩展管理"), () =>
        conn.removeExtension!(configKey),
      );
    },

    async listSkills() {
      const workspace = get().workspace;
      const scope = await nativeSkillScope(workspace);
      if (scope?.preset === "goose") {
        const conn = await ensureConnection();
        const layers = await listGooseSkillLayers(conn, workspace);
        return layers.filter((entry) => entry.properties?.shadowed !== true);
      }
      if (scope) {
        const entries = await listNativeSkills(workspace);
        return entries.filter(
          (entry) => entry.properties?.shadowed !== true,
        );
      }
      const conn = await ensureConnection();
      if (!conn.listSkills) {
        throw new Error(translate("当前后端不支持技能"));
      }
      return gooseAction("skills", translate("技能"), () =>
        conn.listSkills!(workspace),
      );
    },

    async listSkillLayers() {
      const workspace = get().workspace;
      const scope = await nativeSkillScope(workspace);
      if (scope?.preset === "goose") {
        const conn = await ensureConnection();
        return listGooseSkillLayers(conn, workspace);
      }
      if (scope) {
        return listNativeSkills(workspace);
      }
      const conn = await ensureConnection();
      // One request: layered list preferred, plain list as the older fallback.
      return gooseAction("skills", translate("技能"), async () => {
        if (conn.listSkillLayers) {
          return conn.listSkillLayers(workspace);
        }
        if (conn.listSkills) {
          return conn.listSkills(workspace);
        }
        throw new Error(translate("当前后端不支持技能"));
      });
    },

    async createSkill(input) {
      const workspace = get().workspace;
      if (await nativeSkillScope(workspace)) {
        await createNativeSkill(workspace, input);
        return;
      }
      const conn = await ensureConnection();
      if (!conn.createSkill) {
        throw new Error(translate("当前后端不支持技能"));
      }
      await gooseAction("skills", translate("技能"), () => conn.createSkill!(input, workspace));
    },

    async updateSkill(entry, input) {
      const workspace = get().workspace;
      const scope = await nativeSkillScope(workspace);
      if (scope && (scope.preset !== "goose" || entry.hostManaged)) {
        await updateNativeSkill(workspace, entry, input);
        return;
      }
      const conn = await ensureConnection();
      if (!conn.updateSkill) {
        throw new Error(translate("当前后端不支持技能"));
      }
      await gooseAction("skills", translate("技能"), () => conn.updateSkill!(entry, input));
    },

    async deleteSkill(entry) {
      const workspace = get().workspace;
      const scope = await nativeSkillScope(workspace);
      if (scope && (scope.preset !== "goose" || entry.hostManaged)) {
        await deleteNativeSkill(workspace, entry);
        return;
      }
      const conn = await ensureConnection();
      if (!conn.deleteSkill) {
        throw new Error(translate("当前后端不支持技能"));
      }
      await gooseAction("skills", translate("技能"), () => conn.deleteSkill!(entry));
    },

    async exportSkill(entry) {
      const workspace = get().workspace;
      const scope = await nativeSkillScope(workspace);
      if (scope && (scope.preset !== "goose" || entry.hostManaged)) {
        return exportNativeSkillWithFiles(workspace, entry);
      }
      const conn = await ensureConnection();
      if (!conn.exportSkill) {
        throw new Error(translate("当前后端不支持技能"));
      }
      return gooseAction("skills", translate("技能"), () => conn.exportSkill!(entry));
    },

    async importSkill(data, global, options) {
      const workspace = get().workspace;
      if (await nativeSkillScope(workspace)) {
        return importNativeSkills(
          workspace,
          data,
          global,
          options?.allowRiskyProperties === true,
        );
      }
      const conn = await ensureConnection();
      if (!conn.importSkill) {
        throw new Error(translate("当前后端不支持技能"));
      }
      const imported = await gooseAction("skills", translate("技能"), () =>
        conn.importSkill!(data, workspace, global),
      );
      return imported;
    },

    async listApps() {
      if (hostAppsAvailable()) {
        const migrated = await ensureAppsMigration();
        const hostApps = await listNativeApps();
        if (migrated) {
          return hostApps.map((app) => ({ ...app, hostManaged: true }));
        }
        // Migration failed: keep goose entries visible for this call and
        // retry on the next one.
        const collectGoose = async (): Promise<GooseApp[]> => {
          try {
            return await readGooseApps();
          } catch {
            // The Host library stays usable without a live backend connection.
            return [];
          }
        };
        return mergeHostAndGooseApps(hostApps, await collectGoose());
      }
      const conn = await ensureConnection();
      if (!conn.listApps) {
        throw new Error(translate("当前后端不支持应用"));
      }
      return gooseAction("apps", translate("应用"), () => conn.listApps!());
    },

    async importApp(html) {
      if (hostAppsAvailable()) {
        await ensureAppsMigration();
        const result = await importNativeApp(html);
        return result.name;
      }
      const conn = await ensureConnection();
      if (!conn.importApp) {
        throw new Error(translate("当前后端不支持应用"));
      }
      const result = await gooseAction("apps", translate("应用"), () =>
        conn.importApp!(html),
      );
      return result.name;
    },

    async exportApp(name) {
      if (hostAppsAvailable()) {
        await ensureAppsMigration();
        const html = await exportNativeApp(name);
        if (html !== null) return html;
        throw new Error(translate("应用 “{name}” 不存在", { name }));
      }
      const conn = await ensureConnection();
      if (!conn.exportApp) {
        throw new Error(translate("当前后端不支持应用"));
      }
      return gooseAction("apps", translate("应用"), () => conn.exportApp!(name));
    },

    async deleteApp(name) {
      if (hostAppsAvailable()) {
        await ensureAppsMigration();
        const deleted = await deleteNativeApp(name);
        if (deleted) return;
        throw new Error(translate("应用 “{name}” 不存在", { name }));
      }
      const conn = await ensureConnection();
      if (!conn.deleteApp) {
        throw new Error(translate("当前后端不支持应用"));
      }
      await gooseAction("apps", translate("应用"), () => conn.deleteApp!(name));
    },

    async listSlashCommands() {
      const conn = await ensureConnection();
      const protocol =
        conn.sessionAvailableCommands?.(get().currentId ?? undefined) ?? [];
      let commands = protocol;
      if (conn.listSlashCommands) {
        const rpc = await gooseOptional<SlashCommand[]>(null, [], () =>
          conn.listSlashCommands!(get().workspace, get().currentId ?? undefined),
        );
        if (rpc.length > 0) commands = rpc;
      }
      try {
        if (!conn.listSkills) return commands;
        try {
          const skills = await gooseOptional<SkillEntry[] | null>(
            "skills",
            null,
            () => conn.listSkills!(get().workspace),
          );
          if (!skills) return commands;
          return filterUserInvocableCommands(commands, skills);
        } catch {
          return commands;
        }
      } catch {
        return [];
      }
    },

    async listTools(sessionId) {
      try {
        const conn = await ensureConnection();
        if (!conn.listTools) return [];
        return await gooseOptional<ToolListItem[]>("tools", [], () =>
          conn.listTools!(sessionId),
        );
      } catch (error) {
        set({ error: errorMessage(error) });
        return [];
      }
    },

    async listAgentMentions(options) {
      try {
        const conn = await ensureConnection();
        if (!conn.listAgentMentions) return [];
        return await gooseOptional<AgentMention[]>(null, [], () =>
          conn.listAgentMentions!(options),
        );
      } catch {
        return [];
      }
    },

    async loadContextReport(sessionId) {
      const id = sessionId ?? get().currentId;
      if (!id) return;
      try {
        const conn = await ensureConnection();
        if (!conn.getContextReport) return;
        const report = await gooseOptional<ContextReport | undefined>(
          "contextReport",
          undefined,
          () => conn.getContextReport!(id),
        );
        if (!report) return;
        if (get().currentId === id) set({ contextReport: report });
      } catch {
        // The status bar keeps showing the usage number when the report fails.
      }
    },

    async setToolPermissions(entries) {
      try {
        // `always_allow` is the backend's own persistent approval cache. Only
        // the bundled sidecar belongs to this host; on any other backend
        // (including a stdio `goose acp`) the grant would outlive the host's
        // adjudication and later calls would never reach the approval dialog.
        const status = get().backendStatus;
        if (status && status.kind !== "bundled") return;
        const conn = await ensureConnection();
        if (!conn.setToolPermissions) return;
        const applied = await gooseOptional<boolean>("tools", false, async () => {
          await conn.setToolPermissions!(entries);
          return true;
        });
        if (!applied) return;
        set({ notice: translate("工具权限已更新") });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },
  };
}
