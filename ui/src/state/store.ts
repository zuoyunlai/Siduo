import { create } from "zustand";
import { isTauri } from "@tauri-apps/api/core";
import type {
  CreateElicitationRequest,
  CreateElicitationResponse,
  InitializeResponse,
  McpServer,
  PermissionOption,
  RequestPermissionRequest,
  RequestPermissionResponse,
  SessionInfo,
} from "@agentclientprotocol/sdk/unstable";
import type {
  AcpConnection,
  AgentMention,
  ContextReport,
  DiagnosticsReport,
  ToolListItem,
  ToolPermissionLevel,
} from "../acp/connection";
import {
  configOptionsFrom,
  configValue,
  formatDetails,
  providerAdvertised,
  resolveModelId,
  textFromToolCallContent,
  uniqueId,
  withConfigValue,
} from "./storeHelpers";
import { connectAcp, safeRequest } from "../acp/connection";
import {
  sameDelegatedSessions,
  sameDelegationAsks,
  sameDelegationGates,
} from "../delegationRuntime";
import { newThreadId, threadIdForSession } from "../threadBinding";
import { markDiscoveryWizardShown } from "../onboarding";
import { translate } from "../i18n";
import { confirmDialog, isConfirmHostMounted } from "../components/ConfirmDialog";
import {
  capabilityIdentity,
  effectiveAvailability,
  recordCapabilityProbeFor,
  resetCapabilityProbesFor,
  type Availability,
  type CapabilityId,
} from "../backendCapabilities";
import {
  clearRetainedUpdates,
  clearRetainedUpdatesForBackend,
} from "./protocolUpdateRetention";
import {
  interruptedMarker,
  transcriptText,
  turnWithoutTextReply,
  type TranscriptItem,
} from "../acp/transcript";
import {
  promptContent,
  type PromptAttachment,
} from "../attachments";
import { resolveBootstrap, usableAcpUrl, type Bootstrap } from "../bootstrap";
import { forgetBranchSeed, recordBranchSeed } from "../branchSeeds";
import { saveQueued } from "../queued";
import { publishLocalEvent } from "../localEvents";
import {
  addAttentionItem,
  isTransientAttentionKind,
  loadAttentionItems,
  markAttentionRead as markAttentionItemRead,
  removeAttentionForSession,
  removeAttentionItem,
  saveAttentionItems,
  type AttentionItem,
} from "./attention";
import {
  getDefaultMode,
  getDictationProvider,
  getModelStatusLineEnabled,
  getNextQuestionEnabled,
  setPromptLanguage as savePromptLanguage,
} from "../preferences";
import type { PromptLanguage } from "../promptLanguage";
import { harnessStatusLine } from "../harnessStatus";
import { errorMessage } from "../errors";
import {
  type RemoteConnectionState,
  type RemoteErrorInfo,
  type RemoteStatusView,
} from "../remoteStatus";
import {
  compareSkillsLock,
  loadSkillsLock,
  type SkillLockStatus,
} from "../skillsLock";
import { logError } from "../log";
import { loadMcpServersForGrant, toAcpMcpServersForBackend } from "../mcp";
import {
  type HandoffPreviewState,
  type HandoffTargetOption,
} from "../handoffSeed";
import {
  resolveGateFirstWin,
  type DelegationAsk,
  type DelegationDispatch,
  type DelegationGate,
  type DelegationTask,
  type DelegationThreadNode,
  type DelegationWakeMessage,
} from "../delegation";
import { planFanout, type FanoutBackend, type FanoutLane } from "../fanout";
import {
  buildFanoutSummaryPrompt,
  finalAssistantText,
  loadFanoutRuns,
  saveFanoutRun,
  type FanoutLaneRecord,
} from "../fanoutRuns";
import {
  type ContinuationSeed,
  type ContinuationSourceKind,
  type ContinuationTarget,
} from "../continuation";
import { listThreads, setThreadBinding, upsertThread, type ThreadHandoff, type SiduoThread } from "../threads";
import { forgetDraft } from "../drafts";
import { deleteTranscriptArchives } from "../transcripts";
import { isFeatureEnabled } from "../features";
import {
  bridgePolicyNotice,
  type BridgePolicyNotice,
} from "../bridgePolicyNotice";
import {
  recordCollaborationTasks,
  recordSessionCreated,
  recordTurnCompleted,
  recordTurnFailed,
} from "../metrics";
import { recordApprovalTrace } from "../approvalTrace";
import {
  loadLastModel,
  loadLastProvider,
  persistDefaultModel,
  saveLastModel,
  saveLastProvider,
} from "../providers";
import { saveBackendModels } from "../backendModels";
import {
  roleLabel,
  artifactsForStage,
  buildStagePrompt,
  buildStageArtifact,
  latestArtifactByName,
  loadCollaborationRuns,
  saveCollaborationRun,
  describeStageChange,
  truncateForHandoff,
  validateCollaborationStages,
  type CollaborationArtifact,
  type CollaborationIsolation,
  type CollaborationRun,
  type CollaborationStageChange,
  type CollaborationRole,
  type CollaborationTemplate,
} from "../collaboration";
import type { BackendProfile } from "../backendProfiles";
import {
  BUNDLED_BACKEND_ID,
  forgetLastSession,
  loadLastSession,
  normalizeWorkspacePath,
  saveLastSession,
  sessionBackendIdFor,
  setActiveWorkspace,
} from "../workspace";
import {
  getWorkspaceTrust,
  setWorkspaceTrust,
  type WorkspaceTrust,
} from "../workspaceTrust";
import type {
  CreateScheduleInput,
  RunScheduleResult,
  ScheduledJob,
} from "../schedules";
import type { RecipeDefinition, RecipeEntry } from "../recipes";
import type { ExtensionList, GooseExtension } from "../extensions";
import { type SkillEntry, type SkillImportOptions, type SkillInput } from "../skills";
import { createSkillUsageTracker } from "../skillUsageStore";
import type { GooseApp } from "../apps";
import type { SlashCommand } from "../slashCommands";
import {
  emptyUsageTotals,
  resetTurn,
  type BackendUsage,
  type SessionUsage,
} from "../usage";
import {
  checkpointTurn,
  finishTurn,
  markSnapshotRaced,
  warmSnapshots,
} from "../snapshots";
import { beginGovernanceTurn, endGovernanceTurn } from "../governanceHooks";
import {
  saveSnapshot,
  takeSnapshot,
  type SessionSnapshot,
} from "./sessionSnapshots";
import { createCatalogActions } from "./storeCatalog";
import { createTerminalTabActions } from "./terminalTabs";
import { createHandoffPreviewActions } from "./handoffPreview";
import { createAttentionReadActions } from "./attentionActions";
import { createSideChatActions } from "./sideChat";
import { createPermissionActions } from "./permissionActions";
import { createPromptQueue } from "./promptQueue";
import { createRemoteConnectionActions } from "./remoteConnection";
import { createBackendStatusActions } from "./backendStatus";
import { createWorkspaceSwitchActions } from "./workspaceSwitch";
import { createBackendResetActions } from "./backendReset";
import { registerConnectionNotifications } from "./connectionNotifications";
import { ConnectionPool } from "./runtime/connectionPool";
import { TurnRuntime, type TurnToken } from "./runtime/turnRuntime";
import { SessionLoader } from "./runtime/sessionLoader";
import { ReconnectController } from "./runtime/reconnect";

export type ConnectionStatus = "connecting" | "ready" | "streaming" | "error";

/**
 * Runtime view of the desktop backend, mirroring Rust's `BackendStatusView`.
 * `generation` changes whenever the runtime is replaced, so a new `ready`
 * generation means the UI must clear and re-init (FR-009).
 */
export interface BackendStatus {
  generation: number;
  /** Monotonic runtime incarnation (P0 T004); absent on legacy payloads. */
  incarnation?: number;
  /** `"live" | "unverifiable" | "exited"` (P0 T005). */
  liveness?: string;
  activeId: string;
  kind: string; // "bundled" | "stdio" | "websocket" | "ssh"
  state: "starting" | "ready" | "error";
  reason?: string;
}

/** One `backend://runtime` event emitted when a pooled runtime exits. */
export interface BackendRuntimeEvent {
  backendId: string;
  generation?: number;
  incarnation?: number;
  liveness?: string;
}

export interface Usage {
  used: number;
  size: number;
  /** Standard ACP `usage_update.cost`; cumulative for the session. */
  cost?: { amount: number; currency: string } | null;
}

export interface TerminalTab {
  id: string;
  title: string;
  workspace: string;
}

export interface SideChatState {
  sessionId: string;
  items: TranscriptItem[];
  status: "starting" | "ready" | "streaming" | "error";
  error: string | null;
  permission: {
    title: string;
    options: PermissionOption[];
    kind?: string;
    details?: string;
    description?: string;
    /** Unique identity of this request; lets the dialog remount per request. */
    requestId?: string;
    bridgeNotice?: BridgePolicyNotice;
  } | null;
}

export interface AppState {
  status: ConnectionStatus;
  backendStatus: BackendStatus | null;
  /**
   * InitializeResponse of the last successful handshake (FR-006): may still
   * describe the previous runtime while a switch is failing or erroring. Null
   * before the first successful handshake.
   */
  backendInfo: InitializeResponse | null;
  readOnly: boolean;
  /** Bumped when the backend advertises new ACP slash commands. */
  slashCommandsEpoch: number;
  sessions: SessionInfo[];
  workspace: string;
  workspaceScope: "local" | "remote";
  /**
   * Remote workspace connection, mirrored from `RemoteStatusView` (FR-002).
   * Runtime state only: the ssh child dies with the process, so a restart is
   * always `idle` and nothing here joins a persisted schema.
   */
  remoteState: RemoteConnectionState;
  remoteProfileId: string | null;
  remoteError: RemoteErrorInfo | null;
  workspaceTrust: WorkspaceTrust | "unknown";
  workspaceTrustLoaded: boolean;
  workspaceTrustPrompt: { path: string } | null;
  workspaceTrustError: string | null;
  currentId: string | null;
  /** Siduo thread identity of `currentId` (P0 T007/T008); null when no session. */
  currentThreadId: string | null;
  items: TranscriptItem[];
  usage: Usage | null;
  usageBySession: Record<string, SessionUsage>;
  /** Per-backend usage totals; missing data stays absent rather than estimated. */
  usageByBackend: Record<string, BackendUsage>;
  contextReport: ContextReport | null;
  queued: number;
  running: string[];
  attention: AttentionItem[];
  modes: unknown;
  configOptions: unknown;
  error: string | null;
  notice: string | null;
  suggestion: string | null;
  permission: {
    title: string;
    options: PermissionOption[];
    kind?: string;
    details?: string;
    description?: string;
    /** Unique identity of this request; lets the dialog remount per request. */
    requestId?: string;
    /** Session that owns this request (child sessions bubble to the parent). */
    sessionId?: string;
    /** Backend owning the pending request (FR-004 routing). */
    backendId?: string;
    /** Siduo thread owning the pending request. */
    threadId?: string;
    /** Child thread name when a delegated child requests approval. */
    childThreadName?: string;
    /** Non-blocking bridge policy warning for external backends (R3-3). */
    bridgeNotice?: BridgePolicyNotice;
  } | null;
  sideChat: SideChatState | null;
  /** Lossy cross-backend handoff preview (P3 T044); null unless user-triggered. */
  handoff: HandoffPreviewState | null;
  /** Lossy terminal/chat continuation preview (T054). */
  continuation: {
    seed: ContinuationSeed;
    sourceLabel: string;
    target: ContinuationTarget;
    targetOptions: ContinuationTarget[];
    unsupportedReason?: string;
  } | null;
  /** Parallel fan-out backend selections for the new-thread entry (P3 T045). */
  fanoutBackends: string[];
  fanoutSharedWorkspace: boolean;
  /** Fan-out run the comparison panel shows (FR-001). */
  fanoutCompareRunId: string | null;
  /** Delegated pending asks/gates mirrored for the parent UI (P3 T043). */
  delegationAsks: DelegationAsk[];
  delegationGates: DelegationGate[];
  /** Delegated child session id -> child thread name for approval bubbling. */
  delegatedSessions: Record<string, string>;
  terminalTabs: TerminalTab[];
  activeTerminalId: string | null;
  init(): Promise<void>;
  resetBackend(): Promise<void>;
  applyBackendStatus(status: BackendStatus): void;
  applyRuntimeEvent(event: BackendRuntimeEvent): void;
  /** Per-thread backend error attribution (P1 T014 / FR-006). */
  threadErrors: Record<string, string>;
  /** Discovery wizard modal visibility (P1 T018 / FR-009). */
  discoveryWizardOpen: boolean;
  openDiscoveryWizard(): void;
  /** Closes the modal; `markSeen !== false` records the device-level shown flag. */
  closeDiscoveryWizard(markSeen?: boolean): void;
  markDiscoveryWizardSeen(): void;
  retryBackend(): Promise<void>;
  switchToBundledBackend(): Promise<void>;
  /**
   * Applies saved provider config/key changes without exiting the app
   * (differentiation-visibility FR-005): restarts the bundled backend and
   * reconnects while keeping the workspace, current session and drafts. When a
   * turn or approval is in flight, the reload is deferred until it settles.
   */
  reloadAfterProviderChange(): Promise<{
    status: "applied" | "deferred" | "skipped" | "failed";
    error?: string;
  }>;
  /** Stops one pooled (non-active) runtime without disturbing other backends. */
  stopBackendRuntime(backendId: string): Promise<void>;
  /** Mirrors one `remote://changed` payload (FR-002) and follows it with the scope. */
  applyRemoteStatus(view: RemoteStatusView): void;
  /** Connects a profile and enters its remote scope; resolves success. */
  connectRemote(profileId: string): Promise<boolean>;
  /** Stops the ssh child first, then hands the scope back to local (FR-011). */
  disconnectRemote(): Promise<void>;
  /**
   * Raises the user's cancel for the dial in flight (T017c, FR-002 / AC-002) by
   * reusing the probe's shared cancel slot. State changes only when Rust says so:
   * this never optimistically claims the dial stopped (AC-002).
   */
  cancelRemoteConnect(): Promise<void>;
  newSession(
    recipeId?: string,
    handoff?: ThreadHandoff,
    targetBackendId?: string,
  ): Promise<void>;
  /** Saves the language preference and applies it to the active session when supported. */
  setPromptLanguage(preference: PromptLanguage): Promise<void>;
  openHandoffPreview(target: {
    backendId: string;
    backendName: string;
    budgetChars?: number;
    targets?: HandoffTargetOption[];
  }): void;
  setHandoffTarget(backendId: string, backendName: string): void;
  confirmHandoff(): Promise<void>;
  cancelHandoff(): void;
  openContinuationPreview(input: {
    sourceKind: ContinuationSourceKind;
    target: ContinuationTarget;
    targets?: ContinuationTarget[];
    sourceId?: string;
    sourceLabel?: string;
    chatItems?: TranscriptItem[];
    terminalRaw?: string;
    budgetChars?: number;
  }): void;
  setContinuationTarget(target: ContinuationTarget): void;
  confirmContinuation(): Promise<void>;
  cancelContinuation(): void;
  setFanoutBackends(ids: string[]): void;
  setFanoutSharedWorkspace(shared: boolean): void;
  submitFanout(backends: FanoutBackend[], text: string): Promise<FanoutLane[]>;
  /** Opens or closes the fan-out comparison panel (FR-001). */
  setFanoutCompareRun(runId: string | null): void;
  /** Reads a background lane's view without consuming its snapshot (FR-002/003). */
  readFanoutLaneView(
    threadId: string,
    sessionId?: string,
  ): {
    items: TranscriptItem[];
    status: ConnectionStatus | null;
    tokens: number | null;
  };
  /** Sends the lane answers to one backend to synthesize a summary (FR-004). */
  runFanoutSummary(
    runId: string,
    targetBackendId: string,
  ): Promise<{ ok: boolean; threadId?: string; error?: string }>;
  /** Switches to a lane's backend and opens its thread (FR-003). */
  openFanoutLaneThread(lane: FanoutLaneRecord): Promise<void>;
  runCollaborationTemplate(input: {
    template: CollaborationTemplate;
    task: string;
    backendIds: string[];
    isolation: CollaborationIsolation;
  }): Promise<{ run: CollaborationRun; error?: string }>;
  cancelCollaboration(): void;
  /** Cancel a single stage while keeping the other stages running (AC-004). */
  cancelCollaborationStage(stageIndex: number): void;
  openCollaborationStage(backendId: string, sessionId: string): Promise<void>;
  setDelegationState(asks: DelegationAsk[], gates: DelegationGate[]): void;
  setDelegatedSessions(sessions: Record<string, string>): void;
  cancelThreadSessions(
    targets: Array<{ sessionId: string; backendId?: string }>,
  ): Promise<void>;
  answerDelegationGate(
    gateId: string,
    answer: string,
  ): Promise<"ok" | "empty" | "invalid_option" | "answer_conflict">;
  answerDelegationAsk(
    messageId: string,
    answer: string,
  ): Promise<"ok" | "empty" | "answer_conflict">;
  deliverDelegationWakes(
    messages: DelegationWakeMessage[],
    threads: DelegationThreadNode[],
  ): Promise<void>;
  deliverDelegationDispatches(
    tasks: DelegationTask[],
    dispatches: DelegationDispatch[],
    threads: SiduoThread[],
  ): Promise<void>;
  openSession(id: string): Promise<void>;
  openSideChat(): Promise<void>;
  closeSideChat(): Promise<void>;
  sendSideMessage(text: string): Promise<void>;
  cancelSideChat(): Promise<void>;
  addTerminalTab(tab: TerminalTab): void;
  removeTerminalTab(id: string): void;
  setActiveTerminalId(id: string | null): void;
  clearTerminalTabs(): void;
  clearSuggestion(): void;
  answerSidePermission(optionId: string): void;
  rejectSidePermission(): void;
  loadSessionItems(id: string): Promise<TranscriptItem[]>;
  renameSession(id: string, title: string): Promise<void>;
  forkFromMessage(itemId: string): Promise<void>;
  moveSession(id: string, workingDir: string): Promise<void>;
  deleteSession(id: string): Promise<void>;
  archiveSession(id: string): Promise<void>;
  unarchiveSession(id: string): Promise<void>;
  exportSession(id: string, format: "markdown" | "json"): Promise<string>;
  searchSessions(query: string): Promise<SessionInfo[]>;
  listSchedules(): Promise<ScheduledJob[]>;
  createSchedule(input: CreateScheduleInput): Promise<void>;
  updateSchedule(id: string, cron: string): Promise<void>;
  deleteSchedule(id: string): Promise<void>;
  pauseSchedule(id: string): Promise<void>;
  unpauseSchedule(id: string): Promise<void>;
  runScheduleNow(id: string): Promise<RunScheduleResult>;
  listScheduleSessions(id: string, limit?: number): Promise<SessionInfo[]>;
  listRecipes(): Promise<RecipeEntry[]>;
  saveRecipe(recipe: RecipeDefinition, id?: string): Promise<string>;
  decodeRecipe(deeplink: string): Promise<RecipeDefinition>;
  encodeRecipe(recipe: RecipeDefinition): Promise<string>;
  recipeToYaml(recipe: RecipeDefinition): Promise<string>;
  parseRecipe(content: string): Promise<RecipeDefinition>;
  deleteRecipe(id: string): Promise<void>;
  listExtensions(): Promise<ExtensionList>;
  setExtensionEnabled(configKey: string, enabled: boolean): Promise<void>;
  addExtension(extension: GooseExtension, enabled: boolean): Promise<void>;
  removeExtension(configKey: string): Promise<void>;
  listSkills(): Promise<SkillEntry[]>;
  listSkillLayers(): Promise<SkillEntry[]>;
  createSkill(input: SkillInput): Promise<void>;
  updateSkill(
    entry: SkillEntry,
    input: Omit<SkillInput, "global">,
  ): Promise<void>;
  deleteSkill(entry: SkillEntry): Promise<void>;
  exportSkill(entry: SkillEntry): Promise<{ json: string; filename: string }>;
  importSkill(data: string, global: boolean, options?: SkillImportOptions): Promise<SkillEntry[]>;
  listApps(): Promise<GooseApp[]>;
  importApp(html: string): Promise<string>;
  exportApp(name: string): Promise<string>;
  deleteApp(name: string): Promise<void>;
  listSlashCommands(): Promise<SlashCommand[]>;
  listTools(sessionId: string): Promise<ToolListItem[]>;
  listAgentMentions(options: {
    cwd?: string;
    sessionId?: string;
  }): Promise<AgentMention[]>;
  loadContextReport(sessionId?: string): Promise<void>;
  setToolPermissions(
    entries: Array<{ toolName: string; permission: ToolPermissionLevel }>,
  ): Promise<void>;
  setWorkspace(path: string): Promise<void>;
  enterScope(scope: "local" | "remote", cwd: string): Promise<void>;
  answerWorkspaceTrust(
    decision: "trusted" | "untrusted" | "cancelled",
  ): Promise<void>;
  refreshWorkspaceTrust(path?: string): Promise<void>;
  send(text: string, attachments?: PromptAttachment[]): Promise<void>;
  steer(text: string, attachments?: PromptAttachment[]): Promise<void>;
  regenerate(): Promise<void>;
  cancel(): Promise<void>;
  answerPermission(optionId: string): void;
  answerPermissionForSession(
    sessionId: string,
    optionId: string,
    backendId?: string,
  ): boolean;
  patchActiveSession(
    sessionId: string,
    patch: ActiveSessionPatch,
    backendId?: string,
  ): void;
  dictationAvailability(): Promise<{ ready: boolean; message: string }>;
  transcribeAudio(audio: string, mimeType: string): Promise<string>;
  checkSkillsLock(): Promise<SkillLockStatus[]>;
  getDiagnostics(level: "summary" | "full"): Promise<DiagnosticsReport>;
  rejectPermission(): void;
  elicitation: {
    sessionId: string;
    backendId?: string;
    threadId?: string;
    request: CreateElicitationRequest;
  } | null;
  answerElicitation(content: Record<string, unknown>): Promise<void>;
  declineElicitation(): Promise<void>;
  cancelElicitation(): Promise<void>;
  oauth: { url: string } | null;
  dismissOAuth(): void;
  markAttentionRead(id: string): void;
  markAllAttentionRead(): void;
  clearReadAttention(): void;
  dismissAttention(id: string): void;
  activateAttention(id: string): Promise<void>;
  setProvider(providerId: string): Promise<void>;
  setMode(modeId: string): Promise<void>;
  setModel(modelId: string): Promise<void>;
  setThinkingEffort(value: string): Promise<void>;
}

/** Transcript view keys a session patch may touch. */
export type ActiveSessionViewPatch = Partial<
  Pick<
    AppState,
    "items" | "status" | "notice" | "suggestion" | "permission" | "error"
  >
>;

export type ActiveSessionPatch =
  | ActiveSessionViewPatch
  | ((state: AppState) => ActiveSessionViewPatch);

export type SetState = (
  partial: Partial<AppState> | ((state: AppState) => Partial<AppState>),
) => void;
export type GetState = () => AppState;

type WorkspaceTrustDecision = WorkspaceTrust | "cancelled";

let trustResolver: ((decision: WorkspaceTrustDecision) => void) | null = null;

/** One collaboration stage registered in the unified Task/Dispatch engine. */
interface ActiveCollaborationStageTask {
  index: number;
  taskId: string;
  dispatchId: string;
  task?: unknown;
  started: boolean;
  finished: boolean;
  cancelled: boolean;
}

/** A stage worktree that must be removed once the stage turn ends. */
interface ActiveCollaborationWorktree {
  baseWorkspace: string;
  path: string;
  /** HEAD of the base workspace when this worktree branched (FR-012 baseline). */
  baseCommit: string | null;
  removed: boolean;
  /** Which stage created this worktree (FR-015: execute vs review cleanup). */
  role: CollaborationRole;
  /** Execute stages with real change keep their worktree until the run ends. */
  preserved: boolean;
  /** True when the run-end commit failed; the worktree is then kept in place. */
  commitFailed?: boolean;
  /** Commit hash after run-end commit; absent until committed. */
  commitHash?: string;
}

/**
 * The collaboration run currently driving the store. Used by the synchronous
 * `cancelCollaboration` action so cancellation is immediate and does not wait
 * for an in-flight `send()` to return.
 */
interface ActiveCollaborationRun {
  runId: string;
  run: CollaborationRun;
  stages: ActiveCollaborationStageTask[];
  worktrees: ActiveCollaborationWorktree[];
  currentIndex: number;
  originalBackendId: string;
  baseWorkspace: string;
}

let activeCollaboration: ActiveCollaborationRun | null = null;

async function cancelCollaborationTask(taskId: string): Promise<void> {
  try {
    const core = await import("@tauri-apps/api/core");
    await core.invoke("orchestration_collaboration_cancel", { taskId });
  } catch (error) {
    logError("collaboration-task-cancel", error);
  }
}

function createState(
  set: SetState,
  get: GetState,
  connectionFactory: (boot?: Bootstrap) => Promise<AcpConnection>,
  bootstrapProvider: () => Promise<Bootstrap>,
): AppState {
  /** Last known transport kind per backend, used to resolve host-local vs
   * remote-host MCP grants for non-active or newly ensured runtimes. */
  const backendKinds = new Map<string, string>();
  // Runtime services (audit C4) own the connection pool, turn state, session
  // loading bookkeeping and reconnect scheduling; they are created below once
  // the closures they depend on are in scope.
  let pool!: ConnectionPool;
  let sessions!: SessionLoader;
  let reconnect!: ReconnectController;
  /** Maps `(backendId, acpSessionId)` to the persisted SiduoThread id. */
  const threadIdBySession = new Map<string, string>();
  const MAX_THREAD_BINDINGS = 2000;
  function rememberThreadId(key: string, threadId: string) {
    threadIdBySession.delete(key);
    threadIdBySession.set(key, threadId);
    if (threadIdBySession.size <= MAX_THREAD_BINDINGS) return;
    const active = get().currentId;
    const activeKey = active ? `${backendScope()}:${active}` : null;
    for (const candidate of threadIdBySession.keys()) {
      if (threadIdBySession.size <= MAX_THREAD_BINDINGS) break;
      if (candidate === key || candidate === activeKey) continue;
      threadIdBySession.delete(candidate);
    }
  }
  const wakeInFlight = new Set<string>();
  const dispatchInFlight = new Set<string>();
  let nextNewSessionThreadId: string | null = null;
  /** Latest session the user asked to open; stale loads must not own the view. */
  let openSessionTarget: string | null = null;
  let collaborationAbort = false;
  /** Per-stage indices the user asked to skip (AC-004: cancel one stage, keep the others). */
  const collaborationCancelledStages = new Set<number>();
  let collaborationRunning = false;
  let pendingPermissions: Array<{
    attentionId: string;
    requestId: string;
    sessionId: string;
    backendId: string;
    threadId?: string;
    request: RequestPermissionRequest;
    resolve: (response: RequestPermissionResponse) => void;
  }> = [];
  const pendingElicitations: Array<{
    attentionId: string;
    sessionId: string;
    backendId: string;
    threadId?: string;
    request: CreateElicitationRequest;
    resolve: (response: CreateElicitationResponse) => void;
  }> = [];
  let attentionItems: AttentionItem[] = loadAttentionItems();
  let providerReconnectInFlight = false;
  let providerReloadRunning = false;
  let providerReloadTimer: ReturnType<typeof setTimeout> | null = null;
  // Last backend runtime the UI has seen, as `activeId:kind:generation`. A
  // different value on a non-error status means the runtime was replaced and
  // the cached UI state belongs to the old one (FR-009).
  let runtimeKey: string | null = null;
  // The `{scope, workspace}` pair the app was on before a remote session claimed
  // it. It stays in memory because `saveWorkspace` is keyed by backend id alone:
  // without a copy, returning from a remote session would have nothing to restore
  // and the remote directory would remain as the local record (FR-011, AC-011).
  // The *scope* is captured alongside the path because the pre-dial scope is not
  // always "local" — `pool.bootstrap()` derives `workspace_scope` from the active backend's
  // kind, so an SSH backend rests in "remote" on its own — and handing that back as
  // "local" would unlock the write panels against a backend still serving a remote
  // directory.
  let scopeBeforeRemote: { scope: "local" | "remote"; workspace: string } | null = null;
  // The path `remote_connect` handed back for the current session. Non-null is the
  // only signal that a *feature* session is live, as opposed to the scope an SSH
  // backend derives for itself.
  let remoteWorkspacePath: string | null = null;
  // Marks the dial in flight as one the user asked to cancel, so `connectRemote`'s
  // catch can tell a cancel from a failure (T017c, AC-002). A marker rather than a
  // read of the rejection because `remote_connect` settles twice over, in no
  // guaranteed order: Rust both emits `remote://changed` on idle and returns
  // `Err(SPAWN_CANCELLED)`, and this side reacts to whichever lands first. The
  // alternative is matching Rust's `"backend start cancelled"` literal, which no test
  // can watch drift. Reset at the start of every dial and consumed by that dial's
  // catch; a dial the cancel lost the race against and which then *succeeded* leaves
  // it standing — nothing clears it on the success path. That is harmless only because
  // the next dial resets before anything reads it, not because the marker expires.
  let dialCancelRequested = false;
  const hiddenSessionIds = new Set<string>();
  const SIDE_CHAT_KEY = "siduo.sideChat.session";
  let sideChatEpoch = 0;

  function storedSideSession(): string | null {
    try {
      return window.localStorage.getItem(SIDE_CHAT_KEY);
    } catch {
      return null;
    }
  }

  function rememberSideSession(id: string | null) {
    try {
      if (id) window.localStorage.setItem(SIDE_CHAT_KEY, id);
      else window.localStorage.removeItem(SIDE_CHAT_KEY);
    } catch {
      // Storage may be unavailable; the session is still deleted on close.
    }
  }

  const turns = new TurnRuntime({
    get,
    set,
    backendScope: () => backendScope(),
    scopedKey: (sessionId, backendId) => scopedKey(sessionId, backendId),
  });
  const {
    queuedBySession,
    syncQueued,
    queuedKey,
    enqueueMessage,
    takeQueued,
    drainQueue,
  } = createPromptQueue({
    get,
    set,
    backendScope,
    scopedKey,
    activeRunBySession: turns.activeRunBySession,
    promptNow: (text, attachments) => promptNow(text, attachments),
  });

  const sessionSnapshots = new Map<string, SessionSnapshot>();
  sessions = new SessionLoader({
    get,
    set,
    currentEpoch: () => pool.epoch,
    scopedKey: (sessionId, backendId) => scopedKey(sessionId, backendId),
    hiddenSessionIds,
    syncThreadIndex: () => syncThreadIndex(),
  });
  pool = new ConnectionPool({
    get,
    set,
    backendScope: () => backendScope(),
    currentActionEpoch: () => reconnect?.actionEpoch ?? 0,
    bootstrapProvider,
    connectionFactory,
    rememberBackendScope,
    rememberBackendKind,
    storedSideSession,
    scopedKey: (sessionId, backendId) => scopedKey(sessionId, backendId),
    hiddenSessionIds,
    remoteWorkspacePath: () => remoteWorkspacePath,
    bindConnectionHandlers,
    cleanupStaleSideSession,
    handleClosedConnection,
    handleTransportClosed,
  });
  reconnect = new ReconnectController({
    get,
    set,
    backendScope: () => backendScope(),
    connectEpoch: () => pool.epoch,
    bootstrapProvider,
    ensureConnection: () => pool.ensureActive(),
    ensureInitialized: (conn) => pool.ensureInitialized(conn),
    evictScope: (scope) => pool.evictScope(scope),
    flushConnection: (conn) => pool.flush(conn),
    persistLoadedSession: (loaded) => {
      const target = capabilityIdentity();
      if (loaded.modes) {
        recordCapabilityProbeFor("modes", true, target);
      }
      if (Array.isArray(loaded.configOptions)) {
        recordCapabilityProbeFor("configOptions", true, target);
        saveBackendModels(backendScope(), loaded.configOptions);
      }
    },
    loadSessions: (conn, epoch) => sessions.loadList(conn, epoch),
    scopedKey: (sessionId, backendId) => scopedKey(sessionId, backendId),
    sessionRestoreMethod: () => sessions.restoreMethod(),
    cwdForSession: (sessionId) => sessions.cwdFor(sessionId),
    resolveMcpServers: (backendId, workspaceId) =>
      resolveMcpServers(backendId, workspaceId),
    snapshotFor: (sessionId) =>
      takeSnapshot(sessionSnapshots, threadIdFor(sessionId)),
    threadIdFor: (sessionId) => threadIdFor(sessionId),
    drainQueue: (sessionId) => drainQueue(sessionId),
    isLoadingSession: (key) => sessions.inFlight(key) !== undefined,
  });
  const ensureConnection = (): Promise<AcpConnection> => pool.ensureActive();
  const ensureConnectionFor = (backendId: string): Promise<AcpConnection> =>
    pool.ensureFor(backendId);
  const connectWithRetry = () => pool.connectWithRetry();
  const discardConnection = (conn: AcpConnection): void => pool.discard(conn);
  const loadSessions = (conn: AcpConnection, epoch: number) =>
    sessions.loadList(conn, epoch);
  const cancelReconnect = () => reconnect.cancel();

  /** Keeps the view being left so switching back can restore it at once. */
  function saveLeavingSnapshot(targetId: string) {
    const state = get();
    const leaving = state.currentId;
    if (!leaving || leaving === targetId) return;
    // Transcript snapshots are keyed by the Siduo thread id (P0 T007), so a
    // session restored under another binding still finds its view by thread.
    saveSnapshot(sessionSnapshots, threadIdFor(leaving), {
      items: state.items,
      status: state.status,
      usage: state.usage,
      notice: state.notice,
      suggestion: state.suggestion,
      permission: state.permission,
    });
  }

  function requestWorkspaceTrust(
    path: string,
  ): Promise<WorkspaceTrustDecision> {
    const previous = trustResolver;
    trustResolver = null;
    previous?.("cancelled");
    return new Promise<WorkspaceTrustDecision>((resolve) => {
      trustResolver = resolve;
      set({ workspaceTrustPrompt: { path }, workspaceTrustError: null });
    });
  }

  function isMissingActiveRunError(error: unknown): boolean {
  const message = errorMessage(error).toLowerCase();
  return /no active run|no active turn|no active session|not running|unknown run|run (?:has )?(?:ended|finished)/.test(
    message,
  );
}

  const idleWaiters = new Map<string, Set<() => void>>();
  /** Resolves when the in-flight prompt/regenerate request for a turn settles. */
  const turnInFlight = new Map<string, Promise<void>>();
  const pendingCheckpoints = new Set<string>();
  const pendingCheckpointPromises = new Map<string, Promise<string | null>>();
  const racedCheckpoints = new Set<string>();
  const lastActivityBySession = new Map<string, number>();
  const PROMPT_INACTIVITY_MS = 10 * 60 * 1000;
  const PROMPT_WATCHDOG_INTERVAL_MS = 30 * 1000;

  async function promptWithWatchdog(
    conn: AcpConnection,
    sessionId: string,
    content: Parameters<AcpConnection["prompt"]>[1],
    backendId: string = backendScope(),
  ) {
    let rejectInactivity!: (error: Error) => void;
    const inactivity = new Promise<never>((_, reject) => {
      rejectInactivity = reject;
    });
    const startedAt = Date.now();
    const activityKey = scopedKey(sessionId, backendId);
    lastActivityBySession.set(activityKey, startedAt);
    const waitingForUser = () =>
      pendingPermissions.some(
        (pending) =>
          pending.sessionId === sessionId && pending.backendId === backendId,
      ) ||
      pendingElicitations.some(
        (pending) =>
          pending.sessionId === sessionId && pending.backendId === backendId,
      );
    const watchdog = setInterval(() => {
      const last = lastActivityBySession.get(activityKey) ?? startedAt;
      if (Date.now() - last < PROMPT_INACTIVITY_MS) return;
      if (waitingForUser()) {
        // The backend is blocked on the user, not unresponsive; restart the
        // inactivity window from now once the approval/answer is given.
        lastActivityBySession.set(activityKey, Date.now());
        return;
      }
      clearInterval(watchdog);
      void conn
        .cancel(sessionId)
        .catch((error) => logError("cancel-after-inactivity", error));
      rejectInactivity(
        new Error(translate("后端超过 10 分钟没有响应，已请求停止")),
      );
    }, PROMPT_WATCHDOG_INTERVAL_MS);
    try {
      // Capture the close signal *before* starting the prompt: a connection
      // that closes while the prompt starts clears `pool.closedSignal`, and reading
      // it afterwards would miss the close and leave the turn waiting forever.
      // Only race a signal that exists -- the old `?? Promise.resolve()`
      // fallback resolved the race immediately and treated the turn as
      // finished when no connection had been established.
      const closed = pool.closedSignal;
      const prompt = conn.prompt(sessionId, content);
      const racers: Promise<unknown>[] = [prompt, inactivity];
      if (closed) racers.push(closed);
      return await Promise.race(racers);
    } finally {
      clearInterval(watchdog);
      lastActivityBySession.delete(activityKey);
    }
  }

  function syncRunning() {
    turns.syncRunning();
  }

  // Writes transcript view state only while `sessionId` is the active
  // session; writes for any other session are dropped. Accepts `null` so the
  // prompt error path can funnel its no-session case through the same guard.
  function patchActiveSession(
    sessionId: string | null,
    patch: ActiveSessionPatch,
    backendId?: string,
  ): void {
    if (backendId && backendScope() !== backendId) return;
    if (get().currentId !== sessionId) return;
    set(patch);
  }

  function isIdleSession(
    sessionId: string,
    backendId: string = backendScope(),
  ): boolean {
    return turns.isIdleSession(sessionId, backendId);
  }

  function notifyIdle(
    sessionId: string,
    backendId: string = backendScope(),
  ) {
    if (!isIdleSession(sessionId, backendId)) return;
    const key = scopedKey(sessionId, backendId);
    const waiters = idleWaiters.get(key);
    if (!waiters) return;
    idleWaiters.delete(key);
    for (const resolve of waiters) resolve();
  }

  function awaitIdle(
    sessionId: string,
    timeoutMs = 10000,
    backendId: string = backendScope(),
  ): Promise<boolean> {
    if (isIdleSession(sessionId, backendId)) return Promise.resolve(true);
    const key = scopedKey(sessionId, backendId);
    return new Promise((resolve) => {
      const waiters = idleWaiters.get(key) ?? new Set<() => void>();
      idleWaiters.set(key, waiters);
      let timer: ReturnType<typeof setTimeout>;
      const onIdle = () => {
        clearTimeout(timer);
        waiters.delete(onIdle);
        if (waiters.size === 0) idleWaiters.delete(key);
        resolve(true);
      };
      waiters.add(onIdle);
      timer = setTimeout(() => {
        waiters.delete(onIdle);
        if (waiters.size === 0) idleWaiters.delete(key);
        resolve(false);
      }, timeoutMs);
    });
  }

  async function quiesceSession(sessionId: string) {
    const key = scopedKey(sessionId);
    queuedBySession.delete(queuedKey(sessionId));
    if (get().currentId === sessionId) {
      syncQueued();
    } else {
      saveQueued(queuedBySession);
    }
    const running =
      turns.activeRunBySession.get(key) ||
      (get().currentId === sessionId && get().status === "streaming");
    if (!running) return;
    const settling = turnInFlight.get(key);
    if (get().currentId === sessionId) {
      await get().cancel();
    } else if (activeConnection()) {
      try {
        await activeConnection()!.cancel(sessionId);
      } catch {
        // The run may already have ended; waiting below is still safe.
      }
      turns.activeRunBySession.delete(key);
      turns.runningSessions.delete(key);
      syncRunning();
      notifyIdle(sessionId);
    }
    if (settling) {
      await Promise.race([
        settling,
        new Promise<void>((resolve) => {
          setTimeout(resolve, 5000);
        }),
      ]);
    } else {
      await awaitIdle(sessionId, 5000);
    }
  }

  function stopNotice(response: unknown): string | null {
    const reason = (response as { stopReason?: string } | undefined)?.stopReason;
    if (reason === "max_tokens")
      return translate("已达到输出上限，回复可能不完整");
    if (reason === "cancelled") return translate("已停止生成");
    return null;
  }

  /** Notices for a finished turn; the stop reason takes precedence. */
  function turnNotice(response: unknown, userId: string | null): string | null {
    const stop = stopNotice(response);
    if (stop) return stop;
    if (userId && turnWithoutTextReply(get().items, userId)) {
      return translate(
        "本轮没有文字回复：模型只进行了思考或工具调用。可展开「思考过程」查看，或发消息让它总结结果。",
      );
    }
    return null;
  }

  function suggestionContext(items: TranscriptItem[]): string {
    const parts: string[] = [];
    for (const item of items.slice(-8)) {
      const text = transcriptText(item).trim();
      if (!text) continue;
      const label =
        item.kind === "user"
          ? "User"
          : item.kind === "assistant"
            ? "Assistant"
            : "Other";
      parts.push(`${label}: ${text.slice(0, 600)}`);
    }
    return parts.join("\n\n").slice(-3000);
  }

  async function maybeSuggestQuestion(sessionId: string) {
    if (!getNextQuestionEnabled() || get().readOnly) return;
    if (get().currentId !== sessionId || get().status !== "ready") return;
    if ((queuedBySession.get(queuedKey(sessionId))?.length ?? 0) > 0) return;
    const context = suggestionContext(get().items);
    if (!context) return;
    let conn: AcpConnection;
    try {
      conn = await ensureConnection();
    } catch {
      return;
    }
    if (!conn.suggestQuestion) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const suggestion = await Promise.race([
        gooseOptional<string | null>("suggest", null, () =>
          conn.suggestQuestion!(sessionId, context),
        ),
        new Promise<null>((resolve) => {
          timer = setTimeout(() => resolve(null), 15_000);
        }),
      ]);
      if (!suggestion) return;
      if (get().currentId !== sessionId || get().status !== "ready") return;
      if ((queuedBySession.get(queuedKey(sessionId))?.length ?? 0) > 0) return;
      set({ suggestion });
    } catch {
      // Suggestions are best effort; failures stay silent.
    } finally {
      if (timer !== undefined) clearTimeout(timer);
    }
  }

  function providerReloadBusy(): boolean {
    const state = get();
    return (
      state.status === "streaming" ||
      state.permission !== null ||
      state.elicitation !== null ||
      state.running.length > 0 ||
      state.sideChat?.status === "streaming" ||
      state.sideChat?.status === "starting"
    );
  }

  async function applyProviderReload(): Promise<{
    status: "applied" | "deferred" | "skipped" | "failed";
    error?: string;
  }> {
    if (providerReloadRunning) return { status: "deferred" };
    providerReloadRunning = true;
    providerReconnectInFlight = true;
    try {
      const core = await import("@tauri-apps/api/core");
      await core.invoke("restart_backend");
      await reconnect.softReconnectAfterRestart();
      const boot = pool.bootstrap;
      if (boot) {
        runtimeKey = runtimeKeyOf(boot) ?? runtimeKey;
      }
      set({ notice: null });
      return { status: "applied" };
    } catch (error) {
      const message = errorMessage(error);
      set({ error: message, status: "error", notice: null });
      return { status: "failed", error: message };
    } finally {
      providerReconnectInFlight = false;
      providerReloadRunning = false;
    }
  }

  async function refreshBundledAfterProviderChange(): Promise<{
    status: "applied" | "deferred" | "skipped" | "failed";
    error?: string;
  }> {
    if (!isTauri()) return { status: "skipped" };
    if (backendScope() !== BUNDLED_BACKEND_ID) {
      set({ notice: translate("配置已更新；将在下次使用 goose（内置）时生效") });
      return { status: "skipped" };
    }
    if (providerReloadBusy()) {
      set({ notice: translate("配置已更新；当前回合或审批结束后自动重连生效") });
      if (providerReloadTimer === null) {
        const tick = () => {
          providerReloadTimer = null;
          if (providerReloadBusy()) {
            providerReloadTimer = setTimeout(tick, 500);
            return;
          }
          void applyProviderReload();
        };
        providerReloadTimer = setTimeout(tick, 500);
      }
      return { status: "deferred" };
    }
    return applyProviderReload();
  }

  /** Records the last backend scope actually read, for reconnect checks. */
  function rememberBackendScope(resolved: Bootstrap) {
    reconnect.rememberScope(resolved);
  }

  function syncPermissionState() {
    const sessionId = get().currentId;
    const sideSession = get().sideChat?.sessionId;
    const activeBackend = backendScope();
    let first = sessionId
      ? pendingPermissions.find(
          (pending) =>
            pending.sessionId === sessionId &&
            pending.backendId === activeBackend,
        )
      : undefined;
    let bubbled = false;
    const delegatedName = (sessionId: string, backendId: string) => {
      const delegated = get().delegatedSessions;
      return (
        delegated[`${backendId}:${sessionId}`] ??
        delegated[sessionId] ??
        undefined
      );
    };
    if (!first) {
      // Delegated child sessions are not the active session: bubble their
      // approval request to the parent UI with the child thread name.
      first = pendingPermissions.find(
        (pending) =>
          pending.sessionId !== sideSession &&
          delegatedName(pending.sessionId, pending.backendId) !== undefined,
      );
      bubbled = Boolean(first);
    }
    set({
      permission: first
        ? {
            title: first.request.toolCall?.title ?? "",
            options: first.request.options,
            kind: first.request.toolCall?.kind ?? undefined,
            requestId: first.requestId,
            details: formatDetails(first.request.toolCall?.rawInput),
            description: textFromToolCallContent(
              first.request.toolCall?.content,
            ),
            sessionId: first.sessionId,
            backendId: first.backendId,
            threadId: first.threadId,
            childThreadName: bubbled
              ? delegatedName(first.sessionId, first.backendId) ??
                sessionLabel(first.sessionId, first.backendId)
              : undefined,
            bridgeNotice: bridgePolicyNotice(first.request),
          }
        : null,
    });
    syncElicitation();
  }

  function syncSidePermissionState() {
    const side = get().sideChat;
    if (!side) return;
    const first = pendingPermissions.find(
      (pending) =>
        pending.sessionId === side.sessionId &&
        pending.backendId === backendScope(),
    );
    set((state) =>
      state.sideChat && state.sideChat.sessionId === side.sessionId
        ? {
            sideChat: {
              ...state.sideChat,
              permission: first
                ? {
                    title: first.request.toolCall?.title ?? "",
                    options: first.request.options,
                    kind: first.request.toolCall?.kind ?? undefined,
                    requestId: first.requestId,
                    details: formatDetails(first.request.toolCall?.rawInput),
                    description: textFromToolCallContent(
                      first.request.toolCall?.content,
                    ),
                    bridgeNotice: bridgePolicyNotice(first.request),
                  }
                : null,
            },
          }
        : {},
    );
  }

  async function cleanupStaleSideSession(
    conn: AcpConnection,
    backendId: string = backendScope(),
  ) {
    if (get().sideChat) return;
    const stale = storedSideSession();
    if (!stale) return;
    const key = scopedKey(stale, backendId);
    hiddenSessionIds.add(key);
    if (!conn.deleteSession) return;
    try {
      await conn.deleteSession(stale);
      hiddenSessionIds.delete(key);
      rememberSideSession(null);
    } catch {
      // Keep it hidden; the cleanup is retried on the next launch.
    }
  }

  function syncElicitation() {
    const sessionId = get().currentId;
    const activeBackend = backendScope();
    const active = sessionId
      ? pendingElicitations.find(
          (item) =>
            item.sessionId === sessionId && item.backendId === activeBackend,
        )
      : undefined;
    set({
      elicitation: active
        ? {
            sessionId: active.sessionId,
            backendId: active.backendId,
            threadId: active.threadId,
            request: active.request,
          }
        : null,
    });
  }

  function cancelPendingElicitations(sessionId?: string, backendId?: string) {
    const kept: typeof pendingElicitations = [];
    for (const pending of pendingElicitations.splice(0)) {
      if (
        (sessionId && pending.sessionId !== sessionId) ||
        (backendId && pending.backendId !== backendId)
      ) {
        kept.push(pending);
        continue;
      }
      pending.resolve({ action: "cancel" });
      if (pending.attentionId) {
        attentionItems = removeAttentionItem(
          attentionItems,
          pending.attentionId,
        );
      }
    }
    pendingElicitations.push(...kept);
    publishAttention();
    syncElicitation();
  }

  function resolveElicitation(
    action: "accept" | "decline" | "cancel",
    content?: Record<string, unknown>,
  ) {
    const shown = get().elicitation;
    if (!shown) return;
    const index = pendingElicitations.findIndex(
      (item) => item.request === shown.request,
    );
    if (index < 0) return;
    const [pending] = pendingElicitations.splice(index, 1);
    pending.resolve(
      action === "accept"
        ? ({ action: "accept", content } as CreateElicitationResponse)
        : ({ action } as CreateElicitationResponse),
    );
    if (pending.attentionId) {
      attentionItems = removeAttentionItem(
        attentionItems,
        pending.attentionId,
      );
      publishAttention();
    }
    syncElicitation();
  }

  function publishAttention() {
    saveAttentionItems(attentionItems);
    set({ attention: attentionItems });
  }

  function addAttention(item: AttentionItem) {
    // P0 T008: every attention item carries the backend that produced it, even
    // when the caller (e.g. a connection notification) did not set it.
    const attributed: AttentionItem = {
      ...item,
      backendId: item.backendId ?? backendScope(),
      threadId: item.threadId ?? threadIdFor(item.sessionId),
    };
    attentionItems = addAttentionItem(attentionItems, attributed);
    publishAttention();
  }

  function markSessionAttentionRead(sessionId: string) {
    const scope = backendScope();
    let changed = false;
    attentionItems = attentionItems.map((item) => {
      if (
        item.sessionId === sessionId &&
        (item.backendId === undefined || item.backendId === scope) &&
        !isTransientAttentionKind(item.kind) &&
        !item.read
      ) {
        changed = true;
        return { ...item, read: true };
      }
      return item;
    });
    if (changed) publishAttention();
  }

  function sessionLabel(
    sessionId: string,
    backendId: string = backendScope(),
  ): string {
    if (backendId === backendScope()) {
      const session = get().sessions.find(
        (item) => item.sessionId === sessionId,
      );
      const title = session?.title?.trim();
      if (title) return title;
      return sessionId;
    }
    const delegated = get().delegatedSessions;
    return (
      delegated[`${backendId}:${sessionId}`] ??
      delegated[sessionId]?.trim() ??
      sessionId
    ) || sessionId;
  }

  function resolvePermissionsForSession(
    sessionId: string,
    response: RequestPermissionResponse,
    backendId?: string,
  ) {
    const matches = (pending: { sessionId: string; backendId: string }) =>
      pending.sessionId === sessionId &&
      (backendId === undefined || pending.backendId === backendId);
    const hasPending = pendingPermissions.some(matches);
    const hasAttention = attentionItems.some(
      (item) =>
        item.sessionId === sessionId &&
        item.kind === "permission" &&
        (backendId === undefined || item.backendId === backendId),
    );
    if (!hasPending && !hasAttention) return;

    const remaining: typeof pendingPermissions = [];
    for (const pending of pendingPermissions) {
      if (matches(pending)) {
        recordApprovalTrace({
          sessionId: pending.sessionId,
          backendId: pending.backendId,
          title: pending.request.toolCall?.title ?? "",
          decision: "cancelled",
        });
        pending.resolve(response);
      } else {
        remaining.push(pending);
      }
    }
    pendingPermissions = remaining;
    attentionItems = removeAttentionForSession(
      attentionItems,
      sessionId,
      "permission",
      backendId,
    );
    publishAttention();
    syncPermissionState();
    syncSidePermissionState();
  }

  function resolveAllPermissions(response: RequestPermissionResponse) {
    for (const pending of pendingPermissions) {
      recordApprovalTrace({
        sessionId: pending.sessionId,
        backendId: pending.backendId,
        title: pending.request.toolCall?.title ?? "",
        decision: "cancelled",
      });
      pending.resolve(response);
    }
    pendingPermissions = [];
    attentionItems = attentionItems.filter(
      (item) => item.kind !== "permission",
    );
    publishAttention();
    syncPermissionState();
  }

  function backendScope(): string {
    return pool.bootstrap?.backendId || BUNDLED_BACKEND_ID;
  }

  /** Backend id used for session persistence and thread bindings: a remote
   * session is keyed by its connected SSH profile, not the bundled backend it
   * rides on. */
  function sessionBackendId(): string {
    const state = get();
    return sessionBackendIdFor(
      backendScope(),
      state.workspaceScope,
      state.remoteProfileId,
    );
  }

  function threadBackendId(backendId?: string): string {
    const active = backendScope();
    const candidate = backendId ?? active;
    return candidate === active
      ? sessionBackendIdFor(active, get().workspaceScope, get().remoteProfileId)
      : candidate;
  }

  function runtimeKeyOf(
    boot: Bootstrap | null | undefined,
  ): string | null {
    if (!boot) return null;
    return `${boot.backendId || BUNDLED_BACKEND_ID}:${boot.backendKind || "bundled"}:${boot.generation ?? 0}:${boot.incarnation ?? "legacy"}`;
  }

  /** Scopes runtime-only session maps so equal ACP session ids on different
   * backends never share running, run, queue or capture state. */
  function scopedKey(sessionId: string, backendId: string = backendScope()): string {
    return `${backendId}:${sessionId}`;
  }

  /** Stable Siduo thread id for an ACP session on a backend (defaults active). */
  function threadIdFor(
    sessionId: string,
    explicitBackendId?: string,
  ): string {
    const backendId = threadBackendId(explicitBackendId);
    return (
      threadIdBySession.get(`${backendId}:${sessionId}`) ??
      threadIdForSession(backendId, sessionId)
    );
  }

  function normalizeBackendKind(kind?: string): string | undefined {
    const normalized = kind?.trim().toLowerCase();
    return normalized || undefined;
  }

  function rememberBackendKind(backendId: string, kind?: string) {
    const normalized = normalizeBackendKind(kind);
    if (backendId && normalized) backendKinds.set(backendId, normalized);
  }

  function backendKindFor(backendId: string): string | undefined {
    if (!backendId || backendId === BUNDLED_BACKEND_ID) return "bundled";
    if (backendId === backendScope()) {
      const activeKind = normalizeBackendKind(pool.bootstrap?.backendKind);
      if (activeKind) return activeKind;
    }
    return backendKinds.get(backendId);
  }

  function hostIdForBackend(backendId: string): string {
    const kind = backendKindFor(backendId);
    return backendId !== BUNDLED_BACKEND_ID &&
      (kind === "websocket" || kind === "ssh")
      ? backendId
      : "local";
  }

  function workspaceScopeForBackend(backendId: string): "local" | "remote" {
    return backendKindFor(backendId) === "ssh" ? "remote" : "local";
  }

  /**
   * The workspace `HEAD` commit at the moment a fan-out lane's worktree is
   * created. `git worktree add` branches from exactly this commit, so it is
   * the lane's diff baseline (FR-005/AC-005): storing it keeps the change
   * size stable after the main workspace moves on. A read failure is not an
   * error here; the lane simply has no baseline and the panel says so.
   */
  async function workspaceHeadCommit(workspace: string): Promise<string | null> {
    if (!isTauri()) return null;
    try {
      const core = await import("@tauri-apps/api/core");
      const commits = await core.invoke<Array<{ hash?: string }>>(
        "workspace_git_log",
        { workspace, limit: 1 },
      );
      const hash = commits?.[0]?.hash?.trim();
      return hash ? hash : null;
    } catch {
      return null;
    }
  }

  async function ensureBackendKinds(): Promise<void> {
    if (!isTauri()) return;
    try {
      const core = await import("@tauri-apps/api/core");
      const list = await core.invoke<{
        profiles?: Array<{
          id?: string;
          transport?: { kind?: string };
        }>;
      }>("backend_list");
      for (const profile of list?.profiles ?? []) {
        if (profile?.id) {
          rememberBackendKind(profile.id, profile.transport?.kind);
        }
      }
    } catch {
      // Keep already known kinds; callers fall back to the local host.
    }
  }

  /** Loads persisted thread bindings so `threadIdFor` matches `threads.json`. */
  async function syncThreadIndex(): Promise<void> {
    if (!isTauri()) return;
    try {
      const file = await listThreads();
      for (const thread of file.threads) {
        if (thread.acpSessionId) {
          rememberThreadId(
            `${thread.backendId}:${thread.acpSessionId}`,
            thread.threadId,
          );
        }
      }
    } catch (error) {
      logError("thread-index", error);
    }
  }

  /**
   * Creates or finds the persisted SiduoThread binding for an ACP session
   * (FR-002). `acpSessionId` is replaceable; the thread id stays stable for
   * snapshots/attention. Falls back to the deterministic id outside Tauri.
   */
  async function ensureThreadBinding(
    sessionId: string,
    info?: { title?: string; cwd?: string },
    forcedThreadId?: string,
    handoff?: ThreadHandoff,
  ): Promise<string> {
    const backendId = sessionBackendId();
    const key = `${backendId}:${sessionId}`;
    const fallbackId = forcedThreadId ?? threadIdForSession(backendId, sessionId);
    rememberThreadId(key, fallbackId);
    if (!isTauri()) return fallbackId;
    try {
      const file = await listThreads();
      const existing = file.threads.find(
        (thread) =>
          thread.acpSessionId === sessionId && thread.backendId === backendId,
      );
      if (existing) {
        rememberThreadId(key, existing.threadId);
        return existing.threadId;
      }
      const threadId = forcedThreadId ?? fallbackId;
      const session = info ?? get().sessions.find((item) => item.sessionId === sessionId);
      const now = new Date().toISOString();
      await upsertThread({
        threadId,
        backendId,
        acpSessionId: sessionId,
        workspace: session?.cwd || get().workspace,
        workspaceScope: get().workspaceScope,
        hostId:
          get().workspaceScope === "remote"
            ? backendId
            : hostIdForBackend(backendId),
        title: session?.title?.trim() || translate("新会话"),
        relation: "main",
        isolation: { kind: "shared" },
        ...(handoff ? { handoff } : {}),
        createdAt: now,
        updatedAt: now,
      });
      rememberThreadId(key, threadId);
      return threadId;
    } catch (error) {
      logError("thread-bind", error);
      return fallbackId;
    }
  }

  /**
   * The backend a session id already belongs to in `threads.json`, when that is
   * not the active one. A foreign id must not be loaded on the active
   * connection (Claude Code would pass goose's date-counter id to
   * `claude -p --resume`) nor bound to the active backend again.
   */
  async function sessionOwnerBackend(
    sessionId: string,
    activeBackendId: string,
  ): Promise<string | null> {
    if (!isTauri()) return null;
    try {
      const file = await listThreads();
      const ownedHere = file.threads.some(
        (thread) =>
          thread.acpSessionId === sessionId &&
          thread.backendId === activeBackendId,
      );
      if (ownedHere) return null;
      const foreign = file.threads.find(
        (thread) =>
          thread.acpSessionId === sessionId &&
          thread.backendId !== activeBackendId,
      );
      return foreign?.backendId ?? null;
    } catch {
      return null;
    }
  }

  async function settleDelegationTurn(
    sessionId: string,
    reason: string,
    explicitBackendId?: string,
  ) {
    if (!isTauri()) return;
    try {
      const core = await import("@tauri-apps/api/core");
      const backendId = threadBackendId(explicitBackendId);
      let threadId = threadIdFor(sessionId, backendId);
      try {
        const file = await listThreads();
        const found = file.threads.find(
          (thread) =>
            thread.acpSessionId === sessionId &&
            thread.backendId === backendId,
        );
        if (found) threadId = found.threadId;
      } catch {
        // Fall back to the deterministic session→thread id.
      }
      await core.invoke("orchestration_settle_turn", { threadId, reason });
    } catch (error) {
      logError("orchestration-settle", error);
    }
  }

  function cancelBackendRequests(backendId: string) {
    const remainingPermissions: typeof pendingPermissions = [];
    for (const pending of pendingPermissions) {
      if (pending.backendId === backendId) {
        recordApprovalTrace({
          sessionId: pending.sessionId,
          backendId: pending.backendId,
          title: pending.request.toolCall?.title ?? "",
          decision: "cancelled",
        });
        pending.resolve({ outcome: { outcome: "cancelled" } });
      } else {
        remainingPermissions.push(pending);
      }
    }
    pendingPermissions = remainingPermissions;
    attentionItems = attentionItems.filter(
      (item) =>
        !(
          item.backendId === backendId &&
          (item.kind === "permission" || item.kind === "elicitation")
        ),
    );
    publishAttention();
    syncPermissionState();

    const remainingElicitations: typeof pendingElicitations = [];
    for (const pending of pendingElicitations) {
      if (pending.backendId === backendId) {
        pending.resolve({ action: "cancel" });
      } else {
        remainingElicitations.push(pending);
      }
    }
    pendingElicitations.splice(
      0,
      pendingElicitations.length,
      ...remainingElicitations,
    );
    syncElicitation();
  }

  function clearBackendRunningSessions(scope: string) {
    const prefix = `${scope}:`;
    const runningIds = [...turns.runningSessions]
      .filter((key) => key.startsWith(prefix))
      .map((key) => key.slice(prefix.length));
    for (const sessionId of runningIds) {
      const key = scopedKey(sessionId, scope);
      void settleDelegationTurn(sessionId, "disconnected", scope);
      turns.activeRunBySession.delete(key);
      turns.runningSessions.delete(key);
      notifyIdle(sessionId, scope);
    }
    if (runningIds.length > 0) syncRunning();
  }

  /** Drops one backend's connection and cancels only that backend's work. */
  function handleClosedConnection(scope: string, conn: AcpConnection) {
    pool.flush(conn);
    clearBackendProtocolCaches(scope);
    if (pool.connections.get(scope) === conn) {
      pool.connections.delete(scope);
      pool.connectingByBackend.delete(scope);
      if (backendScope() === scope) {
        pool.connecting = null;
        pool.closedSignal = null;
      }
    }
    clearBackendRunningSessions(scope);
    cancelBackendRequests(scope);
  }

  /**
   * Transport close handler for the active connection (the pool has already
   * checked that the connection is neither discarded nor a stale retry). Drops
   * the dead connection, surfaces a streaming interruption, rejects the close
   * signal and schedules a reconnect when the active backend lost its link.
   */
  function handleTransportClosed(
    scope: string,
    conn: AcpConnection,
    rejectClosed: (error: Error) => void,
  ) {
    handleClosedConnection(scope, conn);
    const activeDisconnected =
      backendScope() === scope && !pool.connections.has(scope);
    const wasStreaming =
      activeDisconnected && get().status === "streaming";
    if (wasStreaming) {
      publishLocalEvent("error", null, {
        message: translate("连接已断开"),
        reconnecting: true,
      });
      set((state) => ({
        items: [
          ...state.items,
          {
            kind: "error",
            id: uniqueId("error"),
            text: translate("连接已断开，正在重连…"),
          },
        ],
      }));
    }
    rejectClosed(new Error(translate("连接已断开，请重连")));
    if (activeDisconnected) {
      if (wasStreaming) reconnect.markInterrupted();
      reconnect.schedule();
    }
  }

  /** Drops per-backend diagnostic caches whose keys belong to a dead runtime. */
  function clearBackendProtocolCaches(backendId: string) {
    clearRetainedUpdatesForBackend(backendId);
    resetCapabilityProbesFor(backendId);
  }

  /** The connection for the backend the UI is bound to (single active in P0). */
  function activeConnection(): AcpConnection | null {
    return pool.activeConnection();
  }

  /**
   * MCP entries for `session/new`/`session/load`. `pool.bootstrap` is authoritative
   * once connected, so the current scope decides it; only the bundled backend
   * inherits the local set (FR-017/AC-018).
   */
  /**
   * Switches the active backend through the one user-facing path: a switch
   * while a reply is streaming asks first, then selects and resets. Returns
   * false when the user declined or the switch failed (error is reported).
   */
  async function selectBackendWithConfirm(target: string): Promise<boolean> {
    if (target === backendScope()) return true;
    if (
      get().status === "streaming" &&
      isConfirmHostMounted() &&
      !(await confirmDialog({
        title: translate("当前正在生成回复，切换后端会中断它；确定继续吗？"),
        confirmLabel: translate("确认"),
        destructive: true,
      }))
    ) {
      return false;
    }
    try {
      const core = await import("@tauri-apps/api/core");
      await core.invoke("backend_select", { id: target });
      await get().resetBackend();
      return true;
    } catch (error) {
      set({ error: errorMessage(error) });
      return false;
    }
  }

  async function resolveMcpServers(
    backendId: string = backendScope(),
    workspaceId?: string,
  ): Promise<McpServer[]> {
    if (!isTauri()) return toAcpMcpServersForBackend(backendId);
    if (!isFeatureEnabled("SharedLibrary")) {
      return backendId === BUNDLED_BACKEND_ID
        ? toAcpMcpServersForBackend(backendId)
        : [];
    }
    try {
      const core = await import("@tauri-apps/api/core");
      if (backendId !== BUNDLED_BACKEND_ID && !backendKindFor(backendId)) {
        await ensureBackendKinds();
      }
      return await loadMcpServersForGrant(
        (command, args) => core.invoke(command, args),
        backendId,
        hostIdForBackend(backendId),
        workspaceId || get().workspace || undefined,
      );
    } catch (error) {
      logError("mcp-resolve", error);
      // SharedLibrary routes every backend — bundled included — through the
      // host registry and per-backend grants. A failed lookup must fail closed
      // instead of silently handing the legacy local set to the bundled
      // backend, which would bypass its grant.
      return [];
    }
  }

  function bindConnectionHandlers(conn: AcpConnection, scope: string) {
    const notifications = registerConnectionNotifications(conn, {
      get,
      set,
      uniqueId,
      openReplayCaptures: sessions.openReplayCaptures,
      replayCaptures: sessions.replayCaptures,
      lastActivityBySession,
      pendingCheckpoints,
      racedCheckpoints,
      pendingSteerMessages: turns.pendingSteerMessages,
      activeRunBySession: turns.activeRunBySession,
      failedSessions: turns.failedSessions,
      runningSessions: turns.runningSessions,
      sessionSnapshots,
      threadIdFor: (sessionId) => threadIdFor(sessionId, scope),
      syncRunning,
      notifyIdle,
      resolvePermissionsForSession,
      cancelPendingElicitations,
      patchActiveSession,
      sessionLabel: (sessionId, backendId) => sessionLabel(sessionId, backendId),
      addAttention,
      onTurnEnded: (sessionId, failed) => {
        void settleDelegationTurn(
          sessionId,
          failed ? "error" : "completed",
          scope,
        );
      },
      backendId: scope,
      runtimeKey: (sessionId) => scopedKey(sessionId, scope),
      isActiveBackend: () => backendScope() === scope,
      isCurrentConnection: () => pool.connections.get(scope) === conn,
    });
    pool.setFlusher(conn, notifications.flush);
    conn.onPermissionRequest((request) => {
      const candidate = request;
      const target = candidate?.sessionId;
      if (pool.connections.get(scope) !== conn) {
        return Promise.resolve({
          outcome: { outcome: "cancelled" },
        } as RequestPermissionResponse);
      }
      if (
        typeof target !== "string" ||
        !Array.isArray(candidate?.options) ||
        candidate.options.length === 0
      ) {
        return Promise.resolve({
          outcome: { outcome: "cancelled" },
        } as RequestPermissionResponse);
      }
      const sideSession = get().sideChat?.sessionId;
      if (scope === backendScope() && sideSession && target === sideSession) {
        lastActivityBySession.set(scopedKey(target, scope), Date.now());
        return new Promise<RequestPermissionResponse>((resolve) => {
          pendingPermissions.push({
            attentionId: "",
            requestId: uniqueId("permission"),
            sessionId: target,
            backendId: scope,
            threadId: threadIdFor(target, scope),
            request: candidate,
            resolve,
          });
          syncSidePermissionState();
        });
      }
      lastActivityBySession.set(scopedKey(target, scope), Date.now());
      return new Promise<RequestPermissionResponse>((resolve) => {
        const attentionId = uniqueId("attention");
        const threadId = threadIdFor(target, scope);
        pendingPermissions.push({
          attentionId,
          requestId: uniqueId("permission"),
          sessionId: target,
          backendId: scope,
          threadId,
          request: candidate,
          resolve,
        });
        addAttention({
          id: attentionId,
          sessionId: target,
          kind: "permission",
          title: candidate.toolCall?.title ?? "",
          summary: sessionLabel(target, scope),
          createdAt: Date.now(),
          read: false,
          backendId: scope,
          threadId,
        });
        syncPermissionState();
      });
    });
    conn.onElicitationRequest?.((request) => {
      if (pool.connections.get(scope) !== conn) {
        return Promise.resolve({ action: "cancel" } as CreateElicitationResponse);
      }
      const sideChatSession =
        scope === backendScope() ? get().sideChat?.sessionId : undefined;
      const requestedSession = (request as { sessionId?: string }).sessionId;
      if (
        sideChatSession &&
        typeof requestedSession === "string" &&
        requestedSession === sideChatSession
      ) {
        // Side chat is a hidden fork with no elicitation UI; decline instead
        // of parking the request in the main funnel where it could never be
        // answered and clicking its attention item would open the fork.
        set({ notice: translate("侧边对话中的表单提问已自动取消") });
        return Promise.resolve({ action: "cancel" } as CreateElicitationResponse);
      }
      return new Promise<CreateElicitationResponse>((resolve) => {
        const sessionId = (request as { sessionId?: string }).sessionId ?? "";
        const attentionId = sessionId ? uniqueId("attention") : "";
        const threadId = sessionId ? threadIdFor(sessionId, scope) : undefined;
        if (sessionId) {
          lastActivityBySession.set(scopedKey(sessionId, scope), Date.now());
        }
        pendingElicitations.push({
          attentionId,
          sessionId,
          backendId: scope,
          threadId,
          request,
          resolve,
        });
        if (sessionId) {
          const title = (
            request as {
              requestedSchema?: { title?: string | null } | null;
            }
          ).requestedSchema?.title?.trim();
          addAttention({
            id: attentionId,
            sessionId,
            kind: "elicitation",
            title: title ?? "",
            summary: sessionLabel(sessionId, scope),
            createdAt: Date.now(),
            read: false,
            backendId: scope,
            threadId,
          });
        }
        syncElicitation();
      });
    });
  }

  /**
   * Effective capability of the tracked handshake plus the probe the last call
   * recorded (TECH.md §5, compat §3/§6). `unknown` still attempts: only a
   * deterministic `off` or a failed probe stops the request.
   */
  function backendAvailability(family: CapabilityId): Availability {
    const info = get().backendInfo;
    return effectiveAvailability(
      family,
      info?.agentInfo ?? null,
      info?.agentCapabilities ?? null,
    );
  }

  /**
   * User-initiated goose action: unsupported means the same localized error the
   * absent-method branch already throws, so callers keep their catch behavior.
   * `family: null` covers methods with no capability row yet.
   */
  async function gooseAction<T>(
    family: CapabilityId | null,
    label: string,
    call: () => Promise<T>,
  ): Promise<T> {
    if (family && backendAvailability(family) === "off") {
      throw new Error(
        translate("当前后端不支持{label}", { label: translate(label) }),
      );
    }
    const target = capabilityIdentity();
    const result = await safeRequest(call);
    if (!result.supported) {
      if (family) recordCapabilityProbeFor(family, false, target);
      throw new Error(
        translate("当前后端不支持{label}", { label: translate(label) }),
      );
    }
    if (family) recordCapabilityProbeFor(family, true, target);
    return result.result;
  }

  /**
   * Passive goose fetch: unsupported means the caller's fallback, with no error
   * banner — the semantics the optional features already had.
   */
  async function gooseOptional<T>(
    family: CapabilityId | null,
    fallback: T,
    call: () => Promise<T>,
  ): Promise<T> {
    if (family && backendAvailability(family) === "off") return fallback;
    const target = capabilityIdentity();
    const result = await safeRequest(call);
    if (!result.supported) {
      if (family) recordCapabilityProbeFor(family, false, target);
      return fallback;
    }
    if (family) recordCapabilityProbeFor(family, true, target);
    return result.result;
  }

  /** Records one finished turn into the local metrics snapshot (FR-008). */
  function recordTurnMetrics(
    backendId: string,
    sessionId: string,
    response: unknown,
  ) {
    const stopReason = (
      response as { stopReason?: string } | undefined
    )?.stopReason;
    if (stopReason === "cancelled") return;
    const turn = get().usageBySession[sessionId]?.turn;
    recordTurnCompleted({
      backendId,
      totalTokens: turn?.total ?? 0,
      costUsd: turn?.cost ?? 0,
      costKnown: turn?.costKnown ?? false,
    });
  }

  async function promptNow(
    text: string,
    attachments: PromptAttachment[] = [],
  ) {
    cancelReconnect();
    const sessionEpoch = pool.epoch;
    // Audit C1: every runtime map touch below must stay in the backend that
    // owned the turn when it started. `scopedKey(sessionId)` and
    // `backendScope()` re-read the live scope, so a backend switch mid-turn
    // would clean up (or cancel permissions of) the *new* backend's session.
    const turnBackendId = backendScope();
    const startWorkspace = get().workspace;
    let sessionId: string | null = get().currentId;
    let checkpoint: Promise<string | null> | null = null;
    let turnGeneration: { key: string; value: number } | null = null;
    const turnSettled: { fn: (() => void) | null } = { fn: null };
    let settledPromise: Promise<void> | null = null;
    const staleTurn = () => turns.isStale(turnGeneration);
    try {
      let conn = await ensureConnection();
      if (!sessionId) {
        await get().newSession();
        sessionId = get().currentId;
        conn = await ensureConnection();
      }
      if (!sessionId) throw new Error(translate("没有可用的会话"));
      if (get().currentId !== sessionId) {
        if (get().workspace !== startWorkspace) {
          set({ notice: translate("工作区已切换，消息未发送") });
          return;
        }
        enqueueMessage(sessionId, text, attachments);
        return;
      }

      const activeKey = scopedKey(sessionId, turnBackendId);
      // Another prompt for this session may have won the dial race while both
      // callers awaited `ensureConnection`; queue this one instead of starting
      // a concurrent turn for the same session.
      if (get().status === "streaming") {
        enqueueMessage(sessionId, text, attachments);
        return;
      }
      turnGeneration = turns.beginTurn(activeKey);
      settledPromise = new Promise<void>((resolve) => {
        turnSettled.fn = resolve;
      });
      turnInFlight.set(activeKey, settledPromise);
      checkpoint = checkpointTurn(startWorkspace, sessionId, turnBackendId);
      // The turn boundary is also the hook boundary (FR-009): the entry in the
      // project's `.claude/settings.json` carries a ticket that only this turn
      // may present. Fired without awaiting so a slow disk never delays a turn.
      void beginGovernanceTurn(
        startWorkspace,
        sessionId,
        turnBackendId,
        get().backendStatus?.kind,
      );
      pendingCheckpoints.add(activeKey);
      const checkpointPromise = checkpoint;
      pendingCheckpointPromises.set(activeKey, checkpointPromise);
      void checkpointPromise.then(() => {
        if (
          pendingCheckpointPromises.get(activeKey) === checkpointPromise
        ) {
          pendingCheckpoints.delete(activeKey);
        }
      });
      racedCheckpoints.delete(activeKey);

      const localUserId = uniqueId("user");
      set((state) => ({
        status: "streaming",
        notice: null,
        suggestion: null,
        items: [
          ...state.items,
          {
            kind: "user",
            id: localUserId,
            text,
            pendingEcho: true,
            attachments:
              attachments.length > 0
                ? attachments.map((attachment) => ({
                    name: attachment.name,
                    kind: attachment.kind,
                    mimeType: attachment.mimeType,
                    dataUrl: attachment.dataUrl,
                    text: attachment.text,
                  }))
                : undefined,
          },
        ],
      }));
      turns.runningSessions.add(activeKey);
      syncRunning();
      set((state) => ({
        usageBySession: {
          ...state.usageBySession,
          [sessionId as string]: resetTurn(
            state.usageBySession[sessionId as string],
          ) ?? { session: emptyUsageTotals(), turn: emptyUsageTotals() },
        },
      }));

      const blocks = promptContent(text, attachments);
      const statusLine = getModelStatusLineEnabled()
        ? harnessStatusLine(
            get().usage,
            get().usageBySession[sessionId]?.session ?? null,
          )
        : null;
      if (statusLine) blocks.unshift({ type: "text", text: statusLine });
      const response = await promptWithWatchdog(conn, sessionId, blocks);
      // A late return from a cancelled/superseded turn must not touch the
      // state of the turn that replaced it (B5).
      if (staleTurn()) return;
      pool.flush(conn);
      recordTurnMetrics(turnBackendId, sessionId, response);
      await settleDelegationTurn(sessionId, "completed", turnBackendId);
      const promptMessageId = (
        response as
          | {
              _meta?: { goose?: { promptMessageId?: unknown } } | null;
            }
          | undefined
      )?._meta?.goose?.promptMessageId;
      if (typeof promptMessageId === "string" && promptMessageId) {
        patchActiveSession(
          sessionId,
          (state) => ({
            items: state.items.map((item) =>
              item.id === localUserId && item.kind === "user"
                ? { ...item, messageId: item.messageId ?? promptMessageId }
                : item,
            ),
          }),
          turnBackendId,
        );
      }
      await loadSessions(conn, sessionEpoch);
      turns.activeRunBySession.delete(activeKey);
      if (
        get().currentId === sessionId &&
        backendScope() === turnBackendId
      ) {
        if (get().status === "streaming") {
          set({ status: "ready" });
        }
        void get().loadContextReport(sessionId);
        const notice = turnNotice(response, localUserId);
        if (notice) set({ notice });
        await drainQueue(sessionId);
        void maybeSuggestQuestion(sessionId);
      }
    } catch (error) {
      if (staleTurn()) return;
      recordTurnFailed();
      if (sessionId) {
        void settleDelegationTurn(sessionId, "error", turnBackendId);
        turns.activeRunBySession.delete(scopedKey(sessionId, turnBackendId));
        turns.failedSessions.add(scopedKey(sessionId, turnBackendId));
        resolvePermissionsForSession(
          sessionId,
          { outcome: { outcome: "cancelled" } },
          turnBackendId,
        );
        cancelPendingElicitations(sessionId, turnBackendId);
      }
      if (
        sessionId &&
        get().currentId === sessionId &&
        backendScope() === turnBackendId
      ) {
        patchActiveSession(
          sessionId,
          {
            status: "error",
            error: errorMessage(error),
          },
          turnBackendId,
        );
      } else if (
        sessionId &&
        get().sessions.some((session) => session.sessionId === sessionId)
      ) {
        attentionItems = removeAttentionForSession(
          attentionItems,
          sessionId,
          "done",
          turnBackendId,
        );
        addAttention({
          id: uniqueId("attention"),
          sessionId,
          kind: "error",
          title: "",
          summary: sessionLabel(sessionId, turnBackendId),
          createdAt: Date.now(),
          read: false,
          backendId: turnBackendId,
        });
      }
    } finally {
      const stale = staleTurn();
      if (sessionId && !stale) {
        const key = scopedKey(sessionId, turnBackendId);
        turns.runningSessions.delete(key);
        syncRunning();
        notifyIdle(sessionId, turnBackendId);
      }
      if (sessionId && checkpoint) {
        const key = scopedKey(sessionId, turnBackendId);
        const checkpointId = await checkpoint;
        let raced = false;
        if (!stale) {
          pendingCheckpoints.delete(key);
          pendingCheckpointPromises.delete(key);
          raced = racedCheckpoints.delete(key);
        } else {
          raced = racedCheckpoints.has(key);
        }
        if (checkpointId) {
          if (raced) {
            await markSnapshotRaced(
              startWorkspace,
              sessionId,
              checkpointId,
              turnBackendId,
            );
          }
          await finishTurn(startWorkspace, sessionId, checkpointId, turnBackendId);
        }
      } else if (sessionId) {
        const key = scopedKey(sessionId, turnBackendId);
        if (!stale) {
          pendingCheckpoints.delete(key);
          pendingCheckpointPromises.delete(key);
          racedCheckpoints.delete(key);
        }
      }
      if (sessionId) {
        // The ticket dies with the turn; a hook entry left behind by a crashed
        // turn presents a retired ticket and is denied.
        void endGovernanceTurn(startWorkspace, sessionId, turnBackendId);
      }
      if (turnGeneration && !stale) turns.finishGeneration(turnGeneration);
      if (sessionId && turnSettled.fn) {
        const key = scopedKey(sessionId, turnBackendId);
        if (turnInFlight.get(key) === settledPromise) {
          turnInFlight.delete(key);
        }
        turnSettled.fn();
      }
    }
  }

  /**
   * Releases the scope a remote session claimed, however it ended: a disconnect
   * event, a failed dial, or an explicit user action. Idempotent — the snapshot is
   * taken once at dial time and dropped here, so the `remote://changed` handler and
   * a command's own follow-up cannot switch twice.
   */
  async function releaseRemoteScope(): Promise<void> {
    remoteWorkspacePath = null;
    const before = scopeBeforeRemote;
    scopeBeforeRemote = null;
    if (!before) {
      // None of our sessions ever claimed the scope. `pool.bootstrap()` derives
      // `workspace_scope` from the active backend's kind, so an SSH backend rests in
      // "remote" of its own accord, and rewriting that to "local" would free the write
      // panels against a directory the backend is still serving.
      return;
    }
    if (get().workspaceScope === before.scope && get().workspace === before.workspace) return;
    if (!before.workspace) {
      set({ workspaceScope: before.scope });
      return;
    }
    await get().enterScope(before.scope, before.workspace);
  }

  function lastAssistantOutput(items: TranscriptItem[]): string {
    const texts: string[] = [];
    for (const item of items) {
      if (item.kind === "assistant" && item.text?.trim()) texts.push(item.text);
    }
    return texts.join("\n").trim();
  }

  async function runCollaboration(input: {
    template: CollaborationTemplate;
    task: string;
    backendIds: string[];
    isolation: CollaborationIsolation;
  }): Promise<{ run: CollaborationRun; error?: string }> {
    if (!isTauri()) throw new Error(translate("当前环境不支持协作模板"));
    if (get().readOnly) throw new Error(translate("只读连接无法启动协作模板"));
    if (collaborationRunning) throw new Error(translate("已有协作模板正在运行"));
    const baseWorkspace = get().workspace;
    if (!baseWorkspace) throw new Error(translate("请先选择工作区"));
    if (get().workspaceScope !== "local") {
      throw new Error(translate("远程工作区暂不支持协作模板"));
    }
    if (!input.task.trim()) throw new Error(translate("请输入协作任务"));
    if (
      input.template.stages.length === 0 ||
      input.template.stages.length !== input.backendIds.length
    ) {
      throw new Error(translate("协作模板阶段与后端不匹配"));
    }
    const core = await import("@tauri-apps/api/core");
    const backendList = await core.invoke<{ profiles?: BackendProfile[] }>(
      "backend_list",
    );
    const precheck = validateCollaborationStages(
      input.template.stages,
      input.backendIds,
      backendList?.profiles ?? [],
    );
    if (!precheck.ok) {
      const issue = precheck.issue;
      const reason =
        issue.reason === "missing"
          ? translate("不存在")
          : issue.reason === "untrusted"
            ? translate("未信任")
            : issue.reason === "terminal"
              ? translate("终端托管")
              : translate("SSH 远程");
      throw new Error(
        translate("阶段 {role} 的后端 {backend} 不可用：{reason}", {
          role: roleLabel(issue.role),
          backend: issue.backendId || translate("(未选择)"),
          reason,
        }),
      );
    }
    const originalBackendId = backendScope();
    const previousRuns = loadCollaborationRuns();
    const code = `${Date.now().toString(36)}${Math.floor(Math.random() * 46656).toString(36)}`;
    const runId = `collab-${code}`;
    const parentThreadId = runId;
    const createdAt = new Date().toISOString();
    const run: CollaborationRun = {
      id: runId,
      templateName: input.template.name,
      createdAt,
      baseWorkspace,
      isolation: input.isolation,
      parentThreadId,
      stages: input.template.stages.map((stage, index) => ({
        role: stage.role,
        backendId: input.backendIds[index],
        status: "pending",
      })),
    };
    collaborationAbort = false;
    collaborationCancelledStages.clear();
    collaborationRunning = true;
    const activeTrack: ActiveCollaborationRun = {
      runId,
      run,
      stages: [],
      worktrees: [],
      currentIndex: -1,
      originalBackendId,
      baseWorkspace,
    };
    activeCollaboration = activeTrack;

    /** Mark running/pending stages cancelled and cancel a registered task. */
    async function settleCancelled(
      tracked?: ActiveCollaborationStageTask,
      /** When set, only this stage index is cancelled (per-stage cancel, AC-004). */
      onlyIndex?: number,
    ): Promise<void> {
      for (let i = 0; i < run.stages.length; i += 1) {
        // Per-stage cancel: leave other pending stages untouched so they keep running.
        if (onlyIndex !== undefined && i !== onlyIndex) continue;
        const stageResult = run.stages[i];
        if (stageResult.status === "running") {
          stageResult.status = "cancelled";
          if (stageResult.finishedAt === undefined) {
            stageResult.finishedAt = Date.now();
          }
        } else if (stageResult.status === "pending") {
          stageResult.status = "cancelled";
        }
      }
      if (
        tracked &&
        tracked.started &&
        !tracked.finished &&
        !tracked.cancelled
      ) {
        tracked.cancelled = true;
        try {
          await core.invoke("orchestration_collaboration_cancel", {
            taskId: tracked.taskId,
          });
        } catch (error) {
          logError("collaboration-task-cancel", error);
        }
      }
      saveCollaborationRun(run);
    }

    /**
     * Commit a preserved execute worktree's changes to its branch (FR-014).
     * On success the commit hash is recorded on the worktree and the caller
     * then removes the worktree directory (the branch keeps the commit). On
     * failure the worktree is left in place (`removed` stays false) and the
     * reason is stored on the stage's change as `unavailable` — the现场 is
     * never lost and the user sees why.
     */
    async function commitPreservedWorktree(
      entry: ActiveCollaborationWorktree,
    ): Promise<void> {
      try {
        if (
          normalizeWorkspacePath(get().workspace) !==
          normalizeWorkspacePath(entry.baseWorkspace)
        ) {
          await setActiveWorkspace(entry.baseWorkspace);
        }
      } catch (error) {
        logError("collaboration-commit-workspace", error);
      }
      try {
        const hash = await core.invoke<string | null>(
          "workspace_git_worktree_commit",
          {
            workspace: entry.baseWorkspace,
            path: entry.path,
            message: `collaboration stage ${entry.role}`,
          },
        );
        entry.commitHash = hash ?? undefined;
      } catch (error) {
        // Commit failed: keep the worktree alive and surface the reason.
        entry.commitFailed = true;
        const reason = errorMessage(error);
        const stage = run.stages.find((s) => s.workspace === entry.path);
        if (stage) {
          stage.change = {
            kind: "unavailable",
            reason: `${translate("提交失败，工作树已保留")}：${reason}`,
          };
          saveCollaborationRun(run);
        }
        logError("collaboration-commit", error);
      }
    }

    /**
     * Remove a stage worktree after its turn has ended. The backend command
     * requires the base workspace to be active, so sync it back first; any
     * failure is logged and never changes the stage result.
     */
    async function removeStageWorktree(
      entry: ActiveCollaborationWorktree,
    ): Promise<void> {
      if (entry.removed) return;
      try {
        if (
          normalizeWorkspacePath(get().workspace) !==
          normalizeWorkspacePath(entry.baseWorkspace)
        ) {
          await setActiveWorkspace(entry.baseWorkspace);
        }
      } catch (error) {
        logError("collaboration-worktree-workspace", error);
      }
      try {
        await core.invoke("workspace_git_worktree_remove", {
          workspace: entry.baseWorkspace,
          path: entry.path,
        });
      } catch (error) {
        logError("collaboration-worktree-remove", error);
      }
      entry.removed = true;
    }

    /**
     * Capture what a stage left in its worktree (FR-012). Runs BEFORE the
     * worktree is removed. `none` means genuinely no change; `unavailable`
     * carries the reason instead of fabricating numbers.
     */
    async function captureStageChange(
      entry: ActiveCollaborationWorktree,
    ): Promise<CollaborationStageChange> {
      if (!entry.baseCommit) {
        return {
          kind: "unavailable",
          reason: translate("未捕获基线提交，无法统计改动"),
        };
      }
      try {
        if (
          normalizeWorkspacePath(get().workspace) !==
          normalizeWorkspacePath(entry.baseWorkspace)
        ) {
          await setActiveWorkspace(entry.baseWorkspace);
        }
      } catch (error) {
        logError("collaboration-change-workspace", error);
      }
      try {
        const stat = await core.invoke<{
          files: { path: string; added: number; removed: number; untracked: boolean }[];
          changed_files: number;
          added: number;
          removed: number;
          truncated: boolean;
        }>("workspace_git_worktree_diff_stat", {
          workspace: entry.baseWorkspace,
          path: entry.path,
          base: entry.baseCommit,
        });
        if (!stat.files.length) {
          return { kind: "none" };
        }
        return {
          kind: "captured",
          base: entry.baseCommit,
          files: stat.files.map((f) => ({
            path: f.path,
            added: f.added,
            removed: f.removed,
            untracked: f.untracked,
          })),
          changedFiles: stat.changed_files,
          added: stat.added,
          removed: stat.removed,
          truncated: stat.truncated,
          worktreePath: entry.path,
        };
      } catch (error) {
        return { kind: "unavailable", reason: errorMessage(error) };
      }
    }

    async function finishStageTask(
      tracked: ActiveCollaborationStageTask,
      outcome: "succeeded" | "failed",
      resultText: string,
    ): Promise<void> {
      await core.invoke("orchestration_collaboration_finish", {
        taskId: tracked.taskId,
        dispatchId: tracked.dispatchId,
        outcome,
        result: resultText,
      });
      tracked.finished = true;
    }

    let topError: string | undefined;
    try {
      const firstBackend = input.backendIds[0] ?? "";
      if (!firstBackend) throw new Error(translate("请为每个阶段选择后端"));
      try {
        await upsertThread({
          threadId: parentThreadId,
          backendId: firstBackend,
          workspace: baseWorkspace,
          workspaceScope: workspaceScopeForBackend(firstBackend),
          hostId: hostIdForBackend(firstBackend),
          title: translate("协作：{name}", {
            name: translate(input.template.name),
          }).slice(0, 200),
          relation: "main",
          createdAt,
          updatedAt: createdAt,
        });
      } catch (error) {
        logError("collaboration-parent-thread", error);
      }
      recordCollaborationTasks(1);
      saveCollaborationRun(run);
      let previousOutput = "";
      let previousArtifact: CollaborationArtifact | undefined;
      for (let index = 0; index < input.template.stages.length; index += 1) {
        if (collaborationAbort) {
          await settleCancelled();
          break;
        }
        // AC-004: cancel a single stage → mark it cancelled and keep running
        // the remaining stages (other stages' results are preserved).
        if (collaborationCancelledStages.has(index)) {
          const skipped = run.stages[index];
          if (skipped && skipped.status === "pending") {
            skipped.status = "cancelled";
            skipped.finishedAt = Date.now();
            saveCollaborationRun(run);
          }
          continue;
        }
        const stage = input.template.stages[index];
        const result = run.stages[index];
        result.status = "running";
        result.startedAt = Date.now();
        saveCollaborationRun(run);
        activeTrack.currentIndex = index;
        let stageWorktree: ActiveCollaborationWorktree | null = null;
        let tracked: ActiveCollaborationStageTask | undefined;
        try {
          const stageBackend = stage?.backendId;
          if (!stageBackend) throw new Error(translate("请为每个阶段选择后端"));
          if (workspaceScopeForBackend(stageBackend) !== "local") {
            throw new Error(translate("远程后端暂不支持协作模板"));
          }
          if (backendScope() !== stageBackend) {
            await core.invoke("backend_select", { id: stageBackend });
            await get().resetBackend();
            if (get().status === "error" || get().error) {
      throw new Error(get().error ?? translate("切换后端失败"));
            }
          }
          let stageWorkspace = baseWorkspace;
          if (
            input.isolation === "worktree" &&
            normalizeWorkspacePath(get().workspace) !==
              normalizeWorkspacePath(baseWorkspace)
          ) {
            await get().setWorkspace(baseWorkspace);
          }
          if (input.isolation === "worktree") {
            const name = `collab-${code.slice(-10)}-${index}`;
            // FR-012: the diff baseline is the HEAD this worktree branches
            // from, read before `git worktree add` runs (same contract as
            // fan-out AC-005). Without it the change stat would drift.
            const baseCommit = await workspaceHeadCommit(baseWorkspace);
            stageWorkspace = await core.invoke<string>(
              "workspace_git_worktree_create",
              { workspace: baseWorkspace, name },
            );
            stageWorktree = {
              baseWorkspace,
              path: stageWorkspace,
              baseCommit,
              removed: false,
              role: stage.role,
              preserved: false,
            };
            activeTrack.worktrees.push(stageWorktree);
            await get().setWorkspace(stageWorkspace);
          }
          const threadId = `${runId}-${index}`;
          nextNewSessionThreadId = threadId;
          try {
            await get().newSession(undefined, undefined, stageBackend);
          } finally {
            nextNewSessionThreadId = null;
          }
          if (get().status === "error" || get().error) {
      throw new Error(get().error ?? translate("阶段会话创建失败"));
          }
          const sessionId = get().currentId;
          if (!sessionId) throw new Error(translate("阶段会话未创建"));
          result.threadId = threadId;
          result.sessionId = sessionId;
          result.workspace = stageWorkspace;
          try {
            await upsertThread({
              threadId,
              backendId: stageBackend,
              acpSessionId: sessionId,
              workspace: stageWorkspace,
              workspaceScope: workspaceScopeForBackend(stageBackend),
              hostId: hostIdForBackend(stageBackend),
              title: `${translate(input.template.name)} · ${roleLabel(stage.role)}`.slice(
                0,
                200,
              ),
              relation: "delegated",
              parentThreadId,
              isolation:
                input.isolation === "worktree"
                  ? { kind: "worktree", path: stageWorkspace }
                  : { kind: "shared" },
              createdAt,
              updatedAt: new Date().toISOString(),
            });
          } catch (error) {
            logError("collaboration-stage-thread", error);
          }
          if (stage.model) {
            try {
              const conn = activeConnection();
              if (conn?.setConfigOption) {
                await conn.setConfigOption(sessionId, "model", stage.model);
              }
            } catch (error) {
              logError("collaboration-stage-model", error);
            }
          }
          const visibleArtifacts = previousArtifact
            ? artifactsForStage([previousArtifact], {
                runId,
                stageIndex: index,
              })
            : [];
          const sourceArtifact = visibleArtifacts[0];
          // FR-013: the review stage must see the execute stage's REAL change
          // (files + line counts + untracked), not only its prose output. The
          // change summary is appended as an untrusted reference block.
          const previousChange =
            index > 0 ? run.stages[index - 1]?.change : undefined;
          const changeSummary = previousChange
            ? `\n\n${describeStageChange(previousChange)}`
            : "";
          const prompt = buildStagePrompt(
            stage,
            input.task,
            previousOutput + changeSummary,
            sourceArtifact
              ? {
                  role: sourceArtifact.producer.role,
                  threadId:
                    sourceArtifact.producer.threadId ?? result.threadId,
                  artifactId: sourceArtifact.artifactId,
                }
              : undefined,
          );
          if (collaborationAbort) {
            await settleCancelled(tracked);
            break;
          }
          const taskId = `${runId}-${index}`;
          const dispatchId = `${taskId}-d1`;
          tracked = {
            index,
            taskId,
            dispatchId,
            started: false,
            finished: false,
            cancelled: false,
          };
          activeTrack.stages.push(tracked);
          const requested = stage.model
            ? JSON.stringify({ backendId: stageBackend, model: stage.model })
            : null;
          const effective = stage.model
            ? JSON.stringify({ backendId: stageBackend, model: stage.model })
            : null;
          let task: unknown;
          try {
            task = await core.invoke("orchestration_collaboration_start", {
              taskId,
              dispatchId,
              parentThreadId,
              spec: prompt,
              backendId: stageBackend,
              threadId,
              requested,
              effective,
            });
          } catch (error) {
            logError("collaboration-task-start", error);
            throw error;
          }
          tracked.task = task;
          tracked.started = true;
          if (collaborationAbort) {
            await settleCancelled(tracked);
            break;
          }
          if (collaborationCancelledStages.has(index)) {
            await settleCancelled(tracked, index);
            // AC-004: per-stage cancel → continue so remaining stages keep running.
            continue;
          }
          const before = get().items.length;
          await get().send(prompt);
          if (collaborationAbort) {
            await settleCancelled(tracked);
            break;
          }
          if (collaborationCancelledStages.has(index)) {
            await settleCancelled(tracked, index);
            // AC-004: per-stage cancel → continue so remaining stages keep running.
            continue;
          }
          if (get().status === "error" || get().error) {
      throw new Error(get().error ?? translate("阶段执行失败"));
          }
          const assistant =
            lastAssistantOutput(get().items.slice(before)) ||
            lastAssistantOutput(get().items);
          const artifact = await buildStageArtifact({
            runId,
            stageIndex: index,
            role: stage.role,
            backendId: stageBackend,
            threadId: result.threadId,
            output: assistant,
            supersedes: latestArtifactByName(
              previousRuns,
              `${stage.role}.md`,
            ),
          });
          result.artifacts = [artifact];
          result.output = truncateForHandoff(assistant);
          result.tokens = get().usageBySession[sessionId]?.turn?.total ?? 0;
          await finishStageTask(tracked, "succeeded", result.output);
          if (collaborationAbort) {
            await settleCancelled(tracked);
            break;
          }
          result.status = "completed";
          result.finishedAt = Date.now();
          previousOutput = assistant;
          previousArtifact = artifact;
          saveCollaborationRun(run);
        } catch (error) {
          const message = errorMessage(error);
          if (collaborationAbort) {
            await settleCancelled(tracked);
            break;
          }
          if (collaborationCancelledStages.has(index)) {
            await settleCancelled(tracked, index);
            continue;
          }
          if (
            tracked &&
            tracked.started &&
            !tracked.finished &&
            !tracked.cancelled
          ) {
            try {
              await finishStageTask(tracked, "failed", message);
            } catch (finishError) {
              logError("collaboration-task-finish", finishError);
              tracked.finished = true;
            }
          }
          result.status = "failed";
          result.error = message;
          result.finishedAt = Date.now();
          topError = result.error;
          saveCollaborationRun(run);
          break;
        } finally {
          // FR-012: capture the stage's change BEFORE removing the worktree.
          if (stageWorktree) {
            result.change = await captureStageChange(stageWorktree);
            saveCollaborationRun(run);
            // FR-014/015: an execute stage that left REAL change keeps its
            // worktree alive until the run ends, so later stages (review) can
            // read the changed files. Review-stage and no-change worktrees are
            // removed immediately.
            const keepAlive =
              stage.role === "execute" && result.change?.kind === "captured";
            if (keepAlive) {
              stageWorktree.preserved = true;
            } else {
              await removeStageWorktree(stageWorktree);
            }
          }
        }
      }
      return topError ? { run, error: topError } : { run };
    } finally {
      try {
        for (const worktree of activeTrack.worktrees) {
          if (worktree.removed) continue;
          // FR-014: preserved execute worktrees are committed to their branch
          // BEFORE removal, so the branch still carries the commit afterwards.
          // If the commit fails, the worktree is NOT removed and the reason is
          // recorded on the stage result (三态: 不丢失现场).
          if (worktree.preserved) {
            await commitPreservedWorktree(worktree);
            if (worktree.commitFailed || worktree.removed) continue;
          }
          await removeStageWorktree(worktree);
        }
      } finally {
        try {
          if (originalBackendId && backendScope() !== originalBackendId) {
            try {
              await core.invoke("backend_select", {
                id: originalBackendId,
              });
              await get().resetBackend();
            } catch (error) {
              logError("collaboration-restore-backend", error);
            }
          }
          if (
            normalizeWorkspacePath(get().workspace) !==
            normalizeWorkspacePath(baseWorkspace)
          ) {
            try {
              await get().setWorkspace(baseWorkspace);
            } catch (error) {
              logError("collaboration-restore-workspace", error);
            }
          }
        } finally {
          collaborationRunning = false;
          if (activeCollaboration?.run === run) activeCollaboration = null;
        }
      }
    }
  }

  return {
    status: "connecting",
    backendStatus: null,
    threadErrors: {},
    discoveryWizardOpen: false,
    backendInfo: null,
  readOnly: false,
  slashCommandsEpoch: 0,
    sessions: [],
    workspace: "",
    workspaceScope: "local",
    remoteState: "idle",
    remoteProfileId: null,
    remoteError: null,
    workspaceTrust: "unknown",
    workspaceTrustLoaded: false,
    workspaceTrustPrompt: null,
    workspaceTrustError: null,
    currentId: null,
    currentThreadId: null,
    items: [],
    usage: null,
    usageBySession: {},
    usageByBackend: {},

    contextReport: null,
    queued: 0,
    running: [],
    attention: attentionItems,
    modes: null,
    configOptions: null,
    error: null,
    notice: null,
    suggestion: null,
    permission: null,
    sideChat: null,
    handoff: null,
    continuation: null,
    fanoutBackends: [],
    fanoutSharedWorkspace: false,
    fanoutCompareRunId: null,
    delegationAsks: [],
    delegationGates: [],
    delegatedSessions: {},
    terminalTabs: [],
    activeTerminalId: null,
    elicitation: null,
    oauth: null,
    patchActiveSession,

    async init() {
      cancelReconnect();
      const epoch = pool.epoch;
      set({ status: "connecting", error: null });
      try {
        const { conn, info } = await connectWithRetry();
        if (epoch !== pool.epoch) return;
        // Only the winning attempt may write: a superseded handshake belongs
        // to a backend that is already being torn down.
        set({ backendInfo: info });
        await loadSessions(conn, epoch);
        if (epoch !== pool.epoch) return;
        let currentId = get().currentId;
        if (!currentId) {
          const saved = loadLastSession(get().workspace, sessionBackendId(), get().workspaceScope);
          const session = get().sessions.find(
            (item) => item.sessionId === saved,
          ) as { _meta?: { archivedAt?: string } } | undefined;
          if (session && !session._meta?.archivedAt) {
            currentId = saved;
          }
        }
        if (currentId) {
          await get().openSession(currentId);
        }
        if (epoch !== pool.epoch) return;
        if (get().status !== "error") {
          set({ status: "ready" });
          void get().checkSkillsLock();
        }
      } catch (error) {
        if (epoch !== pool.epoch) return;
        set({ status: "error", error: errorMessage(error) });
      }
    },

    async stopBackendRuntime(backendId) {
      if (backendId === backendScope()) {
        throw new Error(translate("不能通过连接池停止活动后端"));
      }
      const conn = pool.connections.get(backendId);
      if (conn) {
        pool.flush(conn);
        pool.markDiscarded(conn);
        pool.connections.delete(backendId);
        pool.connectingByBackend.delete(backendId);
        try {
          conn.close();
        } catch {
          // The socket may already be closed.
        }
      }
      cancelBackendRequests(backendId);
      clearBackendRunningSessions(backendId);
      if (isTauri()) {
        const core = await import("@tauri-apps/api/core");
        await core.invoke("backend_runtime_stop", { profileId: backendId });
      }
    },

    applyRuntimeEvent(event) {
      if (!event || typeof event.backendId !== "string") return;
      const scope = event.backendId;
      // The active backend's lifecycle is driven by `backend://changed` and the
      // existing reconnect path; only pooled (non-active) runtimes are handled
      // here. Non-exit updates need no cleanup.
      if (!scope || scope === backendScope()) return;
      if (event.liveness && event.liveness !== "exited") return;
      const conn = pool.connections.get(scope);
      if (conn) {
        handleClosedConnection(scope, conn);
        pool.markDiscarded(conn);
        try {
          conn.close();
        } catch {
          // The socket may already be closed when the runtime exits.
        }
      } else {
        clearBackendProtocolCaches(scope);
        clearBackendRunningSessions(scope);
        cancelBackendRequests(scope);
      }
      pool.connectingByBackend.delete(scope);
    },

    ...createBackendResetActions({
      get,
      set,
      backendScope,
      bootstrapProvider,
      cancelReconnect,
      activeConnection,
      discardConnection,
      cancelBackendRequests,
      cancelPendingElicitations,
      resolveAllPermissions,
      resolvePermissionsForSession,
      rememberSideSession,
      rememberBackendScope,
      rememberBackendKind,
      clearProtocolStateForBackend: clearBackendProtocolCaches,
      scopedKey,
      getTrustResolver: () => trustResolver,
      setTrustResolver: (value) => {
        trustResolver = value;
      },
      getSideChatEpoch: () => sideChatEpoch,
      setSideChatEpoch: (value) => {
        sideChatEpoch = value;
      },
      getConnectEpoch: () => pool.epoch,
      setConnectEpoch: (value) => {
        pool.epoch = value;
      },
      setBootstrap: (value) => {
        pool.bootstrap = value;
      },
      setConnecting: (value) => {
        pool.connecting = value;
      },
      setClosedSignal: (value) => {
        pool.closedSignal = value;
      },
      connections: pool.connections,
      connectingByBackend: pool.connectingByBackend,
      activeRunBySession: turns.activeRunBySession,
      runningSessions: turns.runningSessions,
      pendingSteerMessages: turns.pendingSteerMessages,
      hiddenSessionIds,
      queuedBySession,
      clearBackendRunningSessions,
      syncRunning,
      saveLeavingSnapshot,
      rememberRuntimeKey: (boot) => {
        if (runtimeKeyOf(boot)) runtimeKey = runtimeKeyOf(boot);
      },
      rememberRuntimeKeyFromPool: () => {
        runtimeKey = runtimeKeyOf(pool.bootstrap) ?? runtimeKey;
      },
    }),

    /**
     * Single ingestion point for `backend_status` and `backend://changed`.
     * An `error` status only surfaces the banner (FR-015); every other status
     * with a new runtime key means the backend was replaced, so the cached
     * connection, sessions and selection must be dropped (FR-009).
     */
    ...createBackendStatusActions({
      get,
      set,
      backendScope,
      getRuntimeKey: () => runtimeKey,
      setRuntimeKey: (value) => {
        runtimeKey = value;
      },
      getProviderReconnectInFlight: () => providerReconnectInFlight,
    }),

    openDiscoveryWizard() {
      set({ discoveryWizardOpen: true });
    },

    closeDiscoveryWizard(markSeen = true) {
      if (markSeen) get().markDiscoveryWizardSeen();
      set({ discoveryWizardOpen: false });
    },

    markDiscoveryWizardSeen() {
      markDiscoveryWizardShown(
        typeof __APP_VERSION__ === "string" ? __APP_VERSION__ : undefined,
      );
    },

    async retryBackend() {
      const core = await import("@tauri-apps/api/core");
      if (!core.isTauri()) return;
      try {
        await core.invoke("restart_backend");
      } catch (error) {
        logError("backend-retry", error);
      }
    },

    async switchToBundledBackend() {
      const core = await import("@tauri-apps/api/core");
      if (!core.isTauri()) return;
      try {
        await core.invoke("backend_select", { id: BUNDLED_BACKEND_ID });
      } catch (error) {
        logError("backend-switch-bundled", error);
      }
    },

    reloadAfterProviderChange() {
      return refreshBundledAfterProviderChange();
    },

    ...createRemoteConnectionActions({
      get,
      set,
      releaseRemoteScope,
      getRemoteWorkspacePath: () => remoteWorkspacePath,
      setRemoteWorkspacePath: (value) => {
        remoteWorkspacePath = value;
      },
      getScopeBeforeRemote: () => scopeBeforeRemote,
      setScopeBeforeRemote: (value) => {
        scopeBeforeRemote = value;
      },
      getDialCancelRequested: () => dialCancelRequested,
      setDialCancelRequested: (value) => {
        dialCancelRequested = value;
      },
    }),

    ...createSideChatActions({
      get,
      set,
      ensureConnection,
      cwdForSession: (id: string) => sessions.cwdFor(id),
      hiddenSessionIds,
      rememberSideSession,
      loadSessions,
      getConnectEpoch: () => pool.epoch,
      getSideChatEpoch: () => sideChatEpoch,
      setSideChatEpoch: (value) => {
        sideChatEpoch = value;
      },
      scopedKey,
      resolvePermissionsForSession,
      cancelPendingElicitations,
      backendScope,
      promptWithWatchdog,
    }),
    ...createTerminalTabActions(set),

    clearSuggestion() {
      set({ suggestion: null });
    },

    answerSidePermission(optionId) {
      const side = get().sideChat;
      if (!side || !side.sessionId) return;
      get().answerPermissionForSession(side.sessionId, optionId, backendScope());
      syncSidePermissionState();
    },

    rejectSidePermission() {
      const side = get().sideChat;
      if (!side || !side.sessionId) return;
      resolvePermissionsForSession(
        side.sessionId,
        { outcome: { outcome: "cancelled" } },
        backendScope(),
      );
      syncSidePermissionState();
    },

    async setPromptLanguage(preference) {
      savePromptLanguage(preference);
      const sessionId = get().currentId;
      const conn = activeConnection();
      if (!sessionId || !conn?.applyPromptLanguage) return;
      try {
        await conn.applyPromptLanguage(sessionId);
      } catch {
        // Best effort; the preference still applies to new or reloaded sessions.
      }
    },

    async newSession(recipeId, handoff, targetBackendId) {
      if (get().readOnly) {
        set({ error: translate("只读连接无法创建会话") });
        return;
      }
      if (get().sideChat) void get().closeSideChat();
      cancelReconnect();
      let sessionEpoch = pool.epoch;
      let requestWorkspace: string | null = null;
      try {
        if (isTauri() && isFeatureEnabled("MultiBackend")) {
          const core = await import("@tauri-apps/api/core");
          let target = targetBackendId;
          if (!target) {
            try {
              const list = await core.invoke<{ activeId?: string }>("backend_list");
              target = list?.activeId;
            } catch {
              target = undefined;
            }
          }
          if (target && target !== backendScope()) {
            if (!(await selectBackendWithConfirm(target))) return;
            if (get().status === "error" || get().error) return;
            sessionEpoch = pool.epoch;
          }
        }
        const conn = await ensureConnection();
        if (sessionEpoch !== pool.epoch) return;
        requestWorkspace = get().workspace;
        const pendingThreadId = nextNewSessionThreadId ?? newThreadId();
        nextNewSessionThreadId = null;
        const capabilityTarget = capabilityIdentity();
        const mcpServers = await resolveMcpServers(
          backendScope(),
          requestWorkspace,
        );
        if (
          sessionEpoch !== pool.epoch ||
          get().workspace !== requestWorkspace
        ) {
          return;
        }
        const created = await conn.newSession(
          requestWorkspace,
          mcpServers,
          recipeId,
          pendingThreadId,
        );
        if (
          sessionEpoch !== pool.epoch ||
          get().workspace !== requestWorkspace
        ) {
          void conn.deleteSession?.(created.sessionId).catch(() => {});
          return;
        }
        if (created.modes) {
          recordCapabilityProbeFor("modes", true, capabilityTarget);
        }
        if (Array.isArray(created.configOptions)) {
          recordCapabilityProbeFor("configOptions", true, capabilityTarget);
        }
        const handoffTitle = handoff
          ? handoff.sourceTitle?.trim()
            ? translate("有损接力：{source}", {
                source: handoff.sourceTitle.trim().slice(0, 120),
              })
            : handoff.sourceThreadId
              ? translate("有损接力：{source}", {
                  source: handoff.sourceThreadId,
                })
              : translate("有损接力")
          : translate("新会话");
        const threadId = await ensureThreadBinding(
          created.sessionId,
          { title: handoffTitle, cwd: requestWorkspace },
          pendingThreadId,
          handoff
            ? {
                lossy: true,
                ...(handoff.sourceThreadId
                  ? { sourceThreadId: handoff.sourceThreadId }
                  : {}),
                ...(handoff.sourceTitle
                  ? { sourceTitle: handoff.sourceTitle.slice(0, 200) }
                  : {}),
              }
            : undefined,
        );
        if (
          sessionEpoch !== pool.epoch ||
          get().workspace !== requestWorkspace
        ) {
          void conn.deleteSession?.(created.sessionId).catch(() => {});
          return;
        }
        if (isTauri() && requestWorkspace) {
          try {
            const core = await import("@tauri-apps/api/core");
            await core.invoke("siduo_stub_sync", { workspace: requestWorkspace });
          } catch {
            // Untrusted/read-only workspaces simply skip stub projection.
          }
        }
        if (
          sessionEpoch !== pool.epoch ||
          get().workspace !== requestWorkspace
        ) {
          void conn.deleteSession?.(created.sessionId).catch(() => {});
          return;
        }
        const usageBySession = { ...get().usageBySession };
        delete usageBySession[created.sessionId];
        saveBackendModels(backendScope(), created.configOptions);
        saveLeavingSnapshot(created.sessionId);
        set({
          currentId: created.sessionId,
          currentThreadId: threadId,
          items: [],
          queued: 0,
          status: "ready",
          modes: created.modes ?? null,
          configOptions: created.configOptions ?? null,
          usage: null,
          usageBySession,

          contextReport: null,
          error: null,
          notice: null,
        });
        recordSessionCreated();
        syncPermissionState();
        turns.activeRunBySession.delete(scopedKey(created.sessionId));
        turns.runningSessions.delete(scopedKey(created.sessionId));
        syncRunning();

        const preferredMode = getDefaultMode();
        const availableModes = created.modes?.availableModes ?? [];
        const builtInBackend = pool.bootstrap?.backendKind
          ? pool.bootstrap.backendKind === "bundled"
          : backendScope() === BUNDLED_BACKEND_ID;
        if (
          builtInBackend &&
          created.modes &&
          created.modes.currentModeId !== preferredMode &&
          availableModes.some((mode) => mode.id === preferredMode)
        ) {
          try {
            await conn.setMode(created.sessionId, preferredMode);
            if (
              sessionEpoch !== pool.epoch ||
              get().workspace !== requestWorkspace ||
              get().currentId !== created.sessionId
            ) {
              return;
            }
            set({
              modes: { ...created.modes, currentModeId: preferredMode },
            });
          } catch {
            // Keep the backend default mode.
          }
        }

        if (
          sessionEpoch !== pool.epoch ||
          get().workspace !== requestWorkspace ||
          get().currentId !== created.sessionId
        ) {
          return;
        }
        const savedProvider = loadLastProvider();
        const configOptions = created.configOptions as
          | Array<{ id: string; currentValue?: string }>
          | undefined;
        const currentProvider = configOptions?.find(
          (option) => option.id === "provider",
        )?.currentValue;
        // The saved provider belongs to whichever backend wrote it. Only replay
        // it when this backend lists it: an external agent registers its own
        // providers and answers "Unknown provider" for `siduo-*` ids.
        if (
          savedProvider &&
          providerAdvertised(created.configOptions, savedProvider) &&
          savedProvider !== currentProvider
        ) {
          await get().setProvider(savedProvider);
          if (
            sessionEpoch !== pool.epoch ||
            get().workspace !== requestWorkspace ||
            get().currentId !== created.sessionId
          ) {
            return;
          }
        }

        const providerId = configValue(get().configOptions, "provider");
        const savedModel = providerId ? loadLastModel(providerId) : null;
        const modelId = savedModel
          ? resolveModelId(get().configOptions, savedModel)
          : "";
        if (
          modelId &&
          configValue(get().configOptions, "model") !== modelId
        ) {
          await get().setModel(modelId);
          if (
            sessionEpoch !== pool.epoch ||
            get().workspace !== requestWorkspace ||
            get().currentId !== created.sessionId
          ) {
            return;
          }
        }
      } catch (error) {
        if (sessionEpoch !== pool.epoch) return;
        if (requestWorkspace !== null && get().workspace !== requestWorkspace) {
          return;
        }
        set({ status: "error", error: errorMessage(error) });
      }
    },

    ...createHandoffPreviewActions({ get, set, backendScope }),

    async confirmContinuation() {
      const preview = get().continuation;
      if (!preview || preview.unsupportedReason) return;
      if (!preview.target.backendId) {
        set({ error: translate("请选择续接目标后端") });
        return;
      }
      if (get().readOnly) {
        set({ error: translate("只读连接无法创建会话") });
        return;
      }
      set({ continuation: null });
      try {
        if (preview.target.kind === "terminal") {
          if (!isTauri()) {
            set({ error: translate("请先在桌面端启动终端托管后端") });
            return;
          }
          const core = await import("@tauri-apps/api/core");
          const backendId = preview.target.backendId;
          if (!backendId) {
            set({ error: translate("请先配置并确认终端托管后端") });
            return;
          }
          let terminalId: string | null = null;
          const running = await core
            .invoke<Array<{ terminalId: string; profileId: string; running: boolean }>>(
              "terminal_backend_list",
            )
            .catch(() => []);
          const existing = (running ?? []).find(
            (row) => row.profileId === backendId && row.running,
          );
          if (existing) {
            terminalId = existing.terminalId;
          } else {
            const started = await core.invoke<{ id: string }>(
              "terminal_backend_start_saved",
              { backendId, workspace: get().workspace },
            );
            terminalId = started?.id ?? null;
          }
          if (!terminalId) {
            set({ error: translate("请先启动终端托管后端") });
            return;
          }
          await core.invoke("terminal_input", {
            id: terminalId,
            data: `${preview.seed.text}\r`,
          });
          set({ notice: translate("已发送到终端（有损续接），原会话已保留") });
          return;
        }
        if (preview.target.backendId !== backendScope() && isTauri()) {
          if (!(await selectBackendWithConfirm(preview.target.backendId))) {
            return;
          }
          if (get().status === "error" || get().error) return;
        }
        await get().newSession(undefined, undefined, preview.target.backendId);
        if (get().error || !get().currentId) return;
        await get().send(preview.seed.text, []);
        set({ notice: translate("已在新会话继续（有损续接），原会话已保留") });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    async confirmHandoff() {
      const preview = get().handoff;
      if (!preview) return;
      if (get().readOnly) {
        set({ error: translate("只读连接无法创建会话") });
        return;
      }
      if (!preview.targetBackendId) {
        set({ error: translate("请选择接力目标后端") });
        return;
      }
      set({ handoff: null });
      try {
        if (preview.targetBackendId !== backendScope() && isTauri()) {
          if (!(await selectBackendWithConfirm(preview.targetBackendId))) {
            return;
          }
          if (get().status === "error" || get().error) return;
        }
        await get().newSession(
          undefined,
          {
            lossy: true,
            sourceThreadId: preview.sourceThreadId,
            sourceTitle: preview.sourceTitle,
          },
          preview.targetBackendId,
        );
        if (get().error || !get().currentId) return;
        await get().send(preview.seed.text, []);
        set({ notice: translate("已在新后端线程继续（有损接力），源线程已保留") });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    setFanoutBackends(ids) {
      set({ fanoutBackends: [...new Set(ids)] });
    },

    setFanoutSharedWorkspace(shared) {
      set({ fanoutSharedWorkspace: shared });
    },

    setFanoutCompareRun(runId) {
      set({ fanoutCompareRunId: runId });
    },

    readFanoutLaneView(threadId, sessionId) {
      // `takeSnapshot` is non-destructive: background notifications keep
      // merging into the same entry, so reading must not consume it (FR-003).
      const snapshot = takeSnapshot(sessionSnapshots, threadId);
      const total = sessionId
        ? get().usageBySession[sessionId]?.turn?.total
        : undefined;
      return {
        items: snapshot?.items ?? [],
        status: snapshot?.status ?? null,
        tokens: typeof total === "number" ? total : null,
      };
    },

    async runFanoutSummary(runId, targetBackendId) {
      const run = loadFanoutRuns().find((item) => item.id === runId);
      if (!run) {
        const error = translate("找不到这次并行扇出记录");
        set({ error });
        return { ok: false, error };
      }
      try {
        const answers = new Map<string, string>();
        for (const lane of run.lanes) {
          answers.set(
            lane.backendId,
            finalAssistantText(
              get().readFanoutLaneView(lane.threadId, lane.sessionId).items,
            ),
          );
        }
        const prompt = buildFanoutSummaryPrompt(run, answers);
        const conn = await ensureConnectionFor(targetBackendId);
        const workspace = run.workspace;
        const threadId = `fanout-summary-${run.id}-${targetBackendId}`
          .slice(0, 64)
          .replace(/[^a-zA-Z0-9._-]+/g, "-");
        const mcpServers = await resolveMcpServers(targetBackendId, workspace);
        const session = await conn.newSession(
          workspace,
          mcpServers,
          undefined,
          threadId,
        );
        const now = new Date().toISOString();
        await upsertThread({
          threadId,
          backendId: targetBackendId,
          acpSessionId: session.sessionId,
          workspace,
          workspaceScope: workspaceScopeForBackend(targetBackendId),
          hostId: hostIdForBackend(targetBackendId),
          title: translate("并行汇总"),
          relation: "main",
          isolation: { kind: "shared" },
          createdAt: now,
          updatedAt: now,
        });
        rememberThreadId(
          `${targetBackendId}:${session.sessionId}`,
          threadId,
        );
        await promptWithWatchdog(
          conn,
          session.sessionId,
          promptContent(prompt, []),
          targetBackendId,
        );
        set({
          notice:
            targetBackendId === backendScope()
              ? translate("已把各路回答交给该后端汇总，结果见新线程。")
              : translate(
                  "已把各路回答交给该后端汇总；切换输入框的「后端」下拉可查看结果线程。",
                ),
          error: null,
        });
        if (targetBackendId === backendScope()) {
          saveLeavingSnapshot(session.sessionId);
          set({
            currentId: session.sessionId,
            currentThreadId: threadId,
            items: [],
            usage: null,
            status: "ready",
          });
        }
        return { ok: true, threadId };
      } catch (error) {
        const message = errorMessage(error);
        set({ error: message });
        return { ok: false, error: message };
      }
    },

    async openFanoutLaneThread(lane) {
      if (!lane.sessionId) {
        set({ notice: translate("该路还没有可打开的线程") });
        return;
      }
      if (lane.backendId !== backendScope() && isTauri()) {
        if (!(await selectBackendWithConfirm(lane.backendId))) return;
        if (get().status === "error" || get().error) return;
      }
      await get().openSession(lane.sessionId);
    },

    runCollaborationTemplate(input) {
      return runCollaboration(input);
    },

    cancelCollaboration() {
      collaborationAbort = true;
      if (collaborationRunning && activeCollaboration) {
        const active = activeCollaboration;
        const cancelledAt = Date.now();
        for (const stageResult of active.run.stages) {
          if (stageResult.status === "running") {
            stageResult.status = "cancelled";
            stageResult.finishedAt = cancelledAt;
          } else if (stageResult.status === "pending") {
            stageResult.status = "cancelled";
          }
        }
        saveCollaborationRun(active.run);
        for (const stageTask of active.stages) {
          if (
            stageTask.started &&
            !stageTask.finished &&
            !stageTask.cancelled
          ) {
            stageTask.cancelled = true;
            void cancelCollaborationTask(stageTask.taskId);
          }
        }
      }
      void get().cancel();
    },

    cancelCollaborationStage(stageIndex) {
      if (!collaborationRunning || !activeCollaboration) return;
      const active = activeCollaboration;
      collaborationCancelledStages.add(stageIndex);
      const stageResult = active.run.stages[stageIndex];
      if (!stageResult) return;
      // If this stage is currently running, cancel its task too; if it is
      // pending, the loop will skip it. Already-finished stages are untouched.
      if (stageResult.status === "running") {
        stageResult.status = "cancelled";
        stageResult.finishedAt = Date.now();
        // AC-004: match the tracked task by stage index so we never cancel a
        // different stage's task when multiple entries are pending in
        // active.stages.
        const tracked = active.stages.find(
          (task) =>
            task.index === stageIndex &&
            task.started &&
            !task.finished &&
            !task.cancelled,
        );
        if (tracked) {
          tracked.cancelled = true;
          void cancelCollaborationTask(tracked.taskId);
        }
        saveCollaborationRun(active.run);
      } else if (stageResult.status === "pending") {
        stageResult.status = "cancelled";
        stageResult.finishedAt = Date.now();
        saveCollaborationRun(active.run);
      }
    },

    async openCollaborationStage(backendId, sessionId) {
      if (!isTauri()) return;
      if (backendScope() !== backendId) {
        if (!(await selectBackendWithConfirm(backendId))) return;
      }
      await get().openSession(sessionId);
    },

    async submitFanout(backends, text) {
      if (get().readOnly) {
        set({ error: translate("只读连接无法创建会话") });
        return [];
      }
      if (!get().workspace) {
        set({ error: translate("请先选择工作区") });
        return [];
      }
      try {
        await ensureBackendKinds();
        const requestedShared = get().fanoutSharedWorkspace;
        // FR-016: default fan-out isolates each backend in its own worktree,
        // which needs a local git repository. A brand-new (non-git) project
        // must not abort with "无法创建工作树": probe with the existing
        // read-only worktree listing and fall back to a shared workspace with
        // an explicit notice instead.
        let fallbackToShared = false;
        if (!requestedShared && isTauri()) {
          try {
            const core = await import("@tauri-apps/api/core");
            await core.invoke<string[]>("workspace_git_worktrees", {
              workspace: get().workspace,
            });
          } catch {
            fallbackToShared = true;
          }
        }
        const plan = planFanout({
          backends,
          workspace: get().workspace,
          sharedWorkspace: requestedShared || fallbackToShared,
          fanoutId: uniqueId("fanout"),
        });
        const created: FanoutLane[] = [];
        const now = new Date().toISOString();
        const usePool = isTauri() && isFeatureEnabled("MultiBackend");
        const laneRecords: FanoutLaneRecord[] = [];
        if (usePool) {
          const core = await import("@tauri-apps/api/core");
          const prepared: Array<{
            lane: FanoutLane;
            workspacePath: string;
            conn: AcpConnection;
            sessionId: string;
          }> = [];
          for (const lane of plan.lanes) {
            let workspacePath = lane.workspace;
            let isolationKind: "worktree" | "shared" = lane.isolation.kind;
            let worktreeName: string | undefined;
            let baseCommit: string | null = null;
            if (lane.isolation.kind === "worktree") {
              const name = lane.isolation.path.split(/[\\/]/).pop() ?? lane.threadId;
              worktreeName = name;
              // AC-005: the baseline is the HEAD this worktree branches from,
              // read before `git worktree add` runs.
              baseCommit = await workspaceHeadCommit(get().workspace);
              try {
                workspacePath = await core.invoke<string>(
                  "workspace_git_worktree_create",
                  { workspace: get().workspace, name },
                );
              } catch {
                // FR-016: a worktree that cannot be created (untrusted
                // workspace, non-git checkout, taken branch) must not abort
                // the whole fan-out. The lane runs in the shared workspace
                // instead and the notice says so.
                workspacePath = get().workspace;
                isolationKind = "shared";
              }
            }
            const isolation =
              isolationKind === "worktree"
                ? { kind: "worktree" as const, path: workspacePath }
                : { kind: "shared" as const };
            await upsertThread({
              threadId: lane.threadId,
              backendId: lane.backendId,
              workspace: workspacePath,
              workspaceScope: workspaceScopeForBackend(lane.backendId),
              hostId: hostIdForBackend(lane.backendId),
              title: text.trim().slice(0, 60) || lane.name,
              relation: "main",
              isolation,
              createdAt: now,
              updatedAt: now,
            });
            const conn = await ensureConnectionFor(lane.backendId);
            const mcpServers = await resolveMcpServers(
              lane.backendId,
              workspacePath,
            );
            const session = await conn.newSession(
              workspacePath,
              mcpServers,
              undefined,
              lane.threadId,
            );
            await upsertThread({
              threadId: lane.threadId,
              backendId: lane.backendId,
              acpSessionId: session.sessionId,
              workspace: workspacePath,
              workspaceScope: workspaceScopeForBackend(lane.backendId),
              hostId: hostIdForBackend(lane.backendId),
              title: text.trim().slice(0, 60) || lane.name,
              relation: "main",
              isolation,
              createdAt: now,
              updatedAt: now,
            });
            rememberThreadId(
              `${lane.backendId}:${session.sessionId}`,
              lane.threadId,
            );
            prepared.push({ lane, workspacePath, conn, sessionId: session.sessionId });
            created.push({ ...lane, workspace: workspacePath });
            laneRecords.push({
              backendId: lane.backendId,
              backendName: lane.name,
              threadId: lane.threadId,
              sessionId: session.sessionId,
              workspace: workspacePath,
              branch:
                isolationKind === "worktree"
                  ? `siduo/${worktreeName}`
                  : undefined,
              ...(isolationKind === "worktree" && baseCommit
                ? { base: baseCommit }
                : {}),
              isolation: isolationKind,
              startedAt: Date.now(),
            });
          }
          // FR-016: show the parallel thread that belongs to the CURRENT
          // backend in the active view before firing the prompts, so its
          // streaming output lands in `items`. The old code switched to the
          // LAST lane's session id while leaving the previous backend active,
          // so the view belonged to a session on another backend and no reply
          // ever appeared. Parallel fan-out must not switch the current
          // connection (FR-019), so when the current backend has no lane we
          // leave the view untouched and the notice tells the user to switch
          // the backend dropdown to inspect the other threads.
          const activeBackend = backendScope();
          const target = prepared.find(
            (lane) => lane.lane.backendId === activeBackend,
          );
          if (target) {
            saveLeavingSnapshot(target.sessionId);
            set({
              workspace: target.workspacePath,
              currentId: target.sessionId,
              currentThreadId: target.lane.threadId,
              items: [],
              usage: null,
              contextReport: null,
              error: null,
              notice: null,
              suggestion: null,
              status: "ready",
            });
            syncQueued();
            syncPermissionState();
            await setActiveWorkspace(
              workspaceScopeForBackend(target.lane.backendId) === "local"
                ? target.workspacePath
                : null,
            );
          }
          for (const lane of prepared) {
            const blocks = promptContent(text, []);
            void promptWithWatchdog(
              lane.conn,
              lane.sessionId,
              blocks,
              lane.lane.backendId,
            ).catch((error) => {
              logError("fanout-prompt", error);
            });
          }
        } else {
          for (const lane of plan.lanes) {
            let workspacePath = lane.workspace;
            if (lane.isolation.kind === "worktree" && isTauri()) {
              const core = await import("@tauri-apps/api/core");
              const name = lane.isolation.path.split(/[\\/]/).pop() ?? lane.threadId;
              workspacePath = await core.invoke<string>(
                "workspace_git_worktree_create",
                { workspace: get().workspace, name },
              );
            }
            await upsertThread({
              threadId: lane.threadId,
              backendId: lane.backendId,
              workspace: workspacePath,
              workspaceScope: workspaceScopeForBackend(lane.backendId),
              hostId: hostIdForBackend(lane.backendId),
              title: text.trim().slice(0, 60) || lane.name,
              relation: "main",
              isolation:
                lane.isolation.kind === "worktree"
                  ? { kind: "worktree", path: workspacePath }
                  : { kind: "shared" },
              createdAt: now,
              updatedAt: now,
            });
            created.push({ ...lane, workspace: workspacePath });
            if (isTauri()) {
              if (lane.backendId !== backendScope()) {
                const core = await import("@tauri-apps/api/core");
                await core.invoke("backend_select", { id: lane.backendId });
                await get().resetBackend();
              }
              set({ workspace: workspacePath, error: null });
              await setActiveWorkspace(
                workspaceScopeForBackend(lane.backendId) === "local"
                  ? workspacePath
                  : null,
              );
              nextNewSessionThreadId = lane.threadId;
              try {
                await get().newSession();
              } finally {
                nextNewSessionThreadId = null;
              }
              if (get().error) {
      throw new Error(get().error ?? translate("并行线程创建失败"));
              }
              const sessionId = get().currentId;
              if (sessionId) {
                await upsertThread({
                  threadId: lane.threadId,
                  backendId: lane.backendId,
                  acpSessionId: sessionId,
                  workspace: workspacePath,
                  workspaceScope: workspaceScopeForBackend(lane.backendId),
                  hostId: hostIdForBackend(lane.backendId),
                  title: text.trim().slice(0, 60) || lane.name,
                  relation: "main",
                  isolation:
                    lane.isolation.kind === "worktree"
                      ? { kind: "worktree", path: workspacePath }
                      : { kind: "shared" },
                  createdAt: now,
                  updatedAt: now,
                });
                rememberThreadId(
                  `${lane.backendId}:${sessionId}`,
                  lane.threadId,
                );
                set({ currentThreadId: lane.threadId });
                await get().send(text, []);
              }
            }
          }
        }
        // FR-001: record the fan-out so the comparison panel can show every
        // lane (backend, thread, session, workspace) after the fact.
        if (laneRecords.length > 0) {
          const runId = uniqueId("fanout");
          saveFanoutRun({
            id: runId,
            createdAt: now,
            prompt: text.trim().slice(0, 4000),
            workspace: get().workspace,
            shared: laneRecords.every((lane) => lane.isolation === "shared"),
            lanes: laneRecords,
          });
          set({ fanoutCompareRunId: runId });
        }
        set({
          notice: fallbackToShared
            ? translate(
                "当前工作区没有可用的 git 仓库，无法创建独立 worktree；并行线程已共享同一工作区，请注意并发修改风险；切换输入框的「后端」下拉可查看其他后端的线程。",
              )
            : plan.sharedWarning
              ? plan.sharedWarning
              : translate("已创建并发送 {count} 个并行线程（各自独立 worktree）；切换输入框的「后端」下拉可查看其他后端的线程。", {
                  count: created.length,
                }),
          error: null,
        });
        if (created.length > 0) recordCollaborationTasks(created.length);
        return created;
      } catch (error) {
        set({ error: errorMessage(error) });
        return [];
      }
    },

    setDelegationState(asks, gates) {
      const current = get();
      if (
        sameDelegationAsks(current.delegationAsks, asks) &&
        sameDelegationGates(current.delegationGates, gates)
      ) {
        return;
      }
      set({ delegationAsks: asks, delegationGates: gates });
    },

    setDelegatedSessions(sessions) {
      if (sameDelegatedSessions(get().delegatedSessions, sessions)) return;
      set({ delegatedSessions: sessions });
    },

    async cancelThreadSessions(sessionTargets) {
      let backendBySession = new Map<string, string>();
      try {
        const file = await listThreads();
        backendBySession = new Map(
          file.threads
            .filter((thread) => thread.acpSessionId)
            .map((thread) => [thread.acpSessionId as string, thread.backendId]),
        );
      } catch {
        // Fall back to cancelling every pooled connection.
      }
      for (const target of sessionTargets) {
        const sessionId = target.sessionId;
        const backendId = target.backendId ?? backendBySession.get(sessionId);
        void settleDelegationTurn(sessionId, "cancelled", backendId);
        const cancelTargets: AcpConnection[] = [];
        if (backendId) {
          const pooled = pool.connections.get(backendId);
          if (pooled) {
            cancelTargets.push(pooled);
          } else {
            try {
              cancelTargets.push(await ensureConnectionFor(backendId));
            } catch {
              // The runtime may already be stopped.
            }
          }
        } else {
          cancelTargets.push(...pool.connections.values());
        }
        for (const conn of cancelTargets) {
          try {
            await conn.cancel(sessionId);
          } catch {
            // A finished or unknown session is already stopped.
          }
        }
      }
    },

    async answerDelegationGate(gateId, answer) {
      const gate = get().delegationGates.find((item) => item.gateId === gateId);
      if (!gate) return "empty";
      const result = resolveGateFirstWin(gate, answer, "user");
      if (!result.ok) {
        if (result.code === "answer_conflict") {
          set({ error: translate("answer_conflict：已有不同决议") });
        }
        return result.code;
      }
      if (isTauri()) {
        try {
          const core = await import("@tauri-apps/api/core");
          const saved = await core.invoke<DelegationGate | null>(
            "orchestration_answer_gate",
            { gateId, answer: result.gate.resolution },
          );
          set({
            delegationGates: get().delegationGates.map((item) =>
              item.gateId === gateId && saved && typeof saved === "object"
                ? {
                    ...item,
                    ...saved,
                    options: saved.options ?? item.options,
                  }
                : item,
            ),
            error: null,
          });
          return "ok";
        } catch (error) {
          const message = errorMessage(error);
          if (message.includes("answer_conflict")) {
            set({ error: translate("answer_conflict：已有不同决议") });
            return "answer_conflict";
          }
          if (message.includes("不在选项")) return "invalid_option";
          set({ error: message });
          return "empty";
        }
      }
      set({
        delegationGates: get().delegationGates.map((item) =>
          item.gateId === gateId ? result.gate : item,
        ),
        error: null,
      });
      return "ok";
    },

    async answerDelegationAsk(messageId, answer) {
      const trimmed = answer.trim();
      if (!trimmed) return "empty";
      const ask = get().delegationAsks.find((item) => item.messageId === messageId);
      if (!ask) return "empty";
      if (ask.answer !== undefined) {
        if (ask.answer === trimmed) return "ok";
        set({ error: translate("answer_conflict：已有不同回答") });
        return "answer_conflict";
      }
      if (isTauri()) {
        try {
          const core = await import("@tauri-apps/api/core");
          const saved = await core.invoke<{
            answer?: string;
            answeredBy?: string;
          } | null>("orchestration_answer_ask", {
            messageId,
            answer: trimmed,
          });
          set({
            delegationAsks: get().delegationAsks.map((item) =>
              item.messageId === messageId
                ? {
                    ...item,
                    answer: saved?.answer ?? trimmed,
                    answeredBy: saved?.answeredBy ?? "user",
                  }
                : item,
            ),
            error: null,
          });
          return "ok";
        } catch (error) {
          const message = errorMessage(error);
          if (message.includes("answer_conflict")) {
            set({ error: translate("answer_conflict：已有不同回答") });
            return "answer_conflict";
          }
          set({ error: message });
          return "empty";
        }
      }
      set({
        delegationAsks: get().delegationAsks.map((item) =>
          item.messageId === messageId
            ? { ...item, answer: trimmed, answeredBy: "user" }
            : item,
        ),
        error: null,
      });
      return "ok";
    },

    async deliverDelegationWakes(messages, threads) {
      if (!isTauri()) return;
      // Include claimed wakes so a stale claim (lease expired after a crash)
      // can be re-claimed by claim_wake; claim returns null while the lease is
      // still live (A4).
      const pending = messages.filter(
        (message) =>
          (message.deliveryState === "pending" ||
            Boolean(message.deliveryState?.startsWith("claimed:"))) &&
          Boolean(message.parentThreadId),
      );
      if (pending.length === 0) return;
      let core: typeof import("@tauri-apps/api/core");
      try {
        core = await import("@tauri-apps/api/core");
      } catch {
        return;
      }
      const activeBackendId = pool.bootstrap?.backendId || BUNDLED_BACKEND_ID;
      for (const message of pending) {
        if (wakeInFlight.has(message.messageId)) continue;
        const parent = threads.find(
          (thread) => thread.threadId === message.parentThreadId,
        );
        if (!parent || !parent.acpSessionId) continue;
        const sessionId = parent.acpSessionId;
        const isActiveBackend = parent.backendId === activeBackendId;
        const kind = message.kind ?? "wake";
        wakeInFlight.add(message.messageId);
        try {
          if (kind === "thread_interrupt") {
            const claimed = await core.invoke<DelegationWakeMessage | null>(
              "orchestration_claim_wake",
              { messageId: message.messageId, mode: "prompt" },
            );
            if (!claimed) continue;
            try {
              const conn = isActiveBackend
                ? await ensureConnection()
                : await ensureConnectionFor(parent.backendId);
              await conn.cancel(sessionId);
              await core.invoke("orchestration_ack_wake", {
                messageId: message.messageId,
                state: "delivered",
              });
            } catch (error) {
              logError("delegation-interrupt-deliver", error);
              await core
                .invoke("orchestration_ack_wake", {
                  messageId: message.messageId,
                  state: "pending",
                })
                .catch(() => {});
            }
            continue;
          }
          const idle = isIdleSession(sessionId, parent.backendId);
          const mode = idle ? "prompt" : "queued";
          const claimed = await core.invoke<DelegationWakeMessage | null>(
            "orchestration_claim_wake",
            { messageId: message.messageId, mode },
          );
          if (!claimed) continue;
          if (mode === "queued") {
            enqueueMessage(sessionId, message.body, [], parent.backendId);
            await core.invoke("orchestration_ack_wake", {
              messageId: message.messageId,
              state: "queued",
            });
            continue;
          }
          try {
            if (isActiveBackend && get().currentId === sessionId) {
              await promptNow(message.body, []);
            } else {
              const conn = isActiveBackend
                ? await ensureConnection()
                : await ensureConnectionFor(parent.backendId);
              await promptWithWatchdog(
                conn,
                sessionId,
                promptContent(message.body, []),
                parent.backendId,
              );
            }
            await core.invoke("orchestration_ack_wake", {
              messageId: message.messageId,
              state: "delivered",
            });
          } catch (error) {
            logError("delegation-wake-deliver", error);
            await core
              .invoke("orchestration_ack_wake", {
                messageId: message.messageId,
                state: "pending",
              })
              .catch(() => {});
          }
        } catch (error) {
          logError("delegation-wake-claim", error);
        } finally {
          wakeInFlight.delete(message.messageId);
        }
      }
    },

    async deliverDelegationDispatches(tasks, dispatches, threads) {
      if (!isTauri()) return;
      const active = tasks.filter(
        (task) => task.status === "dispatched" && Boolean(task.currentDispatchId),
      );
      if (active.length === 0) return;
      let core: typeof import("@tauri-apps/api/core");
      try {
        core = await import("@tauri-apps/api/core");
      } catch {
        return;
      }
      for (const task of active) {
        const dispatch = dispatches.find(
          (item) => item.dispatchId === task.currentDispatchId,
        );
        if (
          !dispatch ||
          dispatch.outcome ||
          dispatch.deliveryState === "delivered" ||
          dispatch.deliveryState === "failed" ||
          dispatchInFlight.has(dispatch.dispatchId)
        ) {
          continue;
        }
        const thread = threads.find((item) => item.threadId === dispatch.threadId);
        if (!thread || thread.acpSessionId) continue;
        dispatchInFlight.add(dispatch.dispatchId);
        let sessionId: string | undefined;
        try {
          const claimed = await core.invoke<DelegationDispatch | null>(
            "orchestration_claim_dispatch",
            { dispatchId: dispatch.dispatchId },
          );
          if (!claimed) continue;
          try {
            const conn = await ensureConnectionFor(dispatch.backendId);
            const sessionWorkspace = thread.workspace || get().workspace;
            const mcpServers = await resolveMcpServers(
              dispatch.backendId,
              sessionWorkspace,
            );
            const created = await conn.newSession(
              sessionWorkspace,
              mcpServers,
              undefined,
              thread.threadId,
            );
            sessionId = created.sessionId;
            await upsertThread({
              ...thread,
              acpSessionId: sessionId,
              updatedAt: new Date().toISOString(),
            });
            rememberThreadId(
              `${dispatch.backendId}:${sessionId}`,
              thread.threadId,
            );
            const delegationPrompt = `[Siduo delegation task ${task.taskId}, dispatch ${dispatch.dispatchId}; call worker_done with these IDs when done]\n${task.spec ?? ""}`;
            await promptWithWatchdog(
              conn,
              sessionId,
              promptContent(delegationPrompt, []),
              dispatch.backendId,
            );
            // A4: confirm delivery only after the prompt was accepted, so a
            // failed prompt does not mark the dispatch delivered.
            await core.invoke("orchestration_ack_dispatch", {
              dispatchId: dispatch.dispatchId,
              state: "delivered",
            });
            await settleDelegationTurn(
              sessionId,
              "completed",
              dispatch.backendId,
            );
          } catch (error) {
            logError("delegation-dispatch-deliver", error);
            if (!sessionId) {
              await core
                .invoke("orchestration_ack_dispatch", {
                  dispatchId: dispatch.dispatchId,
                  state: "pending",
                })
                .catch(() => {});
            } else {
              await settleDelegationTurn(sessionId, "error", dispatch.backendId);
            }
          }
        } catch (error) {
          logError("delegation-dispatch-claim", error);
        } finally {
          dispatchInFlight.delete(dispatch.dispatchId);
        }
      }
    },

    async renameSession(id, title) {
      const sessionEpoch = pool.epoch;
      try {
        const conn = await ensureConnection();
        if (!conn.renameSession) {
          throw new Error(translate("当前后端不支持重命名会话"));
        }
        await gooseAction("sessionOps", translate("重命名会话"), () =>
          conn.renameSession!(id, title),
        );
        await loadSessions(conn, sessionEpoch);
      } catch (error) {
        set({ error: errorMessage(error) });
        throw error;
      }
    },

    async forkFromMessage(itemId) {
      const sessionEpoch = pool.epoch;
      const item = get().items.find((entry) => entry.id === itemId);
      if (
        !item ||
        (item.kind !== "user" && item.kind !== "assistant") ||
        !item.messageId
      ) {
        return;
      }
      const currentId = get().currentId;
      if (
        !currentId ||
        get().status === "streaming" ||
        turns.activeRunBySession.has(scopedKey(currentId))
      ) {
        return;
      }
      try {
        const conn = await ensureConnection();
        if (!conn.forkSession) return;
        const cwd = sessions.cwdFor(currentId);
        const seedCount =
          get().items.findIndex((entry) => entry.id === itemId) + 1;
        const forked = await conn.forkSession(currentId, cwd, item.messageId);
        if (seedCount > 0) {
          recordBranchSeed(forked.sessionId, seedCount, backendScope());
        }
        await loadSessions(conn, sessionEpoch);
        const source = get().sessions.find(
          (session) => session.sessionId === currentId,
        );
        const name = nextBranchName(
          source?.title ?? translate("会话"),
          get().sessions,
          currentId,
          forked.sessionId,
        );
        if (conn.renameSession) {
          await gooseOptional("sessionOps", undefined, () =>
            conn.renameSession!(forked.sessionId, name),
          );
        }
        await loadSessions(conn, sessionEpoch);
        await get().openSession(forked.sessionId);
        set({ notice: translate("已创建分支") });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    async moveSession(id, workingDir) {
      const sessionEpoch = pool.epoch;
      try {
        const conn = await ensureConnection();
        if (!conn.updateSessionWorkingDir) {
          throw new Error(translate("当前后端不支持移动会话"));
        }
        await gooseAction("sessionOps", translate("移动会话"), () =>
          conn.updateSessionWorkingDir!(id, workingDir),
        );
        forgetLastSession(id, sessionBackendId());
        await loadSessions(conn, sessionEpoch);
      } catch (error) {
        set({ error: errorMessage(error) });
        throw error;
      }
    },

    async deleteSession(id) {
      const sessionEpoch = pool.epoch;
      try {
        const conn = await ensureConnection();
        if (!conn.deleteSession) {
          throw new Error(translate("当前后端不支持删除会话"));
        }
        await quiesceSession(id);
        await conn.deleteSession(id);
        const deletedBackendId = backendScope();
        const deletedSessionBackend = sessionBackendId();
        resolvePermissionsForSession(
          id,
          { outcome: { outcome: "cancelled" } },
          deletedBackendId,
        );
        attentionItems = removeAttentionForSession(
          attentionItems,
          id,
          undefined,
          deletedBackendId,
        );
        publishAttention();
        forgetLastSession(id, deletedSessionBackend);
        forgetBranchSeed(id, deletedBackendId);
        clearRetainedUpdates(scopedKey(id, deletedBackendId));
        const deletedThreadId = threadIdFor(id, deletedBackendId);
        threadIdBySession.delete(`${threadBackendId(deletedBackendId)}:${id}`);
        turns.forgetSession(scopedKey(id, deletedBackendId));
        sessionSnapshots.delete(deletedThreadId);
        if (isTauri()) {
          // Unbind the ACP session so a reused goose id (same-day counter)
          // cannot inherit the deleted thread's identity or delegation data.
          void setThreadBinding(deletedThreadId, null).catch(() => {});
          void deleteTranscriptArchives(id, deletedBackendId);
        }
        void forgetDraft(id, deletedBackendId);
        if (typeof window !== "undefined") {
          window.dispatchEvent(
            new CustomEvent("siduo:draft-deleted", {
              detail: { sessionId: id, backendId: deletedBackendId },
            }),
          );
        }
        const removingCurrent = get().currentId === id;
        await loadSessions(conn, sessionEpoch);
        if (removingCurrent) {
          queuedBySession.delete(queuedKey(id));
          turns.activeRunBySession.delete(scopedKey(id));
          turns.runningSessions.delete(scopedKey(id));
          syncRunning();
          saveQueued(queuedBySession);
          set({
            currentId: null,
            currentThreadId: null,
            items: [],
            usage: null,

            contextReport: null,
            queued: 0,
            status: "ready",
          });
          syncPermissionState();
        }
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    async archiveSession(id) {
      const sessionEpoch = pool.epoch;
      try {
        const conn = await ensureConnection();
        if (!conn.archiveSession) {
          throw new Error(translate("当前后端不支持归档会话"));
        }
        await quiesceSession(id);
        await gooseAction("sessionOps", translate("归档会话"), () =>
          conn.archiveSession!(id),
        );
        resolvePermissionsForSession(
          id,
          { outcome: { outcome: "cancelled" } },
          backendScope(),
        );
        attentionItems = removeAttentionForSession(
          attentionItems,
          id,
          undefined,
          backendScope(),
        );
        publishAttention();
        forgetLastSession(id, sessionBackendId());
        const archivingCurrent = get().currentId === id;
        await loadSessions(conn, sessionEpoch);
        if (archivingCurrent) {
          queuedBySession.delete(queuedKey(id));
          turns.activeRunBySession.delete(scopedKey(id));
          turns.runningSessions.delete(scopedKey(id));
          syncRunning();
          saveQueued(queuedBySession);
          set({
            currentId: null,
            currentThreadId: null,
            items: [],
            usage: null,

            contextReport: null,
            queued: 0,
            status: "ready",
          });
          syncPermissionState();
        }
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    async unarchiveSession(id) {
      const sessionEpoch = pool.epoch;
      try {
        const conn = await ensureConnection();
        if (!conn.unarchiveSession) {
          throw new Error(translate("当前后端不支持恢复会话"));
        }
        await gooseAction("sessionOps", translate("恢复会话"), () =>
          conn.unarchiveSession!(id),
        );
        await loadSessions(conn, sessionEpoch);
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    async exportSession(id, format) {
      const conn = await ensureConnection();
      // Static `off` short-circuits before the idle wait: the user should not
      // sit through 15s of awaitIdle to learn the backend cannot export.
      if (!conn.exportSession || backendAvailability("sessionOps") === "off") {
        throw new Error(translate("当前后端不支持导出会话"));
      }
      const idle = await awaitIdle(id, 15000);
      if (!idle) {
        set({ notice: translate("导出时回复仍在生成，内容可能不完整") });
      }
      try {
        return await gooseAction("sessionOps", translate("导出会话"), () =>
          conn.exportSession!(id, format),
        );
      } catch (error) {
        set({ error: errorMessage(error) });
        throw error;
      }
    },

    async searchSessions(query) {
      const conn = await ensureConnection();
      if (conn.searchSessions) {
        const result = await conn.searchSessions(query);
        return result.sessions ?? [];
      }
      const keyword = query.trim().toLowerCase();
      if (!keyword) return get().sessions;
      return get().sessions.filter((session) =>
        (session.title ?? session.sessionId).toLowerCase().includes(keyword),
      );
    },

    ...createCatalogActions({
      ensureConnection,
      gooseAction,
      gooseOptional,
      get,
      set,
    }),

    async loadSessionItems(id) {
      if (get().currentId === id) return get().items;
      const conn = await ensureConnection();
      if (
        sessions.restoreMethod() === "resume" &&
        typeof conn.resumeSession === "function"
      ) {
        // A resumed session has no replay to collect; resume it so callers
        // (HTML export) keep working without pretending history exists.
        const cwd = sessions.cwdFor(id);
        await conn.resumeSession!(
          id,
          cwd,
          await resolveMcpServers(undefined, cwd),
          threadIdFor(id),
        );
        return [];
      }
      const key = scopedKey(id);
      const items = sessions.captureReplay(key);
      try {
        const cwd = sessions.cwdFor(id);
        await conn.loadSession(
          id,
          cwd,
          await resolveMcpServers(undefined, cwd),
          threadIdFor(id),
        );
        return sessions.takeReplay(key, items);
      } finally {
        sessions.endReplay(key);
      }
    },

    async openSession(id: string) {
      openSessionTarget = id;
      const active = activeConnection();
      if (active) pool.flush(active);
      // A session id can belong to another backend: goose's date-counter ids
      // and Claude's UUIDs do not overlap. Opening such an id on the active
      // connection would fail (or worse, bind the id to the wrong backend in
      // `threads.json`), so route it to the backend that already owns it.
      if (
        isTauri() &&
        get().workspaceScope !== "remote" &&
        !get().sessions.some((session) => session.sessionId === id)
      ) {
        const owner = await sessionOwnerBackend(id, backendScope());
        if (owner && owner !== backendScope()) {
          if (!(await selectBackendWithConfirm(owner))) return;
          if (get().status === "error" || get().error) return;
          if (get().currentId !== id) await get().openSession(id);
          return;
        }
      }
      if (get().currentId === id && get().status === "streaming") return;
      if (get().sideChat && get().currentId !== id) void get().closeSideChat();
      const key = scopedKey(id);
      const inFlight = sessions.inFlight(key);
      if (inFlight) {
        if (get().currentId !== id) {
          // Its own load is replaying right now, so the view stays empty and
          // the replay the in-flight load already owns fills it.
          saveLeavingSnapshot(id);
          const inFlightThreadId = isTauri()
            ? await ensureThreadBinding(id)
            : threadIdFor(id);
          if (openSessionTarget !== id) return inFlight;
          const inFlightSnapshot = takeSnapshot(
            sessionSnapshots,
            inFlightThreadId,
          );
          set({
            currentId: id,
          currentThreadId: inFlightThreadId,
            items:
              sessions.restoreMethod() === "resume" && inFlightSnapshot
                ? [...inFlightSnapshot.items]
                : [],
            usage: null,

            contextReport: null,
            error: null,
            notice: null,
            suggestion: null,
            status: turns.activeRunBySession.has(key) ? "streaming" : "ready",
          });
          syncQueued();
          syncPermissionState();
          markSessionAttentionRead(id);
          sessions.markResumed(key);
        }
        return inFlight;
      }
      const { release } = sessions.begin(key);
      cancelReconnect();
      set((state) => {
        const usageBySession = { ...state.usageBySession };
        delete usageBySession[id];
        return { usageBySession };
      });
      saveLeavingSnapshot(id);
      // Audit C2: the binding call awaits IPC; a backend switch that lands
      // during it resets the scope. Writing the old backend's session id into
      // the new scope would mislabel `currentId` and load against the wrong
      // connection, so bail out and release the in-flight guard.
      const openEpoch = pool.epoch;
      const openBackendId = backendScope();
      const stillOpen = () =>
        openSessionTarget === id &&
        openEpoch === pool.epoch &&
        openBackendId === backendScope() &&
        get().currentId === id;
      const openThreadId = isTauri() ? await ensureThreadBinding(id) : threadIdFor(id);
      if (
        openEpoch !== pool.epoch ||
        openBackendId !== backendScope() ||
        openSessionTarget !== id
      ) {
        release();
        return;
      }
      const snapshot = takeSnapshot(sessionSnapshots, openThreadId);
      set({
        currentId: id,
          currentThreadId: openThreadId,
        items: snapshot ? [...snapshot.items] : [],
        usage: snapshot?.usage ?? null,

        contextReport: null,
        error: null,
        notice: snapshot?.notice ?? null,
        suggestion: snapshot?.suggestion ?? null,
        status: turns.activeRunBySession.has(key) ? "streaming" : "ready",
      });
      syncQueued();
      syncPermissionState();
      markSessionAttentionRead(id);
      // The reload replays the persisted transcript; keep it aside and swap it
      // in once it is complete so the restored view is never duplicated.
      let openCapture: TranscriptItem[] | null = null;
      try {
        const capabilityTarget = capabilityIdentity();
        const conn = await ensureConnection();
        if (!stillOpen()) return;
        const useResume =
          sessions.restoreMethod() === "resume" &&
          typeof conn.resumeSession === "function";
        // `session/load` replays the persisted transcript; `session/resume`
        // has no replay and keeps the snapshot view set above.
        if (snapshot && !useResume) {
          openCapture = sessions.beginCapture(key);
        }
        const cwd = sessions.cwdFor(id);
        const loaded = useResume
          ? await conn.resumeSession!(
              id,
              cwd,
              await resolveMcpServers(openBackendId, cwd),
              threadIdFor(id, openBackendId),
            )
          : await conn.loadSession(
              id,
              cwd,
              await resolveMcpServers(openBackendId, cwd),
              threadIdFor(id, openBackendId),
            );
        // A backend switch (or another open) during the load owns the view now;
        // writing this backend's replay/modes/caches would corrupt the new scope.
        if (!stillOpen()) return;
        // Replay updates stream before the load response; apply any text still
        // waiting in a batching window before inspecting items below.
        pool.flush(conn);
        if (loaded.modes) {
          recordCapabilityProbeFor("modes", true, capabilityTarget);
        }
        if (Array.isArray(loaded.configOptions)) {
          recordCapabilityProbeFor("configOptions", true, capabilityTarget);
        }
        if (openCapture) {
          const capturedReplay = sessions.takeOpenCapture(key, openCapture);
          sessions.dropOpenCapture(key);
          openCapture = null;
          // Server-authoritative: the replay replaces the preview wholesale
          // rather than being merged, because applyUpdate/appendText does not
          // dedupe by messageId. Live chunks that arrive after the response are
          // appended once to this already-reconciled view.
          if (get().currentId === id) set({ items: capturedReplay });
        }
        set((state) => {
          const current = state.usageBySession[id];
          const reset = resetTurn(current);
          if (!reset || reset === current) return {};
          return {
            usageBySession: { ...state.usageBySession, [id]: reset },
          };
        });
        let configOptions = loaded.configOptions ?? get().configOptions;
        if (!configOptions) {
          const session = get().sessions.find((item) => item.sessionId === id) as
            | { _meta?: { providerId?: string; modelId?: string } }
            | undefined;
          const meta = session?._meta;
          // Only the bundled sidecar may fall back to the app-wide default
          // provider: it is the backend that wrote it. Other backends keep
          // whatever they report, so their own provider is never replaced by a
          // `siduo-*` id they do not register.
          const bundled = backendScope() === BUNDLED_BACKEND_ID;
          const providerId =
            meta?.providerId ?? (bundled ? loadLastProvider() : "");
          if (providerId) {
            const response = await conn.setConfigOption(
              id,
              "provider",
              providerId,
            );
            configOptions = configOptionsFrom(response) ?? configOptions;
            const modelId = resolveModelId(configOptions, meta?.modelId ?? "");
            if (modelId) {
              const modelResponse = await conn.setConfigOption(
                id,
                "model",
                modelId,
              );
              configOptions =
                configOptionsFrom(modelResponse) ?? configOptions;
            }
          }
        }
        if (!stillOpen()) return;
        const resumed = sessions.isResumed(key);
        saveBackendModels(backendScope(), configOptions);
        set({
          modes: loaded.modes ?? get().modes,
          configOptions,
        });
        saveLastSession(cwd, id, sessionBackendId(), get().workspaceScope);
        if (
          !resumed &&
          get().currentId === id &&
          get().status !== "streaming" &&
          !turns.activeRunBySession.has(key)
        ) {
          const marker = interruptedMarker(get().items);
          if (marker) {
            set((state) => ({ items: [...state.items, marker] }));
          }
        }
        if (!resumed && get().currentId === id) {
          // Let init() finish settling the connection status before a queued
          // follow-up starts another turn.
          setTimeout(() => {
            void drainQueue(id);
          }, 0);
        }
      } catch (error) {
        if (stillOpen()) {
          set({ status: "error", error: errorMessage(error) });
        }
      } finally {
        if (openCapture) sessions.dropOpenCapture(key);
        const needsRefresh =
          sessions.clearResumed(key) && get().currentId === id;
        release();
        if (needsRefresh) {
          setTimeout(() => {
            void get().openSession(id);
          }, 0);
        }
      }
    },

    ...createWorkspaceSwitchActions({
      get,
      set,
      backendScope,
      activeConnection,
      discardConnection,
      cancelReconnect,
      cancelPendingElicitations,
      resolveAllPermissions,
      resolvePermissionsForSession,
      requestWorkspaceTrust,
      rememberSideSession,
      warmSnapshots,
      syncRunning,
      getRemoteWorkspacePath: () => remoteWorkspacePath,
      getTrustResolver: () => trustResolver,
      setTrustResolver: (value) => {
        trustResolver = value;
      },
      getSideChatEpoch: () => sideChatEpoch,
      setSideChatEpoch: (value) => {
        sideChatEpoch = value;
      },
      getConnectEpoch: () => pool.epoch,
      setConnectEpoch: (value) => {
        pool.epoch = value;
      },
      setConnecting: (value) => {
        pool.connecting = value;
      },
      setClosedSignal: (value) => {
        pool.closedSignal = value;
      },
      connections: pool.connections,
      activeRunBySession: turns.activeRunBySession,
      runningSessions: turns.runningSessions,
      pendingSteerMessages: turns.pendingSteerMessages,
      hiddenSessionIds,
      queuedBySession,
    }),

    async answerWorkspaceTrust(decision) {
      const resolver = trustResolver;
      if (!resolver) return;
      const prompt = get().workspaceTrustPrompt;

      if (decision !== "cancelled" && prompt) {
        try {
          await setWorkspaceTrust(prompt.path, decision === "trusted");
        } catch (error) {
          // Keep the dialog open so the user can retry or cancel; the
          // pending `setWorkspace` promise stays unresolved.
          const message = errorMessage(error);
          set({ workspaceTrustError: message, error: message });
          return;
        }
      }
      trustResolver = null;
      set({ workspaceTrustPrompt: null, workspaceTrustError: null });
      resolver(decision);
    },

    async refreshWorkspaceTrust(path?: string) {
      if (!isTauri()) {
        set({ workspaceTrustLoaded: true });
        return;
      }
      const target = path ?? get().workspace;
      if (!target) {
        set({ workspaceTrust: "unknown", workspaceTrustLoaded: true });
        return;
      }
      try {
        const status = await getWorkspaceTrust(target);
        set({ workspaceTrust: status ?? "unknown", workspaceTrustLoaded: true });
      } catch {
        set({ workspaceTrust: "unknown", workspaceTrustLoaded: true });
      }
    },

    async send(text: string, attachments: PromptAttachment[] = []) {
      if (get().readOnly) {
        set({ error: translate("只读连接无法发送消息") });
        return;
      }
      if (!get().workspace) {
        set({ status: "error", error: translate("请先选择工作区") });
        return;
      }
      const sessionId = get().currentId;
      const runId = sessionId
        ? turns.activeRunBySession.get(scopedKey(sessionId))
        : undefined;
      if (sessionId && (get().status === "streaming" || runId)) {
        enqueueMessage(sessionId, text, attachments);
        return;
      }
      if (sessionId) {
        const pending = queuedBySession.get(queuedKey(sessionId));
        if (pending && pending.length > 0) {
          pending.push({ text, attachments });
          const next = takeQueued(sessionId);
          if (next) await promptNow(next.text, next.attachments);
          return;
        }
      }
      await promptNow(text, attachments);
    },

    async steer(text: string, attachments: PromptAttachment[] = []) {
      if (get().readOnly) {
        set({ error: translate("只读连接无法发送消息") });
        return;
      }
      if (!get().workspace) {
        set({ status: "error", error: translate("请先选择工作区") });
        return;
      }
      const sessionId = get().currentId;
      const backendId = backendScope();
      const runId = sessionId
        ? turns.activeRunBySession.get(scopedKey(sessionId, backendId))
        : undefined;
      if (
        !sessionId ||
        !runId
      ) {
        await get().send(text, attachments);
        return;
      }
      try {
        const conn = await ensureConnection();
        if (!conn.steer) {
          await get().send(text, attachments);
          return;
        }
        const blocks = promptContent(text, attachments);
        const statusLine = getModelStatusLineEnabled()
          ? harnessStatusLine(
              get().usage,
              get().usageBySession[sessionId]?.session ?? null,
            )
          : null;
        if (statusLine) blocks.unshift({ type: "text", text: statusLine });
        await gooseAction("sessionOps", translate("插话"), () =>
          conn.steer!(sessionId, blocks, runId),
        );
        set({ notice: translate("已插话，将在下一步生效") });
      } catch (error) {
        if (isMissingActiveRunError(error)) {
          // The run finished between the update and this request: queue it as
          // a normal follow-up instead of losing the message.
          turns.activeRunBySession.delete(scopedKey(sessionId, backendId));
          enqueueMessage(sessionId, text, attachments);
          void drainQueue(sessionId);
        } else {
          // Any other failure (timeout, transport) does not prove the run is
          // over: keep its active-run marker so turn.end / delegation settle
          // still fire, and surface the error instead of silently queuing.
          set({
            notice: translate("插话失败：{message}", {
              message: errorMessage(error),
            }),
          });
        }
      }
    },

    async regenerate() {
      if (get().readOnly) return;
      if (get().status === "streaming") return;
      cancelReconnect();
      const sessionEpoch = pool.epoch;
      const turnBackendId = backendScope();
      const items = get().items;
      let lastUser = -1;
      for (let index = items.length - 1; index >= 0; index -= 1) {
        if (items[index].kind === "user") {
          lastUser = index;
          break;
        }
      }
      if (lastUser < 0) return;
      const userItem = items[lastUser];
      if (userItem.kind !== "user") return;
      const text = userItem.text;
      const attachments = userItem.attachments ?? [];
      const sessionId = get().currentId;
      if (!sessionId) return;
      const activeKey = scopedKey(sessionId, turnBackendId);
      if (turns.activeRunBySession.has(activeKey)) return;
      let turnGeneration: TurnToken | null = null;
      const turnSettled: { fn: (() => void) | null } = { fn: null };
      let settledPromise: Promise<void> | null = null;
      const staleTurn = () => turns.isStale(turnGeneration);
      const stillOwned = () =>
        !staleTurn() &&
        sessionEpoch === pool.epoch &&
        backendScope() === turnBackendId &&
        get().currentId === sessionId;
      try {
        const conn = await ensureConnection();
        if (!stillOwned()) return;
        // Drop the stored user message and the reply after it; the prompt
        // below writes the message again exactly once.
        await gooseAction("sessionOps", translate("重试上一条"), async () => {
          await conn.truncateLastUser?.(sessionId);
        });
        if (!stillOwned()) return;
        turnGeneration = turns.beginTurn(activeKey);
        settledPromise = new Promise<void>((resolve) => {
          turnSettled.fn = resolve;
        });
        turnInFlight.set(activeKey, settledPromise);
        turns.runningSessions.add(activeKey);
        syncRunning();
        resolvePermissionsForSession(
          sessionId,
          { outcome: { outcome: "cancelled" } },
          turnBackendId,
        );
        cancelPendingElicitations(sessionId, turnBackendId);
        patchActiveSession(
          sessionId,
          {
            items: items.slice(0, lastUser + 1),
            status: "streaming",
            notice: null,
            suggestion: null,
            permission: null,
          },
          turnBackendId,
        );
        const response = await promptWithWatchdog(
          conn,
          sessionId,
          promptContent(text, attachments),
          turnBackendId,
        );
        if (staleTurn()) return;
        recordTurnMetrics(turnBackendId, sessionId, response);
        // The run is over for this session regardless of which session is on
        // screen now: leaving the marker behind makes a backgrounded
        // regenerate reopen as streaming and blocks all further sends.
        turns.activeRunBySession.delete(activeKey);
        if (get().currentId === sessionId && backendScope() === turnBackendId) {
          if (get().status === "streaming") {
            await loadSessions(conn, sessionEpoch);
            if (staleTurn()) return;
          }
          patchActiveSession(sessionId, { status: "ready" }, turnBackendId);
          const notice = turnNotice(response, userItem.id);
          if (notice) set({ notice });
          await drainQueue(sessionId);
          void maybeSuggestQuestion(sessionId);
        }
      } catch (error) {
        if (staleTurn()) return;
        recordTurnFailed();
        turns.activeRunBySession.delete(activeKey);
        turns.failedSessions.add(activeKey);
        resolvePermissionsForSession(
          sessionId,
          { outcome: { outcome: "cancelled" } },
          turnBackendId,
        );
        cancelPendingElicitations(sessionId, turnBackendId);
        patchActiveSession(
          sessionId,
          {
            status: "error",
            error: errorMessage(error),
          },
          turnBackendId,
        );
      } finally {
        if (!staleTurn()) {
          turns.runningSessions.delete(activeKey);
          syncRunning();
          notifyIdle(sessionId, turnBackendId);
        }
        if (turnGeneration) turns.finishGeneration(turnGeneration);
        if (turnSettled.fn) {
          if (turnInFlight.get(activeKey) === settledPromise) {
            turnInFlight.delete(activeKey);
          }
          turnSettled.fn();
        }
      }
    },

    async cancel() {
      if (get().readOnly) return;
      const sessionId = get().currentId;
      if (sessionId) {
        const key = scopedKey(sessionId);
        turns.bumpGeneration(key);
        turns.activeRunBySession.delete(key);
        pendingCheckpoints.delete(key);
        pendingCheckpointPromises.delete(key);
        racedCheckpoints.delete(key);
        queuedBySession.delete(queuedKey(sessionId));
        turns.runningSessions.delete(key);
        syncQueued();
        syncRunning();
      }
      if (sessionId) {
        resolvePermissionsForSession(
          sessionId,
          { outcome: { outcome: "cancelled" } },
          backendScope(),
        );
        cancelPendingElicitations(sessionId, backendScope());
      }
      set({ status: "ready" });
      if (sessionId) notifyIdle(sessionId);
      if (sessionId && activeConnection()) {
        await activeConnection()!.cancel(sessionId);
        void settleDelegationTurn(sessionId, "cancelled");
      }
    },

    async dictationAvailability() {
      try {
        const conn = await ensureConnection();
        if (!conn.dictationConfig) {
          return { ready: false, message: translate("当前后端不支持语音输入") };
        }
        const provider =
          getDictationProvider() === "model" ? "model" : "openai";
        const config = await gooseOptional("dictation", null, () =>
          conn.dictationConfig!(),
        );
        if (!config) {
          return { ready: false, message: translate("当前后端不支持语音输入") };
        }
        if (config.providers[provider]?.configured) {
          return { ready: true, message: "" };
        }
        if (provider === "model") {
          return {
            ready: false,
            message: translate("当前聊天模型不接受音频输入；请切换到支持音频的模型"),
          };
        }
        return {
          ready: false,
          message: translate("请先在 设置 → 聊天 中填写语音识别 API Key"),
        };
      } catch (error) {
        return { ready: false, message: errorMessage(error) };
      }
    },

    async transcribeAudio(audio, mimeType) {
      const conn = await ensureConnection();
      if (!conn.transcribeDictation) {
        throw new Error(translate("当前后端不支持语音输入"));
      }
      const provider =
        getDictationProvider() === "model" ? "model" : "openai";
      return gooseAction("dictation", translate("语音输入"), () =>
        conn.transcribeDictation!(audio, mimeType, provider),
      );
    },

    async checkSkillsLock() {
      if (get().readOnly) return [];
      try {
        const workspace = get().workspace;
        if (!workspace) return [];
        const lock = await loadSkillsLock(workspace);
        if (!lock) return [];
        const conn = await ensureConnection();
        if (!conn.listSkills) return [];
        // `null` fallback: a backend without the skills family must skip the
        // compare entirely. Comparing `[]` would report every locked skill as
        // missing and raise a drift notice on every connect.
        const skills = await gooseOptional<SkillEntry[] | null>(
          "skills",
          null,
          () => conn.listSkills!(workspace),
        );
        if (!skills) return [];
        const statuses = await compareSkillsLock(skills, lock);
        const drift = statuses.filter((status) => status.state !== "locked");
        if (drift.length > 0) {
          set({
          notice: translate("技能锁有 {count} 处变更", {
            count: drift.length,
          }),
        });
        }
        return statuses;
      } catch {
        return [];
      }
    },

    async getDiagnostics(level) {      const sessionId = get().currentId;
      if (!sessionId) {
        throw new Error(translate("请先选择会话"));
      }
      const conn = await ensureConnection();
      if (!conn.getDiagnostics) {
        throw new Error(translate("当前后端不支持诊断"));
      }
      return gooseAction("diagnostics", translate("诊断"), () =>
        conn.getDiagnostics!(sessionId, level),
      );
    },

    ...createPermissionActions({
      get,
      getPending: () => pendingPermissions,
      getAttentionItems: () => attentionItems,
      setAttentionItems: (items) => {
        attentionItems = items;
      },
      publishAttention,
      backendScope,
      syncPermissionState,
      resolveElicitation,
    }),
    dismissOAuth() {
      set({ oauth: null });
    },

    ...createAttentionReadActions({
      getItems: () => attentionItems,
      setItems: (items) => {
        attentionItems = items;
      },
      publish: publishAttention,
    }),

    async activateAttention(id) {
      const item = attentionItems.find((entry) => entry.id === id);
      if (!item) return;
      if (
        item.backendId &&
        item.backendId !== backendScope() &&
        isTauri() &&
        isFeatureEnabled("MultiBackend")
      ) {
        if (!(await selectBackendWithConfirm(item.backendId))) return;
        if (get().status === "error" || get().error) return;
      }
      const session = get().sessions.find(
        (entry) => entry.sessionId === item.sessionId,
      );
      const cwd = session?.cwd;
      if (
        cwd &&
        normalizeWorkspacePath(cwd, get().workspaceScope) !== normalizeWorkspacePath(get().workspace, get().workspaceScope)
      ) {
        if (item.kind === "permission") {
          set({ notice: translate("该审批属于其他工作区，请先切换工作区") });
          return;
        }
        // `setWorkspace` is the *local* switcher: its own comment says every caller
        // hands it a local path, it disconnects the remote session first, and it then
        // persists under whatever scope is left — which is `local`. Feeding it a
        // remote `session.cwd` therefore wrote the remote path into `siduo.workspace`
        // (F-18). A remote session changes the workspace in memory only.
        if (get().workspaceScope === "remote") {
          await get().enterScope("remote", cwd);
        } else {
          await get().setWorkspace(cwd);
        }
      }
      await get().openSession(item.sessionId);
      if (!isTransientAttentionKind(item.kind)) {
        attentionItems = markAttentionItemRead(attentionItems, id);
        publishAttention();
      }
    },

    async setMode(modeId: string) {
      const sessionId = get().currentId;
      const conn = activeConnection();
      if (!sessionId || !conn) return;
      const sessionEpoch = pool.epoch;
      const backendId = backendScope();
      const stillCurrent = () =>
        sessionEpoch === pool.epoch &&
        backendId === backendScope() &&
        get().currentId === sessionId;
      await conn.setMode(sessionId, modeId);
      if (!stillCurrent()) return;
      const modes = get().modes as {
        currentModeId?: string;
      } | null;
      if (modes) {
        set({ modes: { ...modes, currentModeId: modeId } });
      }
    },

    async setProvider(providerId: string) {
      const sessionId = get().currentId;
      const conn = activeConnection();
      if (!sessionId || !conn) return;
      // Never push a provider this backend does not list: `siduo-*` ids only
      // exist in the bundled sidecar's custom providers, and an external agent
      // fails the switch with "Unknown provider".
      if (!providerAdvertised(get().configOptions, providerId)) return;
      const sessionEpoch = pool.epoch;
      const backendId = backendScope();
      const stillCurrent = () =>
        sessionEpoch === pool.epoch &&
        backendId === backendScope() &&
        get().currentId === sessionId;
      try {
        const response = await conn.setConfigOption(
          sessionId,
          "provider",
          providerId,
        );
        if (!stillCurrent()) return;
        const options = configOptionsFrom(response);
        const nextOptions =
          options ??
          withConfigValue(get().configOptions, "provider", providerId);
        set({
          configOptions: nextOptions,
          usage: null,
          contextReport: null,
        });
        saveLastProvider(providerId);
        void persistDefaultModel(providerId, loadLastModel(providerId));

        const savedModel = loadLastModel(providerId);
        const modelId = savedModel
          ? resolveModelId(nextOptions, savedModel)
          : "";
        if (
          modelId &&
          configValue(nextOptions, "model") !== modelId
        ) {
          try {
            const modelResponse = await conn.setConfigOption(
              sessionId,
              "model",
              modelId,
            );
            if (!stillCurrent()) return;
            set({
              configOptions:
                configOptionsFrom(modelResponse) ??
                withConfigValue(get().configOptions, "model", modelId),
            });
          } catch {
            // Ignore a stale saved model; the provider switch stands.
          }
        }
      } catch (error) {
        if (!stillCurrent()) return;
        set({ error: errorMessage(error) });
      }
    },

    async setModel(modelId: string) {
      const sessionId = get().currentId;
      const conn = activeConnection();
      if (!sessionId || !conn) return;
      // Send the backend's own model value, without display suffixes such as
      // `[1M]` that a provider API rejects.
      const resolved = resolveModelId(get().configOptions, modelId);
      if (!resolved) return;
      const sessionEpoch = pool.epoch;
      const backendId = backendScope();
      const stillCurrent = () =>
        sessionEpoch === pool.epoch &&
        backendId === backendScope() &&
        get().currentId === sessionId;
      try {
        const response = await conn.setConfigOption(
          sessionId,
          "model",
          resolved,
        );
        if (!stillCurrent()) return;
        const options = configOptionsFrom(response);
        set({
          configOptions:
            options ?? withConfigValue(get().configOptions, "model", resolved),
          usage: null,
          contextReport: null,
        });
        const providerId = configValue(get().configOptions, "provider");
        if (providerId) {
          saveLastModel(providerId, resolved);
          void persistDefaultModel(providerId, resolved);
        }
      } catch (error) {
        if (!stillCurrent()) return;
        set({ error: errorMessage(error) });
      }
    },

    async setThinkingEffort(value: string) {
      const sessionId = get().currentId;
      const conn = activeConnection();
      if (!sessionId || !conn) return;
      const sessionEpoch = pool.epoch;
      const backendId = backendScope();
      const stillCurrent = () =>
        sessionEpoch === pool.epoch &&
        backendId === backendScope() &&
        get().currentId === sessionId;
      try {
        const response = await conn.setConfigOption(
          sessionId,
          "thinking_effort",
          value,
        );
        if (!stillCurrent()) return;
        const options = configOptionsFrom(response);
        set({
          configOptions:
            options ??
            withConfigValue(get().configOptions, "thinking_effort", value),
        });
      } catch (error) {
        if (!stillCurrent()) return;
        set({ error: errorMessage(error) });
      }
    },
  };
}

export function branchParentId(session: SessionInfo): string | undefined {
  const parent = session._meta?.parentSessionId;
  return typeof parent === "string" && parent ? parent : undefined;
}

export function nextBranchName(
  sourceTitle: string,
  sessions: SessionInfo[],
  sourceId: string,
  forkedId: string,
): string {
  const branchLabel = translate("分支");
  const prefix = `${sourceTitle} · ${branchLabel} `;
  const used = new Set(
    sessions
      .filter(
        (session) =>
          session.sessionId !== forkedId &&
          branchParentId(session) === sourceId,
      )
      .map((session) => session.title ?? "")
      .filter((title) => title.startsWith(prefix))
      .map((title) => Number(title.slice(prefix.length)))
      .filter((number) => Number.isInteger(number) && number > 0),
  );
  let branchNumber = 1;
  while (used.has(branchNumber)) branchNumber += 1;
  return `${prefix}${branchNumber}`;
}

export function createAppStore(
  connectionFactory: (boot?: Bootstrap) => Promise<AcpConnection>,
  bootstrap: Bootstrap | (() => Promise<Bootstrap>),
) {
  const provider =
    typeof bootstrap === "function" ? bootstrap : async () => bootstrap;
  return create<AppState>()((set, get) =>
    createState(set, get, connectionFactory, provider),
  );
}

export const useAppStore = create<AppState>()((set, get) =>
  createState(
    set,
    get,
    async (provided?: Bootstrap) => {
      const boot = provided ?? (await resolveBootstrap());
      // Empty is a real backend state, not a crash: `usableAcpUrl` turns it into
      // the sentence the banner shows (F-3).
      return connectAcp({
        acpUrl: usableAcpUrl(boot.acpUrl),
        token: boot.token,
        connectAttempts: 1,
      });
    },
    resolveBootstrap,
  ),
);

const trackSkillUsage = createSkillUsageTracker();

useAppStore.subscribe((state, previous) => {
  if (state.items === previous.items) return;
  trackSkillUsage(state.items);
});
