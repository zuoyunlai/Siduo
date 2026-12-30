//! JSON Schemas for the Siduo MCP tool descriptors (`tools/list`).

use serde_json::{json, Value};

pub(super) fn id_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 128,
        "pattern": "^[A-Za-z0-9._-]+$"
    })
}

pub(super) fn thread_id_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 64,
        "pattern": "^[A-Za-z0-9._-]+$"
    })
}

pub(super) fn object_schema(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": properties
    });
    if required.is_empty() {
        schema["additionalProperties"] = json!(false);
    } else {
        schema["required"] = json!(required);
    }
    schema
}

pub(super) fn tool_descriptor(name: &str) -> Value {
    let (description, input_schema) = match name {
        "list_backends" => (
            "List backends that are trusted, enabled and delegable for orchestration.",
            object_schema(json!({}), &[]),
        ),
        "orchestrator_capabilities" => (
            "Report Siduo orchestration capabilities, configured limits and available tools. Permission approvals are never available through MCP.",
            object_schema(json!({}), &[]),
        ),
        "delegate_task" => (
            "Delegate a task to an allowed backend and create a child thread; permission mode cannot be wider than the parent thread and sync waits are limited to 30 seconds.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "dispatchId": id_schema(),
                    "spec": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 4000,
                        "description": "Task description; must not exceed 4000 characters."
                    },
                    "backendId": id_schema(),
                    "model": {
                        "type": "string",
                        "description": "Optional model id; must be declared by the target backend."
                    },
                    "permissionMode": {
                        "type": "string",
                        "enum": [
                            "read-only",
                            "plan",
                            "default",
                            "ask",
                            "accept-edits",
                            "workspace-write",
                            "full-access"
                        ],
                        "description": "Optional permission mode (read-only, plan, default, ask, accept-edits, workspace-write, full-access). It must not be wider than the parent thread's permission mode."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["async", "sync"],
                        "default": "async",
                        "description": "Delegation mode; sync waits up to waitBudgetSecs for completion."
                    },
                    "waitBudgetSecs": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": 30,
                        "description": "Sync wait budget in seconds; only used in sync mode."
                    },
                    "childThreadId": thread_id_schema(),
                    "contextId": id_schema(),
                    "referenceTaskIds": {
                        "type": "array",
                        "items": id_schema(),
                        "maxItems": 32
                    },
                    "idempotencyKey": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional idempotency key; defaults to taskId:dispatchId."
                    },
                    "isolation": {
                        "type": "string",
                        "enum": ["worktree", "shared"],
                        "default": "worktree",
                        "description": "Optional workspace isolation. Default worktree creates an independent git worktree for a trusted git workspace (non-git or remote parents fall back to the shared workspace); explicit worktree requires a trusted git repository; shared uses the parent workspace."
                    }
                }),
                &["taskId", "dispatchId", "spec", "backendId"],
            ),
        ),
        "worker_done" => (
            "Report a dispatched task's final outcome and optional result from its worker thread.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "dispatchId": id_schema(),
                    "outcome": {
                        "type": "string",
                        "enum": ["succeeded", "failed"]
                    },
                    "result": {
                        "type": "string",
                        "maxLength": 2000,
                        "description": "Optional worker result; stored and replayed, capped at 2000 characters."
                    }
                }),
                &["taskId", "dispatchId", "outcome"],
            ),
        ),
        "task_status" => (
            "Return a task and its dispatches when the caller is its coordinator or worker.",
            object_schema(json!({ "taskId": id_schema() }), &["taskId"]),
        ),
        "task_cancel" => (
            "Cancel a task and its active dispatches; only the coordinator thread may cancel.",
            object_schema(json!({ "taskId": id_schema() }), &["taskId"]),
        ),
        "task_ask" => (
            "Send a worker's question about a dispatched task to its parent thread or a UI card.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "dispatchId": id_schema(),
                    "messageId": id_schema(),
                    "body": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 2000,
                        "description": "Question text; capped at 2000 characters."
                    }
                }),
                &["taskId", "dispatchId", "messageId", "body"],
            ),
        ),
        "task_gate_create" => (
            "Create a decision gate for a task; only the coordinator thread may create gates.",
            object_schema(
                json!({
                    "taskId": id_schema(),
                    "gateId": id_schema(),
                    "question": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 4000
                    },
                    "options": {
                        "type": "array",
                        "maxItems": 16,
                        "items": { "type": "string", "maxLength": 500 }
                    }
                }),
                &["taskId", "gateId", "question"],
            ),
        ),
        "task_gate_resolve" => (
            "Resolve a decision gate with an answer; only the coordinator thread may resolve gates and permission approvals must be answered by the user in the UI.",
            object_schema(
                json!({
                    "gateId": id_schema(),
                    "answer": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 2000
                    }
                }),
                &["gateId", "answer"],
            ),
        ),
        "thread_list" => (
            "List threads visible to the caller within its own delegation subtree.",
            object_schema(json!({}), &[]),
        ),
        "thread_read" => (
            "Read metadata for one thread visible to the caller.",
            object_schema(
                json!({ "threadId": thread_id_schema() }),
                &["threadId"],
            ),
        ),
        "thread_send" => (
            "Queue a message to a visible thread; cross-backend delivery requires an explicit grant.",
            object_schema(
                json!({
                    "threadId": thread_id_schema(),
                    "messageId": id_schema(),
                    "body": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 2000,
                        "description": "Message text; capped at 2000 characters."
                    }
                }),
                &["threadId", "messageId", "body"],
            ),
        ),
        "thread_interrupt" => (
            "Request an interrupt for a thread visible to the caller.",
            object_schema(
                json!({ "threadId": thread_id_schema() }),
                &["threadId"],
            ),
        ),
        "siduo_guide" => (
            "Return Siduo's versioned capability, library and permission-approval guide.",
            object_schema(json!({}), &[]),
        ),
        _ => (
            "Siduo orchestration tool.",
            object_schema(json!({}), &[]),
        ),
    };
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema
    })
}
