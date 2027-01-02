import type { Page } from "@playwright/test";
import { FAKE_AGENT_WS_URL } from "./ports.mjs";

/**
 * Minimal mocked desktop IPC for Host asset/extension settings e2e
 * (FR-018). ACP still rides the real fake agent over WebSocket; only the
 * Tauri command surface is mocked here.
 */
export interface DesktopMockOptions {
  acpUrl?: string;
  workspace?: string;
  section?: string;
  apps?: Array<Record<string, unknown>>;
  recipes?: Array<Record<string, unknown>>;
  hostSchedules?: Array<Record<string, unknown>>;
  agents?: Array<Record<string, unknown>>;
  hooks?: Array<Record<string, unknown>>;
  mcpRegistry?: { version: number; entries: Array<Record<string, unknown>> };
  mcpGrants?: { version: number; grants: Array<Record<string, unknown>> };
}

/** Records every invoke in `window.__mock.calls`; events are emitted in-page. */
export async function mockDesktop(
  page: Page,
  options: DesktopMockOptions = {},
): Promise<void> {
  await page.addInitScript(
    ({ acpUrl, initial }) => {
      const clone = (value: unknown) =>
        value === undefined ? undefined : JSON.parse(JSON.stringify(value));
      const state: any = {
        activeId: "bundled",
        workspace: initial.workspace ?? "C:\\",
        calls: [] as Array<{ command: string; args: any }>,
        callbacks: {} as Record<number, (message: any) => void>,
        nextCallbackId: 1,
        eventHandlers: {} as Record<string, number[]>,
        eventSeq: 1,
        apps: clone(initial.apps ?? []),
        recipes: clone(initial.recipes ?? []),
        recipeSeq: 0,
        hostSchedules: clone(initial.hostSchedules ?? []),
        agents: clone(initial.agents ?? []),
        hooks: clone(initial.hooks ?? []),
        threads: [] as any[],
        mcpRegistry: clone(
          initial.mcpRegistry ?? { version: 1, entries: [] },
        ),
        mcpGrants: clone(
          initial.mcpGrants ?? { version: 1, grants: [] },
        ),
        providers: [
          {
            id: "siduo-deepseek",
            file: "deepseek.json",
            displayName: "DeepSeek",
            baseUrl: "https://api.deepseek.com/v1/chat/completions",
            apiKeyEnv: "DEEPSEEK_API_KEY",
            keyAccount: "deepseek",
            builtin: true,
            hasKey: true,
            models: [{ name: "deepseek-flash", context_limit: 1048576 }],
            timeoutSeconds: 600,
            maxRetries: 3,
            preservesThinking: true,
            requiresAuth: true,
          },
          {
            id: "siduo-glm",
            file: "glm.json",
            displayName: "GLM",
            baseUrl: "https://open.bigmodel.cn/api/paas/v4/chat/completions",
            apiKeyEnv: "ZHIPU_API_KEY",
            keyAccount: "glm",
            builtin: true,
            hasKey: true,
            models: [{ name: "glm-4.5", context_limit: 131072 }],
            timeoutSeconds: 600,
            maxRetries: 3,
            preservesThinking: true,
            requiresAuth: true,
          },
        ] as any[],
        defaultModel: {
          providerId: "siduo-deepseek",
          modelId: "deepseek-flash",
        } as any,
      };
      state.emit = (event: string, payload: unknown) => {
        for (const id of state.eventHandlers[event] ?? []) {
          state.callbacks[id]?.({ event, id, payload });
        }
      };
      (window as any).__mock = state;

      const backendList = () => ({
        version: 1,
        activeId: state.activeId,
        profiles: [
          {
            id: "bundled",
            name: "goose",
            transport: { kind: "bundled" },
            trustedHash: null,
            builtin: true,
            trusted: true,
            providerConfig: true,
          },
          {
            id: "claude-code",
            name: "Claude Code",
            transport: { kind: "bundled" },
            trustedHash: null,
            // The real `backend_list` reports trust per entry; pickers and
            // fan-out only offer trusted profiles.
            trusted: true,
          },
          {
            id: "codex",
            name: "Codex",
            transport: { kind: "bundled" },
            trustedHash: null,
            trusted: true,
          },
        ],
      });

      (window as any).__TAURI_INTERNALS__ = {
        metadata: {
          currentWindow: { label: "main" },
          currentWebview: { label: "main" },
        },
        transformCallback: (callback: (message: any) => void) => {
          const id = state.nextCallbackId;
          state.nextCallbackId += 1;
          state.callbacks[id] = callback;
          return id;
        },
        unregisterCallback: () => {},
        convertFileSrc: (path: string) => path,
        invoke: async (command: string, args: any = {}) => {
          state.calls.push({ command, args: clone(args) });
          switch (command) {
            case "bootstrap":
              return {
                acpUrl,
                token: "test-token",
                cwd: state.workspace,
                backendId: state.activeId,
                backendKind: "bundled",
                workspaceScope: "local",
                generation: 1,
                incarnation: 1,
                liveness: "live",
              };
            case "plugin:event|listen": {
              const list = state.eventHandlers[args.event] ?? [];
              list.push(args.handler);
              state.eventHandlers[args.event] = list;
              return state.eventSeq++;
            }
            case "plugin:event|unlisten":
              return null;
            case "backend_status":
              return {
                state: "ready",
                activeId: state.activeId,
                kind: "bundled",
                generation: 1,
                incarnation: 1,
                liveness: "live",
              };
            case "backend_list":
              return backendList();
            case "backend_select":
              state.activeId = args.id;
              return backendList();
            case "backend_set_default":
              state.activeId = args.id;
              return backendList();
            case "backend_runtime_ensure":
              return {
                acpUrl,
                token: "test-token",
                cwd: state.workspace,
                backendId: args.profileId,
                backendKind: "bundled",
                workspaceScope: "local",
                generation: 1,
                incarnation: 1,
                liveness: "live",
              };
            case "backend_runtime_stop":
            case "backend_discover":
              return command === "backend_discover" ? [] : null;
            case "workspace_trust_status":
              return "trusted";
            case "list_workspace_trust":
              return [];
            case "thread_list":
              return { version: 1, threads: clone(state.threads) };
            case "thread_upsert": {
              const index = state.threads.findIndex(
                (thread: any) => thread.threadId === args.thread.threadId,
              );
              if (index >= 0) state.threads[index] = args.thread;
              else state.threads.push(args.thread);
              return { version: 1, threads: clone(state.threads) };
            }
            case "thread_set_binding":
              return { version: 1, threads: clone(state.threads) };
            case "thread_delete":
              state.threads = state.threads.filter(
                (thread: any) => thread.threadId !== args.threadId,
              );
              return { version: 1, threads: clone(state.threads) };
            case "orchestration_list":
              return { tasks: [], dispatches: [], messages: [], gates: [] };
            case "local_control_status":
              return { enabled: false };
            case "remote_status":
              return { state: "idle", profileId: null, error: null };
            case "workspace_git_branch":
              return null;
            case "workspace_git_worktrees":
              return [];
            case "get_redaction_rules":
            case "draft_list":
            case "list_workspace_dir":
            case "terminal_list":
              return [];
            case "read_app_store":
              return "null";
            case "read_recipe_sources":
              return "{}";
            case "has_typesafe_key":
              return true;
            case "read_voice_settings":
              return {};
            case "snapshot_usage":
              return { files: 0, bytes: 0 };
            case "pairing_status":
              return { running: false };
            case "list_model_providers":
              return clone(state.providers);
            case "list_invalid_model_providers":
              return [];
            case "get_default_model":
              return clone(state.defaultModel);
            case "set_default_model":
              state.defaultModel = {
                providerId: args.providerId,
                modelId: args.modelId ?? null,
              };
              return undefined;
            case "save_model_provider": {
              const provider = args.provider ?? {};
              const existing = state.providers.find(
                (item: any) =>
                  item.file === provider.originalFile || item.id === provider.id,
              );
              const saved = {
                id: provider.id,
                file: provider.originalFile ?? `${provider.id}.json`,
                displayName: provider.displayName,
                baseUrl: provider.baseUrl,
                apiKeyEnv: provider.apiKeyEnv,
                keyAccount: provider.id,
                builtin: false,
                hasKey: existing?.hasKey ?? false,
                models: (provider.models ?? []).map((model: any) => ({
                  name: model.name,
                  context_limit: model.context_limit ?? null,
                  thinking_preservation_format:
                    model.thinking_preservation_format ?? null,
                })),
                timeoutSeconds: provider.timeoutSeconds ?? null,
                maxRetries: provider.maxRetries ?? null,
                initialRetryIntervalMs: provider.initialRetryIntervalMs ?? null,
                maxRetryIntervalMs: provider.maxRetryIntervalMs ?? null,
                preservesThinking: provider.preservesThinking ?? null,
                requiresAuth: provider.requiresAuth ?? true,
              };
              state.providers = existing
                ? state.providers.map((item: any) =>
                    item === existing ? saved : item,
                  )
                : [...state.providers, saved];
              return undefined;
            }
            case "set_model_provider_key": {
              state.providers = state.providers.map((item: any) =>
                item.id === args.id || item.file === args.file
                  ? { ...item, hasKey: true }
                  : item,
              );
              return undefined;
            }
            case "clear_model_provider_key": {
              state.providers = state.providers.map((item: any) =>
                item.id === args.id || item.file === args.file
                  ? { ...item, hasKey: false }
                  : item,
              );
              return undefined;
            }
            case "delete_model_provider": {
              state.providers = state.providers.filter(
                (item: any) =>
                  !(item.id === args.id || item.file === args.file),
              );
              return undefined;
            }
            case "test_model_provider_connection":
              return {
                ok: true,
                latencyMs: 5,
                status: 200,
                errorKind: null,
                modelCount: 1,
              };
            case "fetch_provider_models":
              return [];
            case "restart_backend":
              return null;
            case "native_app_list":
              return clone(state.apps);
            case "native_app_import": {
              const html = typeof args.html === "string" ? args.html : "";
              const title = /<title[^>]*>([^<]*)<\/title>/i.exec(html);
              const name =
                (title?.[1] ?? "").trim() || "imported-app";
              state.apps = state.apps.filter((app: any) => app.name !== name);
              state.apps.push({
                uri: `native://${name}`,
                name,
                description: "Imported app",
                deletable: true,
                text: html,
              });
              return { name, message: "已导入" };
            }
            case "native_app_export": {
              const app = state.apps.find((item: any) => item.name === args.name);
              return (
                app?.text ??
                `<html><body>${String(args.name ?? "")}</body></html>`
              );
            }
            case "native_app_delete": {
              const before = state.apps.length;
              state.apps = state.apps.filter((app: any) => app.name !== args.name);
              return state.apps.length < before;
            }
            case "host_recipe_list":
              return clone(state.recipes);
            case "host_recipe_save": {
              let id = args.id;
              if (!id) {
                state.recipeSeq += 1;
                id = `recipe-${state.recipeSeq}`;
              }
              const entry = {
                id,
                recipe: args.recipe,
                file_path: `${state.workspace}recipes\\${id}.yaml`,
                last_modified: new Date().toISOString(),
                hostManaged: true,
              };
              const index = state.recipes.findIndex(
                (item: any) => item.id === id,
              );
              if (index >= 0) state.recipes[index] = entry;
              else state.recipes.push(entry);
              return { id, message: "已保存配方" };
            }
            case "host_recipe_delete": {
              const before = state.recipes.length;
              state.recipes = state.recipes.filter(
                (item: any) => item.id !== args.id,
              );
              return state.recipes.length < before;
            }
            case "host_schedule_list":
              return clone(state.hostSchedules);
            case "host_schedule_save": {
              const id = args.id ?? "new-plan";
              const existing = state.hostSchedules.find(
                (plan: any) => plan.id === id,
              );
              const plan = {
                id,
                name: args.name,
                prompt: args.prompt,
                workspace: args.workspace,
                backendId: args.backendId ?? null,
                kind: args.kind,
                paused: existing?.paused ?? false,
                createdAt: existing?.createdAt ?? 1_000,
                lastRunAt: existing?.lastRunAt ?? null,
                lastRunDay: existing?.lastRunDay ?? null,
                claimId: existing?.claimId ?? null,
                claimedAt: existing?.claimedAt ?? null,
              };
              if (existing) Object.assign(existing, plan);
              else state.hostSchedules.push(plan);
              return { id, message: "已保存 Host 计划" };
            }
            case "host_schedule_set_paused": {
              const plan = state.hostSchedules.find(
                (item: any) => item.id === args.id,
              );
              if (plan) plan.paused = Boolean(args.paused);
              return null;
            }
            case "host_schedule_run_now": {
              const plan = state.hostSchedules.find(
                (item: any) => item.id === args.id,
              );
              const claimed = {
                ...(plan ?? {
                  id: args.id,
                  name: args.id,
                  prompt: "做点事",
                  workspace: state.workspace,
                  backendId: null,
                  kind: { type: "interval", minutes: 30 },
                  paused: false,
                  createdAt: 1_000,
                }),
                claimId: "claim-1",
                claimedAt: Math.floor(Date.now() / 1000),
              };
              if (plan) {
                plan.claimId = claimed.claimId;
                plan.claimedAt = claimed.claimedAt;
              }
              // Matches the Rust command: claim the plan, emit the same
              // `host-schedule-due` event the scheduler tick uses, return it.
              setTimeout(() => state.emit("host-schedule-due", [claimed]), 0);
              return clone(claimed);
            }
            case "host_schedule_confirm_run": {
              const plan = state.hostSchedules.find(
                (item: any) => item.id === args.id,
              );
              const confirmed =
                Boolean(plan) &&
                plan.claimId === args.claimId;
              if (confirmed) {
                plan.claimId = null;
                plan.claimedAt = null;
                plan.lastRunAt = Math.floor(Date.now() / 1000);
              }
              return confirmed;
            }
            case "host_schedule_release_run":
              return true;
            case "list_claude_agents":
              return clone(state.agents);
            case "native_agent_create": {
              const input = args.input ?? {};
              const path = `${state.workspace}\\.claude\\agents\\agent-${
                state.agents.length + 1
              }.md`;
              const agent = {
                ...input,
                tools: Array.isArray(input.tools) ? input.tools : [],
                disallowedTools: [],
                skills: [],
                memory: null,
                permissionMode: null,
                background: false,
                isolation: null,
                color: null,
                global: Boolean(input.global),
                path,
              };
              state.agents.push(agent);
              return clone(agent);
            }
            case "native_agent_update": {
              const index = state.agents.findIndex(
                (agent: any) => agent.path === args.path,
              );
              if (index < 0) return null;
              state.agents[index] = {
                ...state.agents[index],
                ...args.input,
                global: args.global ?? state.agents[index].global,
                path: args.path,
              };
              return clone(state.agents[index]);
            }
            case "native_agent_delete": {
              const before = state.agents.length;
              state.agents = state.agents.filter(
                (agent: any) => agent.path !== args.path,
              );
              return state.agents.length < before;
            }
            case "list_hooks":
              return clone(state.hooks);
            case "native_hook_add": {
              state.hooks.push({
                source: "项目",
                event: args.event,
                ...(args.matcher ? { matcher: args.matcher } : {}),
                kind: "command",
                detail: args.command,
                command: args.command,
              });
              return null;
            }
            case "native_hook_delete": {
              const before = state.hooks.length;
              state.hooks = state.hooks.filter(
                (hook: any) =>
                  !(
                    hook.source === "项目" &&
                    hook.event === args.event &&
                    (hook.matcher ?? null) === (args.matcher ?? null) &&
                    hook.command === args.command
                  ),
              );
              return state.hooks.length < before;
            }
            case "mcp_registry_list":
              return clone(state.mcpRegistry);
            case "mcp_grants_list":
              return clone(state.mcpGrants);
            default:
              return null;
          }
        },
      };
      (window as any).isTauri = true;
      (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
        unregisterListener: () => {},
      };
      localStorage.setItem(
        "siduo.hostAppMigration",
        JSON.stringify({ version: 1, value: { migrated: true } }),
      );
      localStorage.setItem(
        "siduo.hostRecipeMigration",
        JSON.stringify({ version: 1, value: { migrated: true } }),
      );
      if (initial.section) {
        localStorage.setItem(
          "siduo.settingsSection",
          JSON.stringify({ version: 1, value: initial.section }),
        );
      }
      localStorage.setItem(
        "siduo.onboarding",
        JSON.stringify({
          version: 1,
          value: {
            shown: true,
            guideShownVersion: "2026-12-v1",
            setupShownVersion: "2026-12-v1",
          },
        }),
      );
    },
    { acpUrl: options.acpUrl ?? FAKE_AGENT_WS_URL, initial: options },
  );
}
