import { expect, test, type Page } from "@playwright/test";
import { mockDesktop } from "./desktop-ipc";
import { BRIDGE_AGENT_WS_URL } from "./ports.mjs";

const WORKSPACE = "C:\\";

type RecordedCall = { command: string; args: any };

async function recordedCalls(page: Page): Promise<RecordedCall[]> {
  return page.evaluate(
    () => ((window as any).__mock.calls ?? []) as RecordedCall[],
  );
}

async function callsOf(
  page: Page,
  command: string,
): Promise<RecordedCall[]> {
  return (await recordedCalls(page)).filter(
    (call) => call.command === command,
  );
}

async function openSettings(page: Page, sectionLabel: string) {
  await page.getByRole("button", { name: /^设置 \(/ }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  await expect(
    dialog.getByRole("button", { name: sectionLabel, exact: true }),
  ).toBeVisible();
  return dialog;
}

const clockApp = {
  uri: "ui://apps/clock",
  name: "Clock",
  description: "A simple clock",
  deletable: false,
};

const notesApp = {
  uri: "ui://apps/notes",
  name: "Notes",
  description: "Quick notes",
  deletable: true,
  text: "<html><body>notes</body></html>",
};

const codeRecipe = {
  id: "code-review",
  recipe: {
    version: "1.0.0",
    title: "代码审查",
    description: "审查最近的改动",
    instructions: "检查 {{path}}",
  },
  file_path: "C:\\recipes\\code-review.yaml",
  last_modified: "2026-12-04T00:00:00Z",
  schedule_cron: null,
  slash_command: "review",
};

const hostPlan = {
  id: "daily-check",
  name: "每日检查",
  prompt: "检查今天的改动",
  workspace: WORKSPACE,
  backendId: null,
  kind: { type: "daily", time: "08:30" },
  paused: false,
  createdAt: 1_000,
};

const codeAgent = {
  name: "代码审查",
  description: "审查最近改动",
  content: "检查变更",
  model: "claude-sonnet",
  tools: ["read"],
  disallowedTools: [],
  skills: [],
  memory: null,
  permissionMode: null,
  background: false,
  isolation: null,
  color: null,
  global: false,
  path: "C:\\work\\.claude\\agents\\review.md",
};

const docsAgent = {
  name: "文档整理",
  description: "整理文档",
  content: "整理",
  model: null,
  tools: [],
  disallowedTools: [],
  skills: [],
  memory: null,
  permissionMode: null,
  background: false,
  isolation: null,
  color: null,
  global: true,
  path: "C:\\Users\\me\\.claude\\agents\\docs.md",
};

const projectHook = {
  source: "项目",
  event: "PreToolUse",
  matcher: "Bash",
  kind: "command",
  detail: "echo check",
  command: "echo check",
};

const userHook = {
  source: "用户",
  event: "SessionStart",
  kind: "prompt",
  detail: "say hi",
};

test.describe("host assets and extension settings (mocked desktop IPC + fake agent)", () => {
  test("host apps: list, import, export and delete round trip", async ({
    page,
  }) => {
    await mockDesktop(page, {
      section: "apps",
      workspace: WORKSPACE,
      apps: [clockApp, notesApp],
    });
    await page.goto("/");
    const dialog = await openSettings(page, "应用");
    await expect(dialog.getByText("Clock", { exact: true })).toBeVisible();
    await expect(dialog.getByText("Notes", { exact: true })).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_app_list")).length)
      .toBeGreaterThan(0);

    // Import through the settings form + confirmation dialog.
    await dialog.getByRole("button", { name: "导入应用" }).click();
    const html =
      "<html><head><title>imported-app</title></head><body>hello</body></html>";
    await dialog.getByLabel("应用 HTML", { exact: true }).fill(html);
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    const importConfirm = page.getByRole("dialog", {
      name: "导入的应用会在沙箱中运行脚本并可能访问网络。继续导入吗？",
    });
    await expect(importConfirm).toBeVisible();
    await importConfirm.getByRole("button", { name: "确认" }).click();
    await expect(dialog.getByText("已导入应用“imported-app”")).toBeVisible();
    await expect(
      dialog.getByText("imported-app", { exact: true }),
    ).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_app_import")).length)
      .toBe(1);
    expect((await callsOf(page, "native_app_import"))[0].args).toEqual({
      html,
    });

    // Export calls the Host command and writes the returned HTML to the workspace.
    await dialog
      .getByRole("button", { name: "导出 imported-app" })
      .click();
    await expect(dialog.getByText("已导出到 imported-app.html")).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_app_export")).length)
      .toBe(1);
    expect((await callsOf(page, "native_app_export"))[0].args).toEqual({
      name: "imported-app",
    });
    await expect
      .poll(async () => (await callsOf(page, "write_workspace_file")).length)
      .toBe(1);
    const exportedFile = (await callsOf(page, "write_workspace_file"))[0];
    expect(exportedFile.args).toMatchObject({
      workspace: WORKSPACE,
      relative: "imported-app.html",
    });
    expect(exportedFile.args.content).toContain("<title>imported-app</title>");

    // Delete goes through the themed confirmation dialog and refreshes the list.
    await dialog
      .getByRole("button", { name: "删除 imported-app" })
      .click();
    const deleteConfirm = page.getByRole("dialog", {
      name: "删除应用“imported-app”？",
    });
    await expect(deleteConfirm).toBeVisible();
    await deleteConfirm.getByRole("button", { name: "删除" }).click();
    await expect(dialog.getByText("已删除应用“imported-app”")).toBeVisible();
    await expect(
      dialog.getByText("imported-app", { exact: true }),
    ).toHaveCount(0);
    await expect
      .poll(async () => (await callsOf(page, "native_app_delete")).length)
      .toBe(1);
    expect((await callsOf(page, "native_app_delete"))[0].args).toEqual({
      name: "imported-app",
    });
  });

  test("host recipes: list, save and delete round trip", async ({ page }) => {
    await mockDesktop(page, {
      section: "recipes",
      workspace: WORKSPACE,
      recipes: [codeRecipe],
    });
    await page.goto("/");
    const dialog = await openSettings(page, "配方");
    await expect(dialog.getByText("代码审查", { exact: true })).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "host_recipe_list")).length)
      .toBeGreaterThan(0);

    await dialog.getByRole("button", { name: "新建配方" }).click();
    await dialog.getByLabel("配方标题", { exact: true }).fill("发布说明");
    await dialog
      .getByLabel("配方描述", { exact: true })
      .fill("生成发布说明");
    await dialog
      .getByLabel("配方指令", { exact: true })
      .fill("根据提交记录生成发布说明");
    await dialog.getByRole("button", { name: "保存配方" }).click();
    await expect(dialog.getByText("配方已保存")).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "host_recipe_save")).length)
      .toBe(1);
    const saveCall = (await callsOf(page, "host_recipe_save"))[0];
    expect(saveCall.args.recipe).toMatchObject({
      version: "1.0.0",
      title: "发布说明",
      description: "生成发布说明",
      instructions: "根据提交记录生成发布说明",
    });
    expect(saveCall.args.id).toBeUndefined();
    await expect(
      dialog.getByRole("button", { name: "删除 发布说明" }),
    ).toBeVisible();

    await dialog.getByRole("button", { name: "删除 发布说明" }).click();
    const deleteConfirm = page.getByRole("dialog", {
      name: "删除配方“发布说明”？",
    });
    await expect(deleteConfirm).toBeVisible();
    await deleteConfirm.getByRole("button", { name: "删除" }).click();
    await expect(
      dialog.getByText("已删除配方“发布说明”"),
    ).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "host_recipe_delete")).length)
      .toBe(1);
    expect((await callsOf(page, "host_recipe_delete"))[0].args).toEqual({
      id: "recipe-1",
    });
    await expect(
      dialog.getByRole("button", { name: "删除 发布说明" }),
    ).toHaveCount(0);
    await expect
      .poll(async () => (await callsOf(page, "host_recipe_list")).length)
      .toBeGreaterThanOrEqual(3);
  });

  test("host schedules: list, save, pause toggle and run-now confirmation", async ({
    page,
  }) => {
    await mockDesktop(page, {
      section: "schedules",
      workspace: WORKSPACE,
      hostSchedules: [hostPlan],
    });
    await page.goto("/");
    const dialog = await openSettings(page, "定时计划");
    await expect(dialog.getByText("每日检查", { exact: true })).toBeVisible();
    await expect(
      dialog.getByRole("heading", { name: "Host 计划（跨后端）" }),
    ).toBeVisible();

    // Save a new Host plan.
    await dialog.getByLabel("计划名称", { exact: true }).fill("新计划");
    await dialog.getByLabel("提示词", { exact: true }).fill("做点事");
    await dialog.getByRole("button", { name: "保存 Host 计划" }).click();
    await expect
      .poll(async () => (await callsOf(page, "host_schedule_save")).length)
      .toBe(1);
    expect((await callsOf(page, "host_schedule_save"))[0].args).toEqual({
      name: "新计划",
      prompt: "做点事",
      workspace: WORKSPACE,
      backendId: null,
      kind: { type: "interval", minutes: 30 },
      id: null,
    });
    await expect(dialog.getByText("已保存 Host 计划")).toBeVisible();
    await expect(dialog.getByText("新计划", { exact: true })).toBeVisible();

    // Pause then resume the plan; both calls carry the flipped state.
    await dialog.getByRole("button", { name: "暂停 每日检查" }).click();
    await expect
      .poll(
        async () => (await callsOf(page, "host_schedule_set_paused")).length,
      )
      .toBe(1);
    expect(
      (await callsOf(page, "host_schedule_set_paused"))[0].args,
    ).toEqual({ id: "daily-check", paused: true });
    await expect(
      dialog.getByRole("button", { name: "恢复 每日检查" }),
    ).toBeVisible();
    await dialog.getByRole("button", { name: "恢复 每日检查" }).click();
    await expect
      .poll(
        async () => (await callsOf(page, "host_schedule_set_paused")).length,
      )
      .toBe(2);
    expect(
      (await callsOf(page, "host_schedule_set_paused"))[1].args,
    ).toEqual({ id: "daily-check", paused: false });
    await expect(
      dialog.getByRole("button", { name: "暂停 每日检查" }),
    ).toBeVisible();

    // Run now: the Host claims the plan and dispatches it on the same
    // `host-schedule-due` event the scheduler uses; the UI runs the prompt in a
    // session and then confirms the claim id.
    await expect
      .poll(async () =>
        page.evaluate(
          () =>
            ((window as any).__mock.eventHandlers["host-schedule-due"] ?? [])
              .length,
        ),
      )
      .toBeGreaterThan(0);
    await dialog.getByRole("button", { name: "立即执行 每日检查" }).click();
    await expect
      .poll(async () => (await callsOf(page, "host_schedule_run_now")).length)
      .toBe(1);
    expect((await callsOf(page, "host_schedule_run_now"))[0].args).toEqual({
      id: "daily-check",
    });
    await expect
      .poll(
        async () => (await callsOf(page, "host_schedule_confirm_run")).length,
        { timeout: 10_000 },
      )
      .toBe(1);
    expect(
      (await callsOf(page, "host_schedule_confirm_run"))[0].args,
    ).toEqual({ id: "daily-check", claimId: "claim-1" });
    expect(await callsOf(page, "host_schedule_release_run")).toHaveLength(0);
  });

  test("host agents: list, create, edit and delete round trip", async ({
    page,
  }) => {
    await mockDesktop(page, {
      section: "subagents",
      workspace: WORKSPACE,
      agents: [codeAgent, docsAgent],
    });
    await page.goto("/");
    const dialog = await openSettings(page, "子代理");
    await expect(dialog.getByText("代码审查", { exact: true })).toBeVisible();
    await expect(dialog.getByText("文档整理", { exact: true })).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "list_claude_agents")).length)
      .toBeGreaterThan(0);
    expect((await callsOf(page, "list_claude_agents"))[0].args).toEqual({
      workspace: WORKSPACE,
    });

    await dialog.getByRole("button", { name: "新建代理" }).click();
    await dialog.getByLabel("代理名称", { exact: true }).fill("新代理");
    await dialog.getByLabel("代理描述", { exact: true }).fill("做点事");
    await dialog
      .getByLabel("代理指令内容", { exact: true })
      .fill("按步骤执行");
    await dialog
      .getByLabel("工具（逗号分隔，可选）", { exact: true })
      .fill("Read, Grep");
    await dialog.getByRole("button", { name: "保存代理" }).click();
    await expect(dialog.getByText("已保存代理“新代理”")).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_agent_create")).length)
      .toBe(1);
    expect((await callsOf(page, "native_agent_create"))[0].args).toEqual({
      workspace: WORKSPACE,
      input: {
        name: "新代理",
        description: "做点事",
        content: "按步骤执行",
        model: null,
        tools: ["Read", "Grep"],
        global: false,
      },
    });
    await expect(
      dialog.getByRole("button", { name: "编辑代理 新代理" }),
    ).toBeVisible();

    await dialog.getByRole("button", { name: "编辑代理 新代理" }).click();
    await dialog
      .getByLabel("代理描述", { exact: true })
      .fill("做点别的事");
    await dialog.getByRole("button", { name: "保存代理" }).click();
    await expect
      .poll(async () => (await callsOf(page, "native_agent_update")).length)
      .toBe(1);
    const updateCall = (await callsOf(page, "native_agent_update"))[0];
    expect(updateCall.args).toMatchObject({
      workspace: WORKSPACE,
      global: false,
      input: {
        name: "新代理",
        description: "做点别的事",
        content: "按步骤执行",
        model: null,
        tools: ["Read", "Grep"],
        global: false,
      },
    });
    expect(updateCall.args.path).toContain("agent-3.md");

    await dialog.getByRole("button", { name: "删除代理 新代理" }).click();
    const deleteConfirm = page.getByRole("dialog", {
      name: "删除代理“新代理”？",
    });
    await expect(deleteConfirm).toBeVisible();
    await deleteConfirm.getByRole("button", { name: "删除" }).click();
    await expect(dialog.getByText("已删除代理“新代理”")).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_agent_delete")).length)
      .toBe(1);
    const deleteCall = (await callsOf(page, "native_agent_delete"))[0];
    expect(deleteCall.args).toMatchObject({
      workspace: WORKSPACE,
      global: false,
    });
    expect(deleteCall.args.path).toContain("agent-3.md");
    await expect(
      dialog.getByRole("button", { name: "编辑代理 新代理" }),
    ).toHaveCount(0);
  });

  test("host hooks: list, add and delete round trip", async ({ page }) => {
    await mockDesktop(page, {
      section: "hooks",
      workspace: WORKSPACE,
      hooks: [projectHook, userHook],
    });
    await page.goto("/");
    const dialog = await openSettings(page, "Hooks");
    await expect(dialog.getByText("echo check", { exact: true })).toBeVisible();
    await expect(dialog.getByText("matcher: Bash")).toBeVisible();
    await expect(dialog.getByText("say hi", { exact: true })).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "list_hooks")).length)
      .toBeGreaterThan(0);
    expect((await callsOf(page, "list_hooks"))[0].args).toEqual({
      workspace: WORKSPACE,
    });

    await dialog
      .getByLabel("Matcher（可选）", { exact: true })
      .fill("Write");
    await dialog.getByLabel("Hook 命令", { exact: true }).fill("echo added");
    await dialog.getByRole("button", { name: "添加", exact: true }).click();
    await expect(dialog.getByText("已添加 Hook")).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_hook_add")).length)
      .toBe(1);
    expect((await callsOf(page, "native_hook_add"))[0].args).toEqual({
      workspace: WORKSPACE,
      event: "PreToolUse",
      matcher: "Write",
      command: "echo added",
    });
    await expect(
      dialog.getByRole("button", { name: "删除 Hook echo added" }),
    ).toBeVisible();

    await dialog
      .getByRole("button", { name: "删除 Hook echo added" })
      .click();
    await expect(dialog.getByText("已删除 Hook")).toBeVisible();
    await expect
      .poll(async () => (await callsOf(page, "native_hook_delete")).length)
      .toBe(1);
    expect((await callsOf(page, "native_hook_delete"))[0].args).toEqual({
      workspace: WORKSPACE,
      event: "PreToolUse",
      matcher: "Write",
      command: "echo added",
    });
    await expect(
      dialog.getByRole("button", { name: "删除 Hook echo added" }),
    ).toHaveCount(0);
  });

  test("extension settings show authorized MCP servers read-only on a non-goose backend", async ({
    page,
  }) => {
    await mockDesktop(page, {
      acpUrl: BRIDGE_AGENT_WS_URL,
      section: "extensions",
      workspace: WORKSPACE,
      mcpRegistry: {
        version: 1,
        entries: [
          {
            serverId: "s1",
            hostId: "local",
            name: "github",
            transport: "stdio",
            command: "npx",
            args: [],
            cwd: "",
            url: "",
            envNames: [],
            headerNames: [],
            workspaceOverrides: [],
            status: "ok",
            oauth: false,
            source: "manual",
          },
        ],
      },
      mcpGrants: {
        version: 1,
        grants: [
          {
            grantId: "g1",
            hostId: "local",
            backendId: "bundled",
            serverId: "s1",
            trustedHash: "h",
            state: "on",
          },
        ],
      },
    });
    await page.goto("/");
    const dialog = await openSettings(page, "扩展");
    await expect(
      dialog.getByText("当前后端不支持该功能"),
    ).toBeVisible({ timeout: 15_000 });
    await expect(
      dialog.getByText("当前后端的扩展（共享 MCP 注册表）"),
    ).toBeVisible();
    await expect(dialog.getByText("github", { exact: true })).toBeVisible();
    await expect(dialog.getByText("stdio", { exact: true })).toBeVisible();
    await expect(dialog.getByText("ok", { exact: true })).toBeVisible();

    // Read-only: no add/remove/toggle controls and no search/edit form.
    await expect(
      dialog.getByRole("button", { name: "添加扩展" }),
    ).toHaveCount(0);
    await expect(
      dialog.getByRole("button", { name: "移除 github" }),
    ).toHaveCount(0);
    await expect(
      dialog.getByRole("checkbox", { name: "启用 github" }),
    ).toHaveCount(0);
    await expect(dialog.getByLabel("搜索扩展…")).toHaveCount(0);
  });
});
