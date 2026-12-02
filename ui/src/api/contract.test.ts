import { describe, expect, it } from "vitest";

import fixture from "./__fixtures__/contract.json";
import * as T from "./types";

// Written by apps/dots-app/src/contract.rs. Regenerate with
// `UPDATE_CONTRACT=1 cargo test -p dots-app contract`.
type SampleName = Exclude<keyof typeof fixture, "Enums" | "Limits" | "Commands">;
const schemas: Record<SampleName, { parse: (v: unknown) => unknown }> = {
  DotSpec: T.DotSpec,
  Schedule: T.Schedule.array(),
  ScheduleSkip: T.ScheduleSkip,
  TopicInfo: T.TopicInfo,
  ScheduledMessage: T.ScheduledMessage,
  ScheduledMessageFailed: T.ScheduledMessage,
  RunSentLate: T.Run,
  StagedAttachment: T.StagedAttachment,
  RunWithAttachments: T.Run,
  ConversationFile: T.ConversationFile,
  ConversationFileGone: T.ConversationFile,
  NewDotSpec: T.DotSpec,
  ModelOption: T.ModelOption.array(),
  Dot: T.Dot,
  DotMade: T.Dot,
  MakeRequest: T.MakeRequest.array(),
  MakeRequestCard: T.MakeRequestCard.array(),
  MakingCard: T.MakingCard.array(),
  ScannedAgent: T.ScannedAgent.array(),
  AgentImport: T.AgentImport,
  KitDraft: T.KitDraft,
  KitSaved: T.KitSaved,
  KitOffer: T.KitOffer,
  KitOfferFirst: T.KitOffer,
  KitInstalled: T.KitInstalled,
  Run: T.Run,
  RunWaiting: T.Run,
  RunCapped: T.Run,
  SpendToday: T.SpendToday,
  ThreadContext: T.ThreadContext.array(),
  RunContextReport: T.RunContextReport,
  RunNotDelivered: T.Run,
  DeliveryCounts: T.DeliveryCounts,
  UsageCountsState: T.UsageCountsState.array(),
  UsageCountsReport: T.UsageCountsReport.array(),
  RunEventRecord: T.RunEventRecord,
  RunEventData: T.RunEventData.array(),
  ResultCheck: T.ResultCheck.array(),
  Approval: T.Approval,
  ApprovalFromPhone: T.Approval,
  RuleCandidate: T.RuleCandidate.array(),
  ApprovalGuard: T.ApprovalGuard,
  RuntimeEvent: T.RuntimeEvent.array(),
  Status: T.Status,
  Settings: T.Settings,
  ChatGptStatus: T.ChatGptStatus.array(),
  SettingsSaved: T.SettingsSaved,
  DotOverview: T.DotOverview,
  Inbox: T.Inbox,
  InboxKey: T.InboxKey.array(),
  InboxMark: T.InboxMark.array(),
  InboxKeys: T.InboxKey.array(),
  LibraryConfig: T.LibraryConfig.array(),
  McpServerConfig: T.McpServerConfig.array(),
  LibraryItem: T.LibraryItem.array(),
  LibraryEntry: T.LibraryEntry.array(),
  ContextDocuments: T.ContextDocuments,
  McpCatalog: T.McpCatalog,
  McpProbe: T.McpProbe,
  ScannedSkill: T.ScannedSkill.array(),
  DraftRequest: T.DraftRequest.array(),
  SetupRequest: T.SetupRequest.array(),
  SetupAnswer: T.SetupAnswer.array(),
  SetupApplied: T.SetupApplied.array(),
  DraftSummary: T.DraftSummary,
  InstalledPlugin: T.InstalledPlugin.array(),
  EnvVariable: T.EnvVariable.array(),
  EnvEntry: T.EnvEntry.array(),
  WorktreeDiff: T.WorktreeDiff,
  CodeListing: T.CodeListing,
  CodeFile: T.CodeFile.array(),
  CodeSaved: T.CodeSaved,
  ServerInfo: T.ServerInfo.array(),
  LspEvent: T.LspEvent.array(),
  SearchResults: T.SearchResults,
  CodeStatus: T.CodeStatus.array(),
  TerminalEvent: T.TerminalEvent.array(),
  FileSides: T.FileSides.array(),
  RunChanges: T.RunChanges,
  RunChangesNone: T.RunChanges.nullable(),
  RunChangesUnavailable: T.RunChanges,
  ChangesPreview: T.ChangesPreview,
  UndoOutcome: T.UndoOutcome,
  CmdError: T.CmdError,
  StartupError: T.StartupError,
  UpdateNote: T.UpdateNote.array(),
  UpdateStatus: T.UpdateStatus.array(),
  CheckOutcome: T.CheckOutcome.array(),
  PublisherStatus: T.PublisherStatus.array(),
  PageState: T.PageState.array(),
  PullOpened: T.PullOpened,
  ReleaseNotes: T.ReleaseNotes.nullable().array(),
  Message: T.Message.array(),
  FollowUp: T.FollowUp.array(),
  Memory: T.Memory.array(),
  ProjectMemories: T.ProjectMemories,
  Intent: T.Intent.array(),
  IntentsView: T.IntentsView,
  IntentFields: T.IntentFields,
  SearchQuery: T.SearchQuery,
  SearchHit: T.SearchHit.array(),
  GraphStatus: T.GraphStatus.array(),
  GraphView: T.GraphView.array(),
  NodeDetail: T.NodeDetail,
  ViewNode: T.ViewNode.array(),
  VoiceEvent: T.VoiceEvent.array(),
  VoiceStatus: T.VoiceStatus.array(),
  VoiceDevices: T.VoiceDevices.array(),
  VoiceSetup: T.VoiceSetup.array(),
  VoiceMemory: T.VoiceMemory.array(),
  View: T.View.array(),
  Watcher: T.Watcher.array(),
  WatchHours: T.WatchHours,
  BrowserStatus: T.BrowserStatus,
  ManagedPolicy: T.ManagedPolicy,
  ManagedPolicyUnread: T.ManagedPolicy,
  ManagedCheck: T.ManagedCheck,
  AppRow: T.AppRow.array(),
  KeptData: T.KeptData.array(),
  BundledOffer: T.BundledOffer.array(),
  RunLink: T.RunLink,
  AppFile: T.AppFile.array(),
  AppCall: T.AppCall.array(),
  AppProposal: T.AppProposal.array(),
  InstructionProposal: T.InstructionProposal.array(),
  ToolsChanged: T.ToolsChanged.array(),
  Identity: T.Identity,
  CurrentScope: T.CurrentScope,
  OrgSummary: T.OrgSummary.array(),
  JoinPreview: T.JoinPreview.array(),
  MembersView: T.MembersView,
  CreatedInvite: T.CreatedInvite,
  RequestPreview: T.RequestPreview.array(),
  EditOutcome: T.EditOutcome.array(),
  OrgEntry: T.OrgEntry.array(),
  AuditView: T.AuditView.array(),
  SourceCreds: T.SourceCreds.array(),
  GrantStatus: T.GrantStatus.array(),
  LimitsState: T.LimitsState.array(),
  UsageSummary: T.UsageSummary,
  ClaudeUsage: T.ClaudeUsage.array(),
  ClaudeScan: T.ClaudeScan,
  WorkspaceView: T.WorkspaceView.array(),
  DotAccess: T.DotAccess.array(),
  GuardrailsView: T.GuardrailsView.array(),
  Guardrails: T.Guardrails,
  RoleRow: T.RoleRow.array(),
  PolicyCeiling: T.PolicyCeiling.array(),
  ApprovalGuardrail: T.ApprovalGuardrail.array(),
  ApiKeyView: T.ApiKeyView.array(),
  CreatedApiKey: T.CreatedApiKey,
  PhoneStatus: T.PhoneStatus.array(),
  PairingView: T.PairingView,
  PhoneDevice: T.PhoneDevice.array(),
  PhoneAction: T.PhoneAction.array(),
  RosterEdit: T.RosterEdit.array(),
  Team: T.Team.array(),
  TeamSpec: T.TeamSpec,
  Project: T.Project,
  ProjectSpec: T.ProjectSpec.array(),
  WorkflowSpec: T.WorkflowSpec.array(),
  Workflow: T.Workflow.array(),
  WorkflowProblem: T.WorkflowProblem.array(),
  WorkflowRunFilter: T.WorkflowRunFilter.array(),
  WorkflowRun: T.WorkflowRun.array(),
  CheckView: T.CheckView,
  Standing: T.Standing,
  WorkflowDraft: T.WorkflowDraft,
  SeenChat: T.SeenChat.array(),
  CheckTip: T.CheckTip.array(),
  StepDotRun: T.StepDotRun.array(),
  ConnectorEntry: T.ConnectorEntry.array(),
  RuntimeCheck: T.RuntimeCheck.array(),
};

// The UI parses live data with these schemas, so it must know every variant the core has.
const enums: Record<keyof typeof fixture.Enums, { options: readonly string[] }> = {
  EngineKind: T.EngineKind,
  WorkspaceMode: T.WorkspaceMode,
  TriggerKind: T.TriggerKind,
  RunStatus: T.RunStatus,
  Delivery: T.Delivery,
  WaitReason: T.WaitReason,
  ScheduledStatus: T.ScheduledStatus,
  ScheduledWait: T.ScheduledWait,
  FileSource: T.FileSource,
  ApprovalStatus: T.ApprovalStatus,
  ApplyState: T.ApplyState,
  Action: T.Action,
  Preset: T.Preset,
  FileStatus: T.FileStatus,
  ScheduleStatus: T.ScheduleStatus,
  CmdErrorKind: T.CmdErrorKind,
  LibraryKind: T.LibraryKind,
  CatalogStatus: T.CatalogStatus,
  MessageKind: T.MessageKind,
  FollowUpStatus: T.FollowUpStatus,
  EntryKind: T.EntryKind,
  MemorySource: T.MemorySource,
  MemoryKind: T.MemoryKind,
  MemoryScope: T.MemoryScope,
  ProposalStatus: T.ProposalStatus,
  InstructionStatus: T.InstructionStatus,
  WatcherKind: T.WatcherKind,
  PausedReason: T.PausedReason,
  UsagePeriod: T.UsagePeriod,
  FolderEvent: T.FolderEvent,
  GithubEvent: T.GithubEvent,
  WaitingOn: T.WaitingOn,
  DoneNotices: T.DoneNotices,
  WorkflowTrigger: T.WorkflowTrigger,
  WorkflowRunStatus: T.WorkflowRunStatus,
  StepRunStatus: T.StepRunStatus,
  GrantState: T.GrantState,
  AuditEvent: T.AuditEvent,
  HistoryState: T.HistoryState,
  ValueSource: T.ValueSource,
  PersonalMode: T.PersonalMode,
  InviteState: T.InviteState,
  WorkspaceRole: T.WorkspaceRole,
  GitAction: T.GitAction,
  GuardRole: T.GuardRole,
  RolePermission: T.RolePermission,
  InboxKind: T.InboxKind,
  MakeDecision: T.MakeDecision,
  RequestStatus: T.RequestStatus,
  RequestKind: T.RequestKind,
  JobStatus: T.JobStatus,
  JobEnd: T.JobEnd,
  ConnectorState: T.ConnectorState,
  AuthKind: T.AuthKind,
  Trust: T.Trust,
  Category: T.Category,
  SearchKind: T.SearchKind,
  ContextChoice: T.ContextChoice,
};

describe("Rust/TypeScript contract", () => {
  for (const [name, schema] of Object.entries(schemas)) {
    it(`parses the Rust sample of ${name}`, () => {
      expect(() => schema.parse(fixture[name as SampleName])).not.toThrow();
    });
  }

  it("rejects a field the schema does not know", () => {
    expect(() => T.Run.parse({ ...fixture.Run, extra: 1 })).toThrow();
  });

  it("rejects an API key view or a made key with a field the schema does not know", () => {
    // A key's text must never ride along in a listed key.
    const [key] = fixture.ApiKeyView;
    expect(() => T.ApiKeyView.parse({ ...key, secret: "dots_sk_x" })).toThrow();
    expect(() => T.CreatedApiKey.parse({ ...fixture.CreatedApiKey, extra: 1 })).toThrow();
  });

  for (const [name, schema] of Object.entries(enums)) {
    it(`knows every ${name} the core has`, () => {
      const core = fixture.Enums[name as keyof typeof fixture.Enums];
      expect([...schema.options].sort()).toEqual([...core].sort());
    });
  }

  it("has a sample of every engine event kind", () => {
    const kinds = T.RunEventData.options.map((o) => o.shape.kind.value);
    expect(fixture.RunEventData.map((e) => e.kind).sort()).toEqual([...kinds].sort());
  });

  it("has a making card of every kind, and an ask card of every kind of request", () => {
    const kinds = T.MakingCard.options.map((o) => o.shape.kind.value);
    expect([...new Set(fixture.MakingCard.map((c) => c.kind))].sort()).toEqual([...kinds].sort());
    expect([...new Set(fixture.MakeRequestCard.map((c) => c.request.kind))].sort()).toEqual(
      [...T.RequestKind.options].sort(),
    );
  });

  it("has a sample of every runtime event type", () => {
    const types = T.RuntimeEvent.options.map((o) => o.shape.type.value);
    expect([...new Set(fixture.RuntimeEvent.map((e) => e.type))].sort()).toEqual([...types].sort());
  });

  it("has a sample of every Library kind and server transport", () => {
    const kinds = T.LibraryConfig.options.map((o) => o.shape.kind.value);
    expect([...new Set(fixture.LibraryConfig.map((c) => c.kind))].sort()).toEqual(
      [...kinds].sort(),
    );
    expect([...new Set(fixture.LibraryEntry.map((e) => e.kind))].sort()).toEqual(
      [...kinds].sort(),
    );
    const transports = T.McpServerConfig.options.map((o) => o.shape.transport.value);
    expect(fixture.McpServerConfig.map((c) => c.transport).sort()).toEqual(
      [...transports].sort(),
    );
  });

  it("has a catalog sample of every status", () => {
    const statuses = fixture.LibraryEntry.map((e) => e.catalog?.status);
    expect(statuses).toEqual(expect.arrayContaining(["accepted", "changed"]));
  });

  it("has a sample of every schedule kind and bound", () => {
    const kinds = T.ScheduleRule.options.map((o) => o.shape.kind.value);
    expect([...new Set(fixture.Schedule.map((s) => s.rule.kind))].sort()).toEqual(
      [...kinds].sort(),
    );
    expect(fixture.Schedule.map((s) => s.until && Object.keys(s.until)[0])).toEqual(
      expect.arrayContaining([null, "count", "date"]),
    );
  });

  it("has an org sample of every status, and sign-in details of every kind", () => {
    const statuses = T.OrgSummary.options.map((o) => o.shape.status.value);
    expect([...new Set(fixture.OrgSummary.map((o) => o.status))].sort()).toEqual(
      [...statuses].sort(),
    );
    const kinds = T.SourceCreds.options.map((o) => o.shape.kind.value);
    expect(fixture.SourceCreds.map((c) => c.kind).sort()).toEqual([...kinds].sort());
    // `use` globs with a deny, and none while no policy is accepted.
    const rules = fixture.OrgSummary.map((o) => o.use_rules);
    expect(rules).toEqual(expect.arrayContaining([null]));
    expect(rules.some((r) => r !== null && r.deny.length > 0)).toBe(true);
  });

  it("has a catalog sample in an org's scope and a changed list of each scope", () => {
    const scopes = fixture.LibraryEntry.flatMap((e) => e.catalogs.map((c) => c.scope));
    expect(scopes).toEqual(expect.arrayContaining(["personal", "acme-eng"]));
    expect(fixture.ToolsChanged.map((t) => t.scope)).toEqual(["personal", "acme-eng"]);
  });

  it("has a grant status of each source and of the reasons the editor shows", () => {
    const statuses = fixture.GrantStatus.map((g) => g.status);
    expect(statuses).toEqual(
      expect.arrayContaining([
        "ok",
        "denied_by_policy",
        "shell_secrets_forbidden",
        "org_removed",
      ]),
    );
    const sources = fixture.GrantStatus.filter((g) => g.status === "ok").map((g) => g.source);
    expect(sources).toEqual(expect.arrayContaining(["org", "personal"]));
  });

  it("has a sample of every update state", () => {
    const states = T.UpdateNote.options.map((o) => o.shape.state.value);
    // Waiting and Installing come once per purpose, so the states are compared as a set.
    expect([...new Set(fixture.UpdateNote.map((n) => n.state))].sort()).toEqual([...states].sort());
  });

  it("mirrors the core's limits", () => {
    expect(T.LIMITS).toEqual(fixture.Limits);
  });
});
