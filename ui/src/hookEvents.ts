export interface HookEventInfo {
  name: string;
  firedBySiduo: boolean;
  applicable?: boolean;
}

// Claude Code's documented hook events. firedBySiduo reflects the events the
// sidecar actually dispatches; the rest are listed so the UI can say so.
export const HOOK_EVENTS: HookEventInfo[] = [
  { name: "PreToolUse", firedBySiduo: true },
  { name: "PreToolUseResult", firedBySiduo: true },
  { name: "PostToolUse", firedBySiduo: true },
  { name: "PostToolUseFailure", firedBySiduo: true },
  { name: "PostToolBatch", firedBySiduo: true },
  { name: "UserPromptSubmit", firedBySiduo: true },
  { name: "UserPromptExpansion", firedBySiduo: true },
  { name: "Notification", firedBySiduo: true },
  { name: "MessageDisplay", firedBySiduo: true },
  { name: "Stop", firedBySiduo: true },
  { name: "StopFailure", firedBySiduo: true },
  { name: "SubagentStart", firedBySiduo: true },
  { name: "SubagentStop", firedBySiduo: true },
  { name: "PreCompact", firedBySiduo: true },
  { name: "PostCompact", firedBySiduo: true },
  { name: "SessionStart", firedBySiduo: true },
  { name: "SessionEnd", firedBySiduo: true },
  { name: "Setup", firedBySiduo: true },
  { name: "PermissionRequest", firedBySiduo: true },
  { name: "PermissionDenied", firedBySiduo: true },
  { name: "TeammateIdle", firedBySiduo: false, applicable: false },
  { name: "TaskCreated", firedBySiduo: true },
  { name: "TaskCompleted", firedBySiduo: true },
  { name: "ConfigChange", firedBySiduo: true },
  { name: "CwdChanged", firedBySiduo: true },
  { name: "DirectoryAdded", firedBySiduo: false, applicable: false },
  { name: "FileChanged", firedBySiduo: true },
  { name: "WorktreeCreate", firedBySiduo: false, applicable: false },
  { name: "WorktreeRemove", firedBySiduo: false, applicable: false },
  { name: "Elicitation", firedBySiduo: true },
  { name: "ElicitationResult", firedBySiduo: true },
  { name: "InstructionsLoaded", firedBySiduo: true },
  // goose-specific events that predate the Claude Code taxonomy.
  { name: "BeforeReadFile", firedBySiduo: true },
  { name: "AfterFileEdit", firedBySiduo: true },
  { name: "BeforeShellExecution", firedBySiduo: true },
  { name: "AfterShellExecution", firedBySiduo: true },
];

const BY_NAME = new Map(HOOK_EVENTS.map((event) => [event.name, event]));

export function hookEventKnown(name: string): boolean {
  return BY_NAME.has(name);
}

export function hookEventFired(name: string): boolean {
  return BY_NAME.get(name)?.firedBySiduo ?? false;
}

export function hookEventApplicable(name: string): boolean {
  return BY_NAME.get(name)?.applicable ?? true;
}

export function hookEventCounts(): { total: number; fired: number } {
  return HOOK_EVENTS.reduce(
    (counts, event) => ({
      total: counts.total + 1,
      fired: counts.fired + (event.firedBySiduo ? 1 : 0),
    }),
    { total: 0, fired: 0 },
  );
}
