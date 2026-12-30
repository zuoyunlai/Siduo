import { describe, expect, it } from "vitest";
import type { SessionNotification, SessionUpdate } from "@agentclientprotocol/sdk/unstable";
import {
  applyNativeSubagent,
  applyUpdate,
  interruptedMarker,
  subagentEventFromPayload,
  transcriptText,
  turnWithoutTextReply,
} from "./transcript";

function notification(update: SessionUpdate): SessionNotification {
  return { sessionId: "s1", update };
}

describe("applyUpdate", () => {
  it("keeps tool metadata for result extensions", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-meta",
        title: "shell",
        status: "pending",
        _meta: {
          goose: { toolCall: { toolName: "shell", extensionName: "developer" } },
          custom: { a: 1 },
        },
      } as SessionUpdate),
    );

    expect(items.find((item) => item.kind === "tool")).toMatchObject({
      kind: "tool",
      toolName: "shell",
      extensionName: "developer",
      meta: {
        goose: { toolCall: { toolName: "shell", extensionName: "developer" } },
        custom: { a: 1 },
      },
    });
  });

  it("builds a user, assistant and tool transcript in order", () => {
    let items = [] as ReturnType<typeof applyUpdate>;

    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "读取文件" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "你" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "好" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "shell",
        status: "pending",
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call_update",
        toolCallId: "tool-1",
        status: "completed",
        content: [
          {
            type: "content",
            content: { type: "text", text: "done" },
          },
        ],
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "世界" },
      }),
    );

    expect(items).toHaveLength(4);
    expect(items[0]).toMatchObject({ kind: "user", text: "读取文件" });
    expect(items[1]).toMatchObject({ kind: "assistant" });
    expect(transcriptText(items[1])).toBe("你好");
    expect(items[2]).toMatchObject({
      kind: "tool",
      toolCallId: "tool-1",
      status: "completed",
      output: "done",
    });
    expect(items[3]).toMatchObject({ kind: "assistant" });
    expect(transcriptText(items[3])).toBe("世界");
  });

  it("keeps assistant text after a tool call as a later item with its own message id", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "before" },
        _meta: { goose: { messageId: "m1" } },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "shell",
        status: "completed",
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "after" },
        _meta: { goose: { messageId: "m2" } },
      }),
    );

    expect(items.map((item) => item.kind)).toEqual([
      "assistant",
      "tool",
      "assistant",
    ]);
    expect(items[0]).toMatchObject({ text: "before", messageId: "m1" });
    expect(items[2]).toMatchObject({ text: "after", messageId: "m2" });
  });

  it("keeps adjacent no-id user messages separate when replaying history", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "第一句" },
      }),
      { replay: true },
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "第二句" },
      }),
      { replay: true },
    );

    expect(items).toHaveLength(2);
    expect(items.map((item) => (item.kind === "user" ? item.text : ""))).toEqual([
      "第一句",
      "第二句",
    ]);
  });

  it("does not duplicate an optimistic user item when the echo confirms it", () => {
    const items = applyUpdate(
      [{ kind: "user", id: "local", text: "你好", pendingEcho: true }],
      notification({
        sessionUpdate: "user_message_chunk",
        messageId: "m1",
        content: { type: "text", text: "你好" },
      }),
    );

    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "user",
      id: "local",
      text: "你好",
      messageId: "m1",
    });
  });

  it("captures goose message ids from chunks", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "hi" },
        _meta: { goose: { messageId: "m1", created: 123 } },
      }),
    );
    expect(items[0]).toMatchObject({
      kind: "assistant",
      messageId: "m1",
      created: 123,
    });
    expect(transcriptText(items[0])).toBe("hi");
  });

  it("keeps a single tool item when updates repeat", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "shell",
        status: "pending",
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "shell",
        status: "in_progress",
      }),
    );

    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ kind: "tool", status: "in_progress" });
  });

  it("keeps the ACP tool kind across tool updates", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "Read File",
        kind: "read",
        status: "pending",
      }),
    );
    expect(items[0]).toMatchObject({ kind: "tool", toolKind: "read" });

    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call_update",
        toolCallId: "tool-1",
        status: "completed",
        rawInput: { file_path: "src/index.ts" },
      }),
    );
    expect(items[0]).toMatchObject({
      kind: "tool",
      toolKind: "read",
      rawInput: { file_path: "src/index.ts" },
    });
  });

  it("collects structured diffs from tool updates", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "edit",
        status: "completed",
        content: [
          {
            type: "diff",
            path: "src/a.ts",
            oldText: "a",
            newText: "b",
          },
        ],
      }),
    );

    expect(items[0]).toMatchObject({
      kind: "tool",
      diffs: [{ path: "src/a.ts", oldText: "a", newText: "b" }],
    });
    expect((items[0] as { output?: string }).output).toBeUndefined();
  });

  it("keeps images and embedded resources on user messages", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: {
          type: "image",
          data: "AAAA",
          mimeType: "image/png",
          uri: "siduo://attachment/shot.png",
        },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "user_message_chunk",
        content: {
          type: "resource",
          resource: {
            uri: "siduo://attachment/notes.md",
            mimeType: "text/markdown",
            text: "# hi",
          },
        },
      }),
    );

    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "user",
      attachments: [
        {
          name: "shot.png",
          kind: "image",
          dataUrl: "data:image/png;base64,AAAA",
        },
        { name: "notes.md", kind: "text", text: "# hi" },
      ],
    });
  });

  it("restores a CRLF resource header attachment", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: {
          type: "text",
          text: "--- Resource: siduo://attachment/notes.md ---\r\n# hi\r\n---\r\n",
        },
      }),
    );
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "user",
      text: "",
      attachments: [{ name: "notes.md", kind: "text", text: "# hi" }],
    });
  });

  it("restores an attachment that was replayed as a resource header", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: {
          type: "text",
          text: "--- Resource: siduo://attachment/notes.md ---\n# hi\n---\n",
        },
      }),
    );

    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "user",
      text: "",
      attachments: [{ name: "notes.md", kind: "text", text: "# hi" }],
    });
  });

  it("keeps a structured tool outcome from meta", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "shell",
        status: "pending",
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call_update",
        toolCallId: "tool-1",
        status: "failed",
        _meta: {
          goose: {
            outcome: {
              code: "policy_denied",
              source: "command_policy",
              retryable: false,
            },
          },
        },
        content: [{ type: "content", content: { type: "text", text: "denied" } }],
      } as never),
    );

    expect(items[0]).toMatchObject({
      kind: "tool",
      outcome: {
        code: "policy_denied",
        source: "command_policy",
        retryable: false,
      },
    });
  });

  it("marks a trailing user prompt as interrupted", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "还没回答" },
      }),
    );

    expect(interruptedMarker(items)).toMatchObject({
      kind: "error",
      text: "上一轮回复在完成前中断",
    });
  });

  it("marks a turn whose last tool is still running", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "shell",
        status: "pending",
      }),
    );

    expect(interruptedMarker(items)).toMatchObject({ kind: "error" });
  });

  it("does not mark a completed reply", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "问题" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "回答" },
      }),
    );

    expect(interruptedMarker(items)).toBeNull();
    expect(interruptedMarker([])).toBeNull();
  });

  it("flags a turn that only thought and ran tools", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "继续" },
      }),
    );
    const userId = items[0].id;
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_thought_chunk",
        content: { type: "text", text: "先改文件" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "edit",
        status: "completed",
      }),
    );

    expect(turnWithoutTextReply(items, userId)).toBe(true);
  });

  it("does not flag a turn that produced assistant text", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "继续" },
      }),
    );
    const userId = items[0].id;
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "tool-1",
        title: "edit",
        status: "completed",
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "已完成修改" },
      }),
    );

    expect(turnWithoutTextReply(items, userId)).toBe(false);
  });

  it("ignores tools from another turn and empty turns", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "agent_thought_chunk",
        content: { type: "text", text: "旧思考" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "新问题" },
      }),
    );
    const userId = items.at(-1)!.id;

    expect(turnWithoutTextReply(items, userId)).toBe(false);
    expect(turnWithoutTextReply(items, "missing")).toBe(false);
  });

  it("starts a new user message when the message id changes", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "user_message_chunk",
        messageId: "m1",
        content: { type: "text", text: "第一句" },
      }),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "user_message_chunk",
        messageId: "m2",
        content: { type: "text", text: "插话" },
      }),
    );

    expect(items).toHaveLength(2);
    expect(items[1]).toMatchObject({ kind: "user", text: "插话" });
  });

  it("splits a steer from the optimistic prompt even without an id on it", () => {
    const items = applyUpdate(
      [{ kind: "user", id: "user-1", text: "hold" }],
      notification({
        sessionUpdate: "user_message_chunk",
        messageId: "steer-1",
        content: { type: "text", text: "insert this" },
      }),
      { forceNewUserMessage: true },
    );

    expect(items).toHaveLength(2);
    expect(items[1]).toMatchObject({
      kind: "user",
      text: "insert this",
      messageId: "steer-1",
    });
  });
});

describe("tool call metadata", () => {
  it("captures the goose tool name from tool calls", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "t1",
        title: "shell · ls",
        status: "pending",
        _meta: {
          goose: {
            toolCall: { toolName: "developer__shell", extensionName: "developer" },
          },
        },
      } as never),
    );

    expect(items[0]).toMatchObject({
      kind: "tool",
      toolName: "developer__shell",
      extensionName: "developer",
    });
  });

  it("captures subagent task progress from tool notifications", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "t1",
        title: "subagent · tasks",
        status: "in_progress",
        _meta: {
          toolNotification: {
            type: "message",
            params: {
              logger: "subagent:run",
              data: {
                type: "task_execution",
                subtype: "tasks_update",
                stats: {
                  total: 3,
                  pending: 0,
                  running: 1,
                  completed: 2,
                  failed: 0,
                },
                tasks: [
                  {
                    id: "a",
                    status: "Completed",
                    duration_secs: 1.5,
                    current_output: "done",
                    task_name: "scan",
                  },
                  {
                    id: "b",
                    status: "Running",
                    duration_secs: null,
                    current_output: "working",
                    task_name: "write",
                  },
                ],
              },
            },
          },
        },
      } as never),
    );

    expect(items[0]).toMatchObject({
      kind: "tool",
      subagent: {
        state: "running",
        total: 3,
        completed: 2,
        failed: 0,
        tasks: [
          {
            id: "a",
            name: "scan",
            status: "completed",
            durationSecs: 1.5,
          },
          {
            id: "b",
            name: "write",
            status: "running",
            output: "working",
          },
        ],
      },
    });
  });

  it("appends streamed line output to the matching subagent task", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "t1",
        title: "subagent · tasks",
        status: "in_progress",
        _meta: {
          toolNotification: {
            type: "message",
            params: {
              data: {
                type: "task_execution",
                subtype: "tasks_update",
                stats: {
                  total: 1,
                  pending: 0,
                  running: 1,
                  completed: 0,
                  failed: 0,
                },
                tasks: [
                  {
                    id: "a",
                    status: "Running",
                    current_output: "start",
                    task_name: "scan",
                  },
                ],
              },
            },
          },
        },
      } as never),
    );

    const line = (output: string) =>
      notification({
        sessionUpdate: "tool_call_update",
        toolCallId: "t1",
        _meta: {
          toolNotification: {
            type: "message",
            params: {
              data: {
                type: "task_execution",
                subtype: "line_output",
                task_id: "a",
                output,
              },
            },
          },
        },
      } as never);

    items = applyUpdate(items, line("first line"));
    items = applyUpdate(items, line("second line"));

    expect(items[0]).toMatchObject({
      kind: "tool",
      subagent: {
        tasks: [{ id: "a", output: "start\nfirst line\nsecond line" }],
      },
    });
  });

  it("merges the completion summary into existing subagent tasks", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "tool_call",
        toolCallId: "t1",
        title: "subagent · tasks",
        status: "in_progress",
        _meta: {
          toolNotification: {
            type: "message",
            params: {
              data: {
                type: "task_execution",
                subtype: "tasks_update",
                stats: {
                  total: 2,
                  pending: 0,
                  running: 1,
                  completed: 1,
                  failed: 0,
                },
                tasks: [
                  { id: "a", status: "Completed", task_name: "scan" },
                  { id: "b", status: "Running", task_name: "write" },
                ],
              },
            },
          },
        },
      } as never),
    );

    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "tool_call_update",
        toolCallId: "t1",
        _meta: {
          toolNotification: {
            type: "message",
            params: {
              data: {
                type: "task_execution",
                subtype: "tasks_complete",
                stats: {
                  total: 2,
                  completed: 1,
                  failed: 1,
                  success_rate: 50,
                },
                failed_tasks: [{ id: "b", name: "write", error: "boom" }],
              },
            },
          },
        },
      } as never),
    );

    expect(items[0]).toMatchObject({
      kind: "tool",
      subagent: {
        state: "complete",
        total: 2,
        completed: 1,
        failed: 1,
        successRate: 50,
        tasks: [
          { id: "a", name: "scan", status: "completed" },
          { id: "b", name: "write", status: "failed", error: "boom" },
        ],
      },
    });
  });

  it("parses native task payloads and applies them to tool items", () => {
    const event = subagentEventFromPayload({
      type: "task_execution",
      subtype: "tasks_update",
      stats: { total: 2, pending: 0, running: 1, completed: 1, failed: 0 },
      tasks: [
        { id: "a", status: "Completed", task_name: "scan" },
        { id: "b", status: "Running", task_name: "write" },
      ],
    });

    expect(event).toMatchObject({
      kind: "progress",
      progress: { total: 2, completed: 1, running: 1 },
    });

    const items = applyNativeSubagent([], "t1", event!);
    expect(items[0]).toMatchObject({
      kind: "tool",
      toolCallId: "t1",
      subagent: { total: 2, tasks: [{ id: "a" }, { id: "b" }] },
    });
  });
});

describe("tool raw input", () => {
  it("keeps rawInput across title updates", () => {
    let items = applyUpdate([], notification({
      sessionUpdate: "tool_call",
      toolCallId: "tool-1",
      title: "shell · echo hi",
      status: "pending",
      rawInput: { command: "echo hi", timeout_secs: 1 },
    } as SessionUpdate));
    expect(items[0]).toMatchObject({
      kind: "tool",
      rawInput: { command: "echo hi", timeout_secs: 1 },
    });

    items = applyUpdate(items, notification({
      sessionUpdate: "tool_call_update",
      toolCallId: "tool-1",
      title: "echoing a greeting",
    } as SessionUpdate));
    expect(items[0]).toMatchObject({
      title: "echoing a greeting",
      rawInput: { command: "echo hi", timeout_secs: 1 },
    });
  });
});

describe("plan updates", () => {
  const planEntries = (contents: string[]) =>
    contents.map((content) => ({
      content,
      priority: "high",
      status: "pending",
    }));

  it("replaces the legacy plan checklist wholesale", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "plan",
        entries: [
          { content: "第一步", priority: "high", status: "in_progress" },
          { content: "第二步", priority: "low", status: "pending" },
        ],
      } as SessionUpdate),
    );
    expect(items.filter((item) => item.kind === "plan")).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "plan",
      entries: [
        { content: "第一步", priority: "high", status: "in_progress" },
        { content: "第二步", priority: "low", status: "pending" },
      ],
    });

    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "plan",
        entries: planEntries(["重排后的唯一一步"]),
      } as SessionUpdate),
    );
    expect(items.filter((item) => item.kind === "plan")).toHaveLength(1);
    expect(items[0]).toMatchObject({
      kind: "plan",
      entries: [{ content: "重排后的唯一一步" }],
    });
  });

  it("normalizes unknown plan status and priority", () => {
    const items = applyUpdate(
      [],
      notification({
        sessionUpdate: "plan",
        entries: [
          { content: "x", priority: "urgent", status: "blocked" },
        ],
      } as unknown as SessionUpdate),
    );
    expect(items[0]).toMatchObject({
      kind: "plan",
      entries: [{ content: "x", priority: "medium", status: "pending" }],
    });
  });

  it("upserts identified plans by planId and supports markdown", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "plan_update",
        plan: {
          type: "items",
          planId: "p1",
          entries: planEntries(["a"]),
        },
      } as SessionUpdate),
    );
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "plan_update",
        plan: {
          type: "items",
          planId: "p2",
          entries: planEntries(["b"]),
        },
      } as SessionUpdate),
    );
    expect(items.filter((item) => item.kind === "plan")).toHaveLength(2);

    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "plan_update",
        plan: {
          type: "markdown",
          planId: "p1",
          content: "# 计划\n- [ ] 做",
          path: "/repo/PLAN.md",
        },
      } as SessionUpdate),
    );
    const plans = items.filter((item) => item.kind === "plan");
    expect(plans).toHaveLength(2);
    expect(plans[0]).toMatchObject({
      planId: "p1",
      markdown: "# 计划\n- [ ] 做",
      path: "/repo/PLAN.md",
      entries: [],
    });
    expect(transcriptText(plans[0])).toBe("# 计划\n- [ ] 做");
  });

  it("removes identified plans and ignores unknown removals", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "plan_update",
        plan: { type: "items", planId: "p1", entries: planEntries(["a"]) },
      } as SessionUpdate),
    );
    const untouched = applyUpdate(
      items,
      notification({
        sessionUpdate: "plan_removed",
        planId: "missing",
      } as SessionUpdate),
    );
    expect(untouched).toBe(items);
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "plan_removed",
        planId: "p1",
      } as SessionUpdate),
    );
    expect(items.some((item) => item.kind === "plan")).toBe(false);
  });

  it("drops a plan when an update clears its content", () => {
    let items = applyUpdate(
      [],
      notification({
        sessionUpdate: "plan",
        entries: planEntries(["only"]),
      } as SessionUpdate),
    );
    expect(items).toHaveLength(1);
    items = applyUpdate(
      items,
      notification({
        sessionUpdate: "plan",
        entries: [],
      } as SessionUpdate),
    );
    expect(items).toHaveLength(0);
  });
});

describe("raw protocol payloads", () => {
  it("keeps the originating update on derived items, updating it on upsert", () => {
    const userUpdate = {
      sessionUpdate: "user_message_chunk",
      content: { type: "text", text: "问" },
    } as SessionUpdate;
    let items = applyUpdate([], notification(userUpdate));
    expect(items[0]).toMatchObject({ kind: "user", raw: userUpdate });

    const firstAssistant = {
      sessionUpdate: "agent_message_chunk",
      content: { type: "text", text: "答" },
    } as SessionUpdate;
    items = applyUpdate(items, notification(firstAssistant));
    expect(items.find((item) => item.kind === "assistant")).toMatchObject({
      raw: firstAssistant,
    });
    const secondAssistant = {
      sessionUpdate: "agent_message_chunk",
      content: { type: "text", text: "续" },
    } as SessionUpdate;
    items = applyUpdate(items, notification(secondAssistant));
    expect(items.find((item) => item.kind === "assistant")).toMatchObject({
      text: "答续",
      raw: secondAssistant,
    });

    const firstTool = {
      sessionUpdate: "tool_call",
      toolCallId: "t1",
      title: "shell",
      status: "pending",
    } as SessionUpdate;
    items = applyUpdate(items, notification(firstTool));
    expect(items.find((item) => item.kind === "tool")).toMatchObject({
      raw: firstTool,
    });
    const secondTool = {
      sessionUpdate: "tool_call_update",
      toolCallId: "t1",
      status: "completed",
    } as SessionUpdate;
    items = applyUpdate(items, notification(secondTool));
    expect(items.find((item) => item.kind === "tool")).toMatchObject({
      raw: secondTool,
    });

    const plan = {
      sessionUpdate: "plan",
      entries: [{ content: "x", priority: "high", status: "pending" }],
    } as SessionUpdate;
    items = applyUpdate(items, notification(plan));
    expect(items.find((item) => item.kind === "plan")).toMatchObject({
      raw: plan,
    });
  });
});
