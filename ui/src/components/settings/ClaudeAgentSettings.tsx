import { useEffect, useState } from "react";
import { errorText as errorMessage } from "../../errors";
import { invoke } from "@tauri-apps/api/core";
import { Bot, Pencil, Plus, Trash2 } from "lucide-react";
import { getPlatformCapabilities } from "../../platform/policy";
import { logError } from "../../log";
import { useAppStore } from "../../state/store";
import { missingToolNames } from "../../toolCoverage";
import { useT } from "../../i18n";
import { useCapability } from "../../backendCapabilities";
import { confirmDialog } from "../ConfirmDialog";

interface ClaudeAgentInfo {
  name: string;
  description: string;
  content: string;
  model?: string | null;
  tools: string[];
  disallowedTools: string[];
  skills: string[];
  memory?: string | null;
  permissionMode?: string | null;
  background: boolean;
  isolation?: string | null;
  color?: string | null;
  global: boolean;
  path: string;
}

function Field({
  label,
  value,
}: {
  label: string;
  value: string;
}) {
  return (
    <span className="text-[11px] text-muted-foreground">
      {label}: {value}
    </span>
  );
}

export function ClaudeAgentSettings() {
  const t = useT();
  const workspace = useAppStore((state) => state.workspace);
  const currentId = useAppStore((state) => state.currentId);
  const listTools = useAppStore((state) => state.listTools);
  const toolsOff = useCapability("tools") === "off";
  const [agents, setAgents] = useState<ClaudeAgentInfo[]>([]);
  const [toolNames, setToolNames] = useState<Set<string> | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [editor, setEditor] = useState<
    { mode: "create" | "edit"; path?: string; global: boolean } | null
  >(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [model, setModel] = useState("");
  const [toolsText, setToolsText] = useState("");
  const [content, setContent] = useState("");
  const [saving, setSaving] = useState(false);

  const reloadAgents = () => {
    if (!workspace || !getPlatformCapabilities().desktop) {
      setLoaded(true);
      return;
    }
    setLoaded(false);
    setError(null);
    void invoke<ClaudeAgentInfo[]>("list_claude_agents", { workspace })
      .then((list) => {
        setAgents(Array.isArray(list) ? list : []);
        setLoaded(true);
      })
      .catch((loadError) => {
        logError("list-claude-agents", loadError);
        setAgents([]);
        setError(errorMessage(loadError));
        setLoaded(true);
      });
  };

  // `.claude/agents/` is read through a local Tauri command, so the agent list
  // stays available on every backend; only the tool-coverage column below
  // depends on the active session (`listTools`, goose extension).
  useEffect(() => {
    if (!getPlatformCapabilities().desktop) {
      setLoaded(true);
      setError(null);
      return;
    }
    if (!workspace) {
      setLoaded(true);
      setAgents([]);
      return;
    }
    reloadAgents();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [workspace]);

  function openCreate() {
    setEditor({ mode: "create", global: false });
    setName("");
    setDescription("");
    setModel("");
    setToolsText("");
    setContent("");
    setError(null);
    setMessage(null);
  }

  function openEdit(agent: ClaudeAgentInfo) {
    setEditor({ mode: "edit", path: agent.path, global: agent.global });
    setName(agent.name);
    setDescription(agent.description);
    setModel(agent.model ?? "");
    setToolsText(agent.tools.join(", "));
    setContent(agent.content ?? "");
    setError(null);
    setMessage(null);
  }

  async function saveAgent() {
    if (!editor || !workspace) return;
    const trimmedName = name.trim();
    const trimmedDescription = description.trim();
    if (!trimmedName || !trimmedDescription) {
      setError(t("代理名称和描述不能为空"));
      return;
    }
    const input = {
      name: trimmedName,
      description: trimmedDescription,
      content,
      model: model.trim() ? model.trim() : null,
      tools: toolsText
        .split(",")
        .map((tool) => tool.trim())
        .filter(Boolean),
      global: editor.global,
    };
    setSaving(true);
    setError(null);
    try {
      if (editor.mode === "create") {
        await invoke("native_agent_create", { workspace, input });
        setMessage(t("已保存代理“{name}”", { name: trimmedName }));
      } else {
        await invoke("native_agent_update", {
          workspace,
          path: editor.path,
          global: editor.global,
          input,
        });
        setMessage(t("已保存代理“{name}”", { name: trimmedName }));
      }
      setEditor(null);
      reloadAgents();
    } catch (saveError) {
      setError(errorMessage(saveError));
    } finally {
      setSaving(false);
    }
  }

  async function removeAgent(agent: ClaudeAgentInfo) {
    if (!workspace) return;
    if (
      !(await confirmDialog({
        title: t("删除代理“{name}”？", { name: agent.name }),
        confirmLabel: t("删除"),
        destructive: true,
      }))
    ) {
      return;
    }
    setError(null);
    try {
      await invoke("native_agent_delete", {
        workspace,
        path: agent.path,
        global: agent.global,
      });
      setMessage(t("已删除代理“{name}”", { name: agent.name }));
      reloadAgents();
    } catch (deleteError) {
      setError(errorMessage(deleteError));
    }
  }

  useEffect(() => {
    let cancelled = false;
    setToolNames(null);
    // The agent list is a Host file read and stays available on every backend.
    // Only the optional tool-coverage column depends on the goose tools family.
    if (toolsOff) return;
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
  }, [currentId, listTools, toolsOff]);

  const missingByAgent = new Map(
    agents.map((agent) => [
      agent.path,
      missingToolNames(agent.tools, toolNames),
    ]),
  );

  return (
    <div className="space-y-4">
      <div>
        <h3 className="flex items-center gap-2 text-sm font-medium">
          <Bot className="h-4 w-4 text-muted-foreground" />
          {t("子代理")}
        </h3>
        <p className="mt-1 text-xs text-muted-foreground">
          {t(
            "读取 .claude/agents/ 下的代理定义；修改文件后重新打开设置即可刷新。",
          )}
        </p>
      </div>

      {getPlatformCapabilities().desktop && workspace ? (
        <div className="flex items-center justify-between gap-2">
          <button
            type="button"
            onClick={openCreate}
            className="flex items-center gap-1.5 rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground"
          >
            <Plus className="h-4 w-4" />
            {t("新建代理")}
          </button>
          {message ? (
            <span className="text-xs text-muted-foreground">{message}</span>
          ) : null}
        </div>
      ) : null}

      {editor ? (
        <div className="space-y-2 rounded-lg border border-border bg-background/60 p-3">
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={t("代理名称")}
            aria-label={t("代理名称")}
            className="w-full rounded-md border border-input bg-background px-2 py-1.5 text-sm"
          />
          <input
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            placeholder={t("代理描述")}
            aria-label={t("代理描述")}
            className="w-full rounded-md border border-input bg-background px-2 py-1.5 text-sm"
          />
          <div className="flex flex-wrap gap-2">
            <input
              value={model}
              onChange={(event) => setModel(event.target.value)}
              placeholder={t("模型（可选）")}
              aria-label={t("模型（可选）")}
              className="w-48 rounded-md border border-input bg-background px-2 py-1.5 text-sm"
            />
            <input
              value={toolsText}
              onChange={(event) => setToolsText(event.target.value)}
              placeholder={t("工具（逗号分隔，可选）")}
              aria-label={t("工具（逗号分隔，可选）")}
              className="min-w-0 flex-1 rounded-md border border-input bg-background px-2 py-1.5 text-sm"
            />
          </div>
          <textarea
            value={content}
            onChange={(event) => setContent(event.target.value)}
            placeholder={t("代理指令内容")}
            aria-label={t("代理指令内容")}
            rows={5}
            className="w-full resize-y rounded-md border border-input bg-background p-2 text-sm"
          />
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setEditor(null)}
              className="rounded-md border border-border px-3 py-1 text-xs"
            >
              {t("取消")}
            </button>
            <button
              type="button"
              disabled={saving}
              onClick={() => void saveAgent()}
              className="rounded-md bg-primary px-3 py-1 text-xs text-primary-foreground disabled:opacity-50"
            >
              {saving ? t("保存中…") : t("保存代理")}
            </button>
          </div>
        </div>
      ) : null}

      {!getPlatformCapabilities().desktop ? (
        <p className="text-sm text-muted-foreground">
          {t("仅桌面版可读取代理定义。")}
        </p>
      ) : null}

      {error ? (
        <p role="alert" className="text-sm text-destructive">
          {t("无法读取代理定义：{message}", { message: error })}
        </p>
      ) : null}

      {loaded && !error && agents.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t("还没有代理定义。在 .claude/agents/ 下新建 <name>.md。")}
        </p>
      ) : null}

      {!loaded ? (
        <p className="text-xs text-muted-foreground">{t("加载中…")}</p>
      ) : null}

      <ul className="space-y-2">
        {agents.map((agent) => (
          <li
            key={agent.path}
            className="rounded-lg border border-border bg-background/60 px-3 py-2.5"
          >
            <div className="flex flex-wrap items-center gap-2">
            <span className="truncate text-sm font-medium">{agent.name}</span>
            <button
              type="button"
              aria-label={t("编辑代理 {name}", { name: agent.name })}
              onClick={() => openEdit(agent)}
              className="rounded border border-border p-1 text-muted-foreground hover:text-foreground"
            >
              <Pencil className="h-3 w-3" />
            </button>
            <button
              type="button"
              aria-label={t("删除代理 {name}", { name: agent.name })}
              onClick={() => void removeAgent(agent)}
              className="rounded border border-border p-1 text-destructive"
            >
              <Trash2 className="h-3 w-3" />
            </button>
              <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                {agent.global ? t("全局") : t("当前工作区")}
              </span>
              {agent.model ? (
                <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                  {agent.model}
                </span>
              ) : null}
              {agent.background ? (
                <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                  {t("后台运行")}
                </span>
              ) : null}
              {agent.isolation ? (
                <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                  {t("隔离")}: {agent.isolation}
                </span>
              ) : null}
            </div>
            {agent.description ? (
              <p className="mt-1 text-xs text-muted-foreground">
                {agent.description}
              </p>
            ) : null}
            <div className="mt-1 flex flex-wrap gap-x-3 gap-y-1">
              {agent.memory ? (
                <Field label={t("记忆")} value={agent.memory} />
              ) : null}
              {agent.permissionMode ? (
                <Field
                  label={t("权限模式")}
                  value={agent.permissionMode}
                />
              ) : null}
              {agent.tools.length > 0 ? (
                <Field label={t("工具")} value={agent.tools.join(", ")} />
              ) : null}
              {(missingByAgent.get(agent.path) ?? []).length > 0 ? (
                <span className="text-[11px] text-warning">
                  {t("工具不可用：{names}", {
                    names: (missingByAgent.get(agent.path) ?? []).join("、"),
                  })}
                </span>
              ) : null}
              {agent.skills.length > 0 ? (
                <Field
                  label={t("已预加载技能")}
                  value={agent.skills.join(", ")}
                />
              ) : null}
            </div>
            <p className="mt-1 truncate font-mono text-[10px] text-muted-foreground">
              {agent.path}
            </p>
          </li>
        ))}
      </ul>

      <p className="text-[11px] text-muted-foreground">
        {t(
          "已执行：model、skills 预加载、tools/disallowedTools、permissionMode、maxTurns、memory、isolation: worktree；background 在异步 delegate 下默认生效。",
        )}
      </p>
    </div>
  );
}
