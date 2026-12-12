// Mirrors of the Rust JSON the app sends and receives. Each schema is strict, and
// contract.test.ts parses a sample of every type written by the Rust side
// (apps/dots-app/src/contract.rs), so the two cannot drift apart silently.
import { z } from "zod";

export const ChatGptStatus = z.strictObject({
  configured: z.boolean(),
  signing_in: z.boolean(),
  account: z.strictObject({ name: z.string().nullable(), email: z.string().nullable() }).nullable(),
  setup_error: z.string().nullable(),
  expires_at: z.iso.datetime({ offset: true }).nullable(),
});
export type ChatGptStatus = z.infer<typeof ChatGptStatus>;

const nullable = <T extends z.ZodType>(t: T) => t.nullable();

export const EngineKind = z.enum(["claude", "local"]);
export const WorkspaceMode = z.enum(["worktree", "folder"]);
export const TriggerKind = z.enum([
  "schedule",
  "webhook",
  "manual",
  "chat",
  "resume",
  // A run a dot scheduled for itself (check-ins spec section 6).
  "follow_up",
  // A run an app started (app library spec section 7).
  "app",
  // A step of a team's workflow (teams spec section 5).
  "workflow",
  // A run a watcher started: a file, an email or a GitHub event (watchers spec section 5).
  "watcher",
  // A run a caller with an API key started through /v1 (accounts spec section 10).
  "api",
]);
export const RunStatus = z.enum([
  "queued",
  "running",
  "awaiting_approval",
  "succeeded",
  "failed",
  "cancelled",
]);
export const ApprovalStatus = z.enum(["pending", "approved", "denied", "expired"]);
// Where a call that Dots performs itself stands (a parked approval of a local dot).
export const ApplyState = z.enum([
  "queued",
  "applying",
  "applied",
  "failed",
  "unknown",
  "skipped",
]);
export const Action = z.enum(["allow", "ask", "deny"]);
export const Preset = z.enum(["read-only", "sandboxed", "trusted", "custom"]);
export const FileStatus = z.enum(["added", "modified", "deleted", "renamed"]);
export const ScheduleStatus = z.enum(["active", "completed", "expired"]);
export const LibraryKind = z.enum(["mcp_server", "skill", "plugin", "context", "app"]);
// Where an MCP server's tool list stands: accepted, changed since, last check failed, or never
// accepted.
export const CatalogStatus = z.enum(["accepted", "changed", "unreachable", "unchecked"]);

// Whether a chat message reached its dot (delivery tracking spec section 3).
export const Delivery = z.enum(["delivered", "waiting", "not_delivered"]);
// Why a message is still waiting.
export const WaitReason = z.enum([
  "busy",
  "usage_hold",
  "updating",
  "dot_busy",
  "queued",
  "spend_cap",
]);
// The size of model Auto picks for a run (auto model spec section 2).
export const ModelTier = z.enum(["small", "standard", "large"]);
export type ModelTier = z.infer<typeof ModelTier>;

export const Rule = z.strictObject({ tool: z.string(), action: Action });
export const Policy = z.strictObject({
  preset: Preset,
  rules: z.array(Rule),
  default: Action,
  mcp_default: Action,
  // "Always ask before sending or deleting": a call that sends or deletes asks even where a
  // rule, the preset or the default allows it. A deny still refuses it.
  ask_send_delete: z.boolean(),
});

// A dot's schedule (Scheduler v2 spec §2). Times are "HH:MM" and date-times
// "YYYY-MM-DDTHH:MM", local and without an offset; the core checks them. `anchor` (RFC 3339
// UTC) is the core's: the UI sends null, and the core keeps the stored phase.
export const Weekday = z.enum(["mon", "tue", "wed", "thu", "fri", "sat", "sun"]);
export const ScheduleRule = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("once"), at: z.string() }),
  z.strictObject({
    kind: z.literal("every"),
    minutes: z.number().int(),
    anchor: nullable(z.string()),
  }),
  z.strictObject({ kind: z.literal("daily"), time: z.string() }),
  z.strictObject({ kind: z.literal("weekly"), days: z.array(Weekday), time: z.string() }),
  z.strictObject({ kind: z.literal("cron"), expr: z.string() }),
]);
export const Until = z.union([
  z.strictObject({ count: z.number().int() }),
  z.strictObject({ date: z.string() }),
]);
export const Schedule = z.strictObject({
  rule: ScheduleRule,
  catch_up: z.boolean(),
  until: nullable(Until),
});

/// The Library items a dot uses, by name.
export const Uses = z.strictObject({
  mcp_servers: z.array(z.string()),
  skills: z.array(z.string()),
  plugins: z.array(z.string()),
  context: z.array(z.string()),
  apps: z.array(z.string()),
});

/// A dot's daily spending caps (spend caps design): estimated API USD and tokens (in + out)
/// since local midnight; null is no cap.
export const DotCaps = z.strictObject({
  daily_usd: nullable(z.number()),
  daily_tokens: nullable(z.number().int()),
});
export type DotCaps = z.infer<typeof DotCaps>;

/// When a Claude session is compacted or started fresh (context rules spec section 4): shares
/// of the context window, in percent (10 to 95, clear above compact).
export const ContextRules = z.strictObject({
  enabled: z.boolean(),
  compact_at: z.number().int(),
  clear_at: z.number().int(),
});
export type ContextRules = z.infer<typeof ContextRules>;

/// Whether a dot may make dots, and how many (dots-make-dots design section 5): `per_run` is
/// how many one run of it may make (1 to 10) and `total` how many made dots it may keep (1 to
/// 50) before Dots asks the person.
export const Making = z.strictObject({
  on: z.boolean(),
  per_run: z.number().int(),
  total: z.number().int(),
});
export type Making = z.infer<typeof Making>;

/// Who made a dot (dots-make-dots design sections 3 and 9): the maker (null once it is
/// deleted), the maker's name as it is now or last was, the maker's run that made the dot, and
/// the maker's one line on what the dot is for.
export const Made = z.strictObject({
  by_dot_id: nullable(z.string()),
  by_name: z.string(),
  run_id: z.string(),
  purpose: z.string(),
});
export type Made = z.infer<typeof Made>;

const dotSpecShape = {
  name: z.string(),
  instructions: z.string(),
  engine: EngineKind,
  model: z.string(),
  endpoint_url: nullable(z.string()),
  workdir: z.string(),
  workspace_mode: WorkspaceMode,
  schedule: nullable(Schedule),
  policy: Policy,
  uses: Uses,
  // Consumer (`mcp:<server>` or `shell`) to the variable names it may resolve.
  variables: z.record(z.string(), z.array(z.string())),
  // A visible Microsoft Edge with the dot's own profile (browser spec section 2.4).
  browser: z.boolean(),
  use_global_instructions: z.boolean(),
  // Each final answer gets a result check while Settings › Check every result is on.
  check_results: z.boolean(),
  // Runs get the project's code graph: the `graph` tool and the map in the prompt.
  use_graph: z.boolean(),
  use_user_settings: z.boolean(),
  max_turns: z.number().int(),
  timeout_secs: z.number().int(),
  approval_wait_secs: z.number().int(),
  // Quiet limit in seconds: null follows the app default, 0 is off, else 60 to 86400.
  quiet_limit_secs: nullable(z.number().int()),
  spend_cap: DotCaps,
  enabled: z.boolean(),
  // The dot's own context rules; null follows Settings.
  context_rules: nullable(ContextRules),
  // "Can make dots" and its two limits; off until the person turns it on.
  making: Making,
};
export const DotSpec = z.strictObject(dotSpecShape);
export const Dot = z.strictObject({
  id: z.string(),
  // The token itself is shown once, when it is made.
  has_webhook_token: z.boolean(),
  created_at: z.string(),
  updated_at: z.string(),
  // When the person last looked at its conversation (RFC 3339 UTC); null before the first time.
  seen_at: nullable(z.string()),
  // The org the dot belongs to, fixed when it is made; null is Personal. The org may have been
  // removed since, and the dot keeps its id.
  org_id: nullable(z.string()),
  // The workspace of its account the dot is in; "default" until it is moved.
  workspace_id: z.string(),
  // Who made the dot; null for a dot a person made.
  made: nullable(Made),
  ...dotSpecShape,
});

// A run's result check (result check spec): a quick second look at its final answer.
export const Verdict = z.enum(["looks_good", "has_concerns", "failed_task"]);
export const ResultCheck = z.discriminatedUnion("state", [
  // Running now; the run's notification waits for it.
  z.strictObject({ state: z.literal("checking"), model: z.string() }),
  z.strictObject({
    state: z.literal("done"),
    model: z.string(),
    verdict: Verdict,
    // Short sentences; empty for looks_good.
    concerns: z.array(z.string()),
    // 0 to 1, when the checker gave one.
    confidence: nullable(z.number()),
  }),
  // No verdict: why, in words for the person.
  z.strictObject({ state: z.literal("skipped"), reason: z.string() }),
]);

const runShape = {
  id: z.string(),
  dot_id: z.string(),
  root_run_id: z.string(),
  parent_run_id: nullable(z.string()),
  trigger: TriggerKind,
  payload: nullable(z.unknown()),
  status: RunStatus,
  session_id: nullable(z.string()),
  workspace_path: nullable(z.string()),
  branch: nullable(z.string()),
  base_commit: nullable(z.string()),
  summary: nullable(z.string()),
  error: nullable(z.string()),
  tokens_in: z.number().int(),
  tokens_out: z.number().int(),
  queued_at: z.string(),
  started_at: nullable(z.string()),
  ended_at: nullable(z.string()),
  reviewed_at: nullable(z.string()),
  // The failed scheduled run that this run retries.
  retry_of: nullable(z.string()),
  // What the run would cost on the API, as the claude CLI said; null for a local run.
  cost_usd: nullable(z.number()),
  // The person released it from the hold with Run anyway.
  hold_released: z.boolean(),
  // The workflow step the run works for (teams spec section 4).
  workflow_step_run_id: nullable(z.string()),
  // The part of tokens_in read from the prompt cache.
  tokens_cache_read: z.number().int(),
  // When the run went quiet (RFC 3339 UTC); null while it is not quiet.
  quiet_since: nullable(z.string()),
  // The quiet limit the run is held to, in seconds; null when none applies.
  quiet_limit_secs: nullable(z.number().int()),
  // The watchdog stopped the run for being quiet.
  quiet_stopped: z.boolean(),
  // When the message reached its dot's engine; null until then.
  delivered_at: nullable(z.string()),
  // When the core marked it as not delivered, and why.
  undelivered_at: nullable(z.string()),
  undelivered_reason: nullable(z.string()),
  // The person chose Retry or Discard for a message that did not get there.
  dismissed_at: nullable(z.string()),
  delivery: nullable(Delivery),
  wait_reason: nullable(WaitReason),
  // The words for a spend_cap wait ("Scout reached its $2.00 daily cap"); null otherwise.
  wait_detail: nullable(z.string()),
  // The person let it start once past a reached spending cap (Run once anyway).
  cap_released: z.boolean(),
  // The model the run's engine was started with; null before it starts.
  model: nullable(z.string()),
  // Auto's pick: the size and why ("code work: refactor"); null for a dot with its own model.
  model_tier: nullable(ModelTier),
  model_reason: nullable(z.string()),
  // The model Auto tried first, when the CLI could not use it.
  model_fallback_from: nullable(z.string()),
  // The result check of its final answer; null when none applies.
  result_check: nullable(ResultCheck),
  // The tokens its last turn sent (its context fill) and the window its engine reported.
  context_fill: nullable(z.number().int()),
  context_window: nullable(z.number().int()),
};
export const Run = z.strictObject(runShape);

/// Today's sends to a dot, whatever started them (resumes left out): sent, delivered and not
/// delivered.
export const DeliveryCounts = z.strictObject({
  sent: z.number().int(),
  delivered: z.number().int(),
  not_delivered: z.number().int(),
});
export type DeliveryCounts = z.infer<typeof DeliveryCounts>;

/// The hourly usage counts' state (usage counts spec): off until the person turns them on.
export const UsageCountsState = z.strictObject({
  enabled: z.boolean(),
  url: z.string().nullable(),
  install_id: z.string().nullable(),
  first_hour: z.string().nullable(),
  last_sent_hour: z.string().nullable(),
  last_sent_at: z.string().nullable(),
  last_error: z.string().nullable(),
});
export type UsageCountsState = z.infer<typeof UsageCountsState>;

/// One usage counts report, exactly as it is posted: numbers only, besides the random install
/// id (null before the counts were first turned on), the version of Dots and the hour.
export const UsageCountsReport = z.strictObject({
  schema: z.number().int(),
  install_id: z.string().nullable(),
  app_version: z.string(),
  hour_start: z.string(),
  runs_started: z.number().int(),
  runs_succeeded: z.number().int(),
  runs_failed: z.number().int(),
  messages_sent: z.number().int(),
  approvals_asked: z.number().int(),
  dots: z.number().int(),
});
export type UsageCountsReport = z.infer<typeof UsageCountsReport>;

export const RunEventRecord = z.strictObject({
  run_id: z.string(),
  seq: z.number().int(),
  ts: z.string(),
  kind: z.string(),
  data: z.unknown(),
});

// Claude's usage limits (usage and limits spec sections 3 to 6). A reading of one window as
// the claude CLI last reported it; utilization is the share used, 0 to 1 (it may exceed 1).
export const LimitReading = z.strictObject({
  window: z.string(),
  utilization: z.number(),
  resets_at: z.string(),
  status: z.string(),
  read_at: z.string(),
});
export const HoldShares = z.strictObject({
  enabled: z.boolean(),
  five_hour: z.number().int(),
  weekly: z.number().int(),
});
// five_hour and weekly are the known readings only (null once a window has reset).
export const LimitsState = z.strictObject({
  windows: z.array(LimitReading),
  five_hour: nullable(LimitReading),
  weekly: nullable(LimitReading),
  shares: HoldShares,
  holding: z.boolean(),
  draining: z.boolean(),
  rejected_until: nullable(z.string()),
  held_run_ids: z.array(z.string()),
  hold_until: nullable(z.string()),
});
export const HoldChange = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("started"), window: z.string(), utilization: z.number() }),
  z.strictObject({ kind: z.literal("ended") }),
]);
export const UsagePeriod = z.enum(["five_hours", "week", "month"]);
export const UsageRun = z.strictObject({
  run_id: z.string(),
  trigger: TriggerKind,
  started_at: z.string(),
  tokens_in: z.number().int(),
  tokens_out: z.number().int(),
  run_secs: nullable(z.number().int()),
  cost_usd: nullable(z.number()),
});
export const UsageRow = z.strictObject({
  dot_id: z.string(),
  dot_name: z.string(),
  engine: EngineKind,
  runs: z.number().int(),
  tokens_in: z.number().int(),
  tokens_out: z.number().int(),
  run_secs: z.number().int(),
  cost_usd: nullable(z.number()),
  heaviest: z.array(UsageRun),
});
// Open Dot's requests in the period, summed; null when it made none. `cost_usd` is null when no
// request reported a cost.
export const OpenDotUsage = z.strictObject({
  requests: z.number().int(),
  tokens_in: z.number().int(),
  tokens_out: z.number().int(),
  cost_usd: nullable(z.number()),
});
export const UsageSummary = z.strictObject({
  period: UsagePeriod,
  since: z.string(),
  rows: z.array(UsageRow),
  open_dot: nullable(OpenDotUsage).optional(),
});
// All Claude use from Claude Code's own transcripts (usage tab spec section 7). Tokens on the
// page are input + cache creation + output; cache reads are shown on their own.
export const ClaudeTotals = z.strictObject({
  messages: z.number().int(),
  sessions: z.number().int(),
  input_tokens: z.number().int(),
  cache_creation_tokens: z.number().int(),
  cache_read_tokens: z.number().int(),
  output_tokens: z.number().int(),
});
// cwd is null for the one row that holds all Dots' messages.
export const ClaudeProject = z.strictObject({
  cwd: nullable(z.string()),
  name: z.string(),
  totals: ClaudeTotals,
});
export const ClaudeBlock = z.strictObject({
  started_at: z.string(),
  resets_at: z.string(),
  messages: z.number().int(),
  tokens: z.number().int(),
});
export const ClaudeUsage = z.strictObject({
  period: UsagePeriod,
  since: z.string(),
  folder: nullable(z.string()),
  available: z.boolean(),
  scanned_at: nullable(z.string()),
  own: ClaudeTotals,
  dots: ClaudeTotals,
  projects: z.array(ClaudeProject),
  block: nullable(ClaudeBlock),
});
export const ClaudeScan = z.strictObject({
  scanned_at: nullable(z.string()),
  files: z.number().int(),
  bytes: z.number().int(),
  more: z.boolean(),
});
// Why a run is held: Claude usage, or a role that no longer lets this PC run the dot.
export const HoldReason = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("usage") }),
  z.strictObject({ kind: z.literal("role"), account: z.string(), text: z.string() }),
  // A spending cap is reached: the dot's own, or the one for all dots.
  z.strictObject({
    kind: z.literal("spend_cap"),
    text: z.string(),
    scope: z.enum(["dot", "all"]),
  }),
]);

// Spending caps (spend caps design). Cost is the estimated API cost the engine reported;
// tokens are in + out.
export const Spend = z.strictObject({
  cost_usd: z.number(),
  tokens: z.number().int(),
});
export const GlobalCaps = z.strictObject({
  daily_usd: nullable(z.number()),
  daily_tokens: nullable(z.number().int()),
  monthly_usd: nullable(z.number()),
});
export const DotSpend = z.strictObject({
  dot_id: z.string(),
  dot_name: z.string(),
  today: Spend,
  caps: DotCaps,
  // What counts toward this dot's caps today when that is more than its own runs: with the
  // dots it made and those below them, deleted ones included (dots-make-dots design section
  // 6); null for a dot that shares nothing.
  shared_today: nullable(Spend),
});
// Today's spend (local midnight to local midnight) and this month's, against the caps.
export const SpendToday = z.strictObject({
  day_start: z.string(),
  day_end: z.string(),
  month_start: z.string(),
  today: Spend,
  month: Spend,
  caps: GlobalCaps,
  dots: z.array(DotSpend),
});
export type Spend = z.infer<typeof Spend>;
export type GlobalCaps = z.infer<typeof GlobalCaps>;
export type DotSpend = z.infer<typeof DotSpend>;
export type SpendToday = z.infer<typeof SpendToday>;
// A run held for Claude usage or a role; starts_after is null while held runs start one at a
// time, and for a role hold.
export const HeldRun = z.strictObject({
  run_id: z.string(),
  dot_id: z.string(),
  dot_name: z.string(),
  trigger: TriggerKind,
  queued_at: z.string(),
  starts_after: nullable(z.string()),
  reason: HoldReason,
});

// What a run event's `data` holds: the engine event, tagged by `kind`. `RunEventRecord.data`
// stays `unknown` so that an event kind from a newer core cannot break a whole event list;
// the transcript parses each event with this schema and shows what it cannot parse as raw.
export const RunEventData = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("session_started"), session_id: z.string() }),
  z.strictObject({ kind: z.literal("assistant_text"), text: z.string() }),
  z.strictObject({
    kind: z.literal("tool_call"),
    id: z.string(),
    tool: z.string(),
    input: z.unknown(),
    // The helper's call (the claude CLI's Task or Agent tool) that made this call; absent for
    // the dot's own calls and from events stored before it existed.
    parent: z.string().optional(),
  }),
  z.strictObject({
    kind: z.literal("tool_result"),
    id: z.string(),
    output: z.string(),
    is_error: z.boolean(),
  }),
  z.strictObject({
    kind: z.literal("usage"),
    tokens_in: z.number().int(),
    tokens_out: z.number().int(),
    // The part of tokens_in read from the prompt cache; absent from older events.
    cache_read: z.number().int().optional(),
    // Absent from the events of runs that ended before Dots kept a cost.
    cost_usd: nullable(z.number()).optional(),
  }),
  // The claude CLI's limit reading; not shown in the transcript.
  z.strictObject({
    kind: z.literal("limits"),
    status: z.string(),
    windows: z.array(LimitReading),
    resets_at: nullable(z.string()).optional(),
  }),
  z.strictObject({ kind: z.literal("raw"), line: z.string() }),
  z.strictObject({ kind: z.literal("message"), message: z.unknown() }),
  z.strictObject({ kind: z.literal("finished"), summary: z.string() }),
  z.strictObject({ kind: z.literal("failed"), error: z.string() }),
  // Something about the run that is not the model's doing: an item left out, a server problem.
  z.strictObject({ kind: z.literal("notice"), text: z.string() }),
  // The context fill; written to the run, never stored as an event.
  z.strictObject({
    kind: z.literal("context"),
    fill: nullable(z.number().int()).optional(),
    window: nullable(z.number().int()).optional(),
  }),
  // The session was compacted: by the CLI itself ("auto") or by Dots' /compact ("manual").
  z.strictObject({
    kind: z.literal("compacted"),
    trigger: z.string(),
    before: z.number().int(),
    after: z.number().int(),
  }),
  // The result check's record, with what the checker used; not shown in the transcript.
  z.strictObject({
    kind: z.literal("result_check"),
    model: z.string(),
    verdict: nullable(Verdict),
    skipped: nullable(z.string()),
    tokens_in: z.number().int(),
    tokens_out: z.number().int(),
    cache_read: z.number().int(),
    cost_usd: nullable(z.number()),
  }),
  // The capture step's record, with what its model used; not shown in the transcript.
  z.strictObject({
    kind: z.literal("memory_capture"),
    model: nullable(z.string()),
    episodic: z.boolean(),
    saved: z.number().int(),
    skipped: nullable(z.string()),
    tokens_in: z.number().int(),
    tokens_out: z.number().int(),
    cache_read: z.number().int(),
    cost_usd: nullable(z.number()),
  }),
]);

const approvalShape = {
  id: z.string(),
  run_id: z.string(),
  tool: z.string(),
  input: z.unknown(),
  input_hash: z.string(),
  status: ApprovalStatus,
  note: nullable(z.string()),
  parked: z.boolean(),
  resolved: z.boolean(),
  created_at: z.string(),
  decided_at: nullable(z.string()),
  self_apply: z.boolean(),
  apply_state: nullable(ApplyState),
  applied_at: nullable(z.string()),
  // For an MCP call: the server's accepted fingerprint when it asked.
  mcp_fingerprint: nullable(z.string()),
  // Where it was decided when not in the app: "phone: <name>".
  decided_via: nullable(z.string()),
};
export const Approval = z.strictObject(approvalShape);

// What the send-and-delete guard finds in an approval's call: whether it sends, deletes, or
// runs something Dots cannot read; what it does, to follow "<dot> wants to"; and whether the
// dot's "Always ask before sending or deleting" is on, so that it always asks.
export const GuardKind = z.enum(["send", "delete", "unclear"]);
export const ApprovalGuard = z.strictObject({
  kind: GuardKind,
  summary: z.string(),
  always_asks: z.boolean(),
});

// An allow rule the core offers to save with an approval: the rule's pattern, and what it
// covers in words.
export const RuleCandidate = z.strictObject({ pattern: z.string(), label: z.string() });

export const MessageKind = z.enum(["note", "question"]);
export const FollowUpStatus = z.enum(["pending", "fired", "cancelled", "skipped"]);
// A dot's note or question (check-ins spec section 7). Times are RFC 3339 UTC.
export const Message = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  dot_name: z.string(),
  // Null for a note of Dots' own (a skipped follow-up).
  run_id: nullable(z.string()),
  kind: MessageKind,
  text: z.string(),
  choices: nullable(z.array(z.string())),
  created_at: z.string(),
  read_at: nullable(z.string()),
  answered_at: nullable(z.string()),
  // The run the answer started.
  answer_run_id: nullable(z.string()),
  dismissed_at: nullable(z.string()),
});
// A run a dot scheduled for itself (check-ins spec section 6). Times are RFC 3339 UTC.
export const FollowUp = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  from_run_id: z.string(),
  due_at: z.string(),
  note: z.string(),
  status: FollowUpStatus,
  fired_run_id: nullable(z.string()),
  attempts: z.number().int(),
  retry_at: nullable(z.string()),
  created_at: z.string(),
});

// One of the person's goals (Intents), in the account (`org_id`, null for Personal) and
// workspace it was added in. `due_date` is a calendar date, YYYY-MM-DD; times are RFC 3339 UTC.
export const Intent = z.strictObject({
  id: z.string(),
  org_id: nullable(z.string()),
  workspace_id: z.string(),
  text: z.string(),
  due_date: nullable(z.string()),
  // Shown under Now, whatever its date.
  urgent: z.boolean(),
  // The dot it is handed to; null when it has none, or that dot was deleted.
  dot_id: nullable(z.string()),
  created_at: z.string(),
  // When it was marked done; null while it is open.
  done_at: nullable(z.string()),
});
// The goals of one workspace, and why this PC may not change them (null when it may).
export const IntentsView = z.strictObject({
  intents: z.array(Intent),
  refusal: nullable(z.string()),
});
// What the person writes for a goal, on create and on every change (a change replaces all four).
export const IntentFields = z.strictObject({
  text: z.string(),
  due_date: nullable(z.string()),
  urgent: z.boolean(),
  dot_id: nullable(z.string()),
});

// Search (search spec section 3): what a hit is, which says where it opens.
export const SearchKind = z.enum(["chat", "reply", "note", "memory", "intent", "topic", "file"]);
// What the search box asks: the text as typed, only hits of `kinds` (empty is every kind), of
// one dot, and at most `limit`.
export const SearchQuery = z.strictObject({
  text: z.string(),
  kinds: z.array(SearchKind),
  dot_id: nullable(z.string()),
  limit: nullable(z.number()),
});
// Where a hit opens: a chat topic on the home, a run's own page, a dot's conversation (a note of
// Dots' own), a memory in its dot's Memory tab, or a goal on the Intents screen.
export const SearchTarget = z.discriminatedUnion("type", [
  z.strictObject({
    type: z.literal("topic"),
    dot_id: z.string(),
    root_run_id: z.string(),
    run_id: nullable(z.string()),
  }),
  z.strictObject({ type: z.literal("run"), run_id: z.string() }),
  z.strictObject({ type: z.literal("dot"), dot_id: z.string() }),
  z.strictObject({ type: z.literal("memory"), dot_id: z.string(), memory_id: z.string() }),
  z.strictObject({ type: z.literal("intent"), intent_id: z.string() }),
]);
// One hit. `snippet` is plain text with each matched word between U+E000 and U+E001.
export const SearchHit = z.strictObject({
  kind: SearchKind,
  dot_id: nullable(z.string()),
  dot_name: nullable(z.string()),
  target: SearchTarget,
  at: z.string(),
  snippet: z.string(),
});

// Who wrote a memory: a run of a sol, the person, or the capture step after a run.
export const MemorySource = z.enum(["dot", "person", "capture"]);
// What kind of thing a memory is (memory spec section 2): core is small and in every prompt,
// episodic is what a run did, semantic is a fact or a decision, procedural is a how-to.
export const MemoryKind = z.enum(["core", "episodic", "semantic", "procedural"]);
// Whose a memory is: one sol's, or a project's, shared by every sol that works there.
export const MemoryScope = z.enum(["sol", "project"]);
// One thing a dot or a project remembers across runs (dot memory spec section 2, memory spec
// sections 2 and 3). Times are RFC 3339 UTC.
export const Memory = z.strictObject({
  id: z.string(),
  // Empty for a project's memory.
  dot_id: z.string(),
  text: z.string(),
  pinned: z.boolean(),
  // Who wrote it: a run of the dot, the person in the Memory tab, or the capture step.
  source: MemorySource,
  // The run that saved it; null for the person's own.
  run_id: nullable(z.string()),
  created_at: z.string(),
  updated_at: z.string(),
  kind: MemoryKind,
  scope: MemoryScope,
  // The project's files the memory is about, relative to the project's folder.
  files: z.array(z.string()),
});
// A project's memory (memory spec section 4): the project's folder, the folder of its memory
// files, the memories read from them, and how many files could not be read as a memory.
export const ProjectMemories = z.strictObject({
  root: z.string(),
  dir: z.string(),
  memories: z.array(Memory),
  skipped: z.number().int(),
});

// Watchers (watchers spec sections 3 and 4): what starts a dot when a folder, a Gmail label or a
// GitHub repository changes.
export const WatcherKind = z.enum(["folder", "email", "github"]);
// Why Dots paused a watcher; the person's own pause is `enabled`.
export const PausedReason = z.enum(["flood", "error"]);
export const FolderEvent = z.enum(["created", "changed", "deleted"]);
export const GithubEvent = z.enum(["issue", "pull_request", "comment", "push", "ci"]);
export const FolderConfig = z.strictObject({
  kind: z.literal("folder"),
  path: z.string(),
  // A file-name pattern such as *.pdf; empty matches every file.
  pattern: z.string(),
  events: z.array(FolderEvent),
  recursive: z.boolean(),
});
export const EmailConfig = z.strictObject({
  kind: z.literal("email"),
  address: z.string(),
  // The vault entry that holds the app password.
  secret: z.string(),
  label: z.string(),
  from: nullable(z.string()),
  subject: nullable(z.string()),
  has_attachment: nullable(z.boolean()),
});
export const GithubConfig = z.strictObject({
  kind: z.literal("github"),
  repos: z.array(z.string()),
  events: z.array(GithubEvent),
  // The vault entry that holds the token.
  secret: z.string(),
  label: nullable(z.string()),
  authors: z.array(z.string()),
  skip_bots: z.boolean(),
  branches: z.array(z.string()),
});
export const WatcherConfig = z.discriminatedUnion("kind", [FolderConfig, EmailConfig, GithubConfig]);
export const WatchDay = z.enum(["mon", "tue", "wed", "thu", "fri", "sat", "sun"]);
// The days and the times of day a watcher starts its dot; "HH:MM" local time, an end before the
// start runs past midnight.
export const WatchHours = z.strictObject({
  days: z.array(WatchDay),
  start: z.string(),
  end: z.string(),
});
export const Watcher = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  name: z.string(),
  config: WatcherConfig,
  enabled: z.boolean(),
  paused_reason: nullable(PausedReason),
  last_error: nullable(z.string()),
  last_event_at: nullable(z.string()),
  created_at: z.string(),
  updated_at: z.string(),
  hours: nullable(WatchHours),
  // Events held outside the hours, waiting for the next opening.
  held_count: z.number(),
  // The next opening, RFC 3339 with offset; null when there are no hours or it is open now.
  next_opening: nullable(z.string()),
});
// A watcher Dots paused, as the Inbox lists it.
export const PausedWatcher = z.strictObject({
  watcher_id: z.string(),
  dot_id: z.string(),
  dot_name: z.string(),
  kind: WatcherKind,
  name: z.string(),
  reason: PausedReason,
  error: nullable(z.string()),
  at: z.string(),
});

// A slot that came due while the dot was busy with its previous run, and was skipped (UTC).
export const ScheduleSkip = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  slot_at: z.string(),
  reason: z.string(),
  run_id: nullable(z.string()),
  created_at: z.string(),
});

// What a topic has beyond its runs: a name the person gave it and when it was archived. A topic
// without a row is active and untitled (topic tools spec section 4.2).
export const TopicInfo = z.strictObject({
  root_run_id: z.string(),
  dot_id: z.string(),
  title: nullable(z.string()),
  archived_at: nullable(z.string()),
});
export type TopicInfo = z.infer<typeof TopicInfo>;

// Send later (send later spec section 4.1): a chat message the person wrote for Dots to send
// at `due_at` (RFC 3339 UTC) to the topic `root_run_id` (null: a new topic). Pending while
// scheduled, sending or failed; `waiting` says why a due one has not gone yet.
export const ScheduledStatus = z.enum(["scheduled", "sending", "sent", "failed", "cancelled"]);
export const ScheduledWait = z.enum(["busy", "approval", "usage_limit"]);
// Attachments in chat (attachments spec sections 4 and 5): a file in the chat box, staged in
// Dots' data folder; a file a message carries (`payload.attachments`); and a row of the Files
// panel.
export const StagedAttachment = z.strictObject({
  id: z.string(),
  name: z.string(),
  size: z.number().int(),
});
export type StagedAttachment = z.infer<typeof StagedAttachment>;
export const MessageAttachment = z.object({
  id: z.string(),
  name: z.string(),
  size: z.number().int(),
});
export type MessageAttachment = z.infer<typeof MessageAttachment>;
export const FileSource = z.enum(["attached", "written"]);
export type FileSource = z.infer<typeof FileSource>;
export const ConversationFile = z.strictObject({
  path: z.string(),
  name: z.string(),
  source: FileSource,
  run_id: z.string(),
  at: z.string(),
  exists: z.boolean(),
  can_open: z.boolean(),
});
export type ConversationFile = z.infer<typeof ConversationFile>;

export const ScheduledMessage = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  root_run_id: nullable(z.string()),
  text: z.string(),
  due_at: z.string(),
  status: ScheduledStatus,
  waiting: nullable(ScheduledWait),
  error: nullable(z.string()),
  run_id: nullable(z.string()),
  sent_at: nullable(z.string()),
  created_at: z.string(),
  updated_at: z.string(),
  // The files it waits with (attachments spec section 4.6).
  attachments: z.array(StagedAttachment),
});

// Snooze and Done on the Inbox (snooze and done spec section 4.1): an item's kind and its id
// as it is now, so a mark never hides a later item with the same subject.
export const InboxKind = z.enum([
  "message",
  "approval",
  "review",
  "not_delivered",
  "attention",
  "watcher",
  "held",
  "tools",
  "instructions",
  "app_review",
  "team_scope",
  "make_request",
]);
export const InboxKey = z.strictObject({ kind: InboxKind, id: z.string() });
// A mark on an Inbox item, in exactly one state (RFC 3339 UTC times). `dot_id` is null for
// tools that changed.
export const InboxMark = z.strictObject({
  kind: InboxKind,
  id: z.string(),
  title: z.string(),
  dot_id: nullable(z.string()),
  snoozed_until: nullable(z.string()),
  done_at: nullable(z.string()),
  back_at: nullable(z.string()),
});

// A project's code graph (project graph spec section 10).
export const GraphState = z.enum(["none", "building", "ready", "failed"]);
export const GraphStatus = z.strictObject({
  key: z.string(),
  root: z.string(),
  state: GraphState,
  built_at: nullable(z.string()),
  files: z.number().int(),
  nodes: z.number().int(),
  edges: z.number().int(),
  skipped: z.number().int(),
  duration_ms: z.number().int(),
  // While building: 0 to 100.
  progress: nullable(z.number().int()),
  error: nullable(z.string()),
  // Files the parser failed on (counted in skipped too).
  parse_errors: z.number().int(),
  // The last build stopped at the file cap or its time budget.
  truncated: z.boolean(),
  // A folder outside git is built only when asked.
  git: z.boolean(),
});
// A node as the Graph screen draws it; `kind` is file, dir, type, function, method, heading,
// package, or community in a collapsed view.
export const ViewNode = z.strictObject({
  id: z.string(),
  label: z.string(),
  kind: z.string(),
  community: z.number().int(),
  file: nullable(z.string()),
  line: z.number().int(),
  weight: z.number().int(),
});
export const ViewEdge = z.strictObject({
  source: z.string(),
  target: z.string(),
  kind: z.string(),
  weight: z.number().int(),
});
export const GraphCommunity = z.strictObject({
  id: z.number().int(),
  name: z.string(),
  nodes: z.number().int(),
  files: z.number().int(),
});
export const GraphView = z.strictObject({
  status: GraphStatus,
  // One node per community (over 2,000 nodes).
  collapsed: z.boolean(),
  community: nullable(z.number().int()),
  nodes: z.array(ViewNode),
  edges: z.array(ViewEdge),
  communities: z.array(GraphCommunity),
});
export const NeighbourGroup = z.strictObject({
  label: z.string(),
  nodes: z.array(ViewNode),
  more: z.number().int(),
});
export const NodeDetail = z.strictObject({
  node: ViewNode,
  signature: z.string(),
  community_name: z.string(),
  groups: z.array(NeighbourGroup),
});
export type GraphState = z.infer<typeof GraphState>;
export type GraphStatus = z.infer<typeof GraphStatus>;
export type ViewNode = z.infer<typeof ViewNode>;
export type ViewEdge = z.infer<typeof ViewEdge>;
export type GraphCommunity = z.infer<typeof GraphCommunity>;
export type GraphView = z.infer<typeof GraphView>;
export type NodeDetail = z.infer<typeof NodeDetail>;

export const RuntimeEvent = z.discriminatedUnion("type", [
  z.strictObject({ type: z.literal("run_updated"), run: Run }),
  z.strictObject({ type: z.literal("run_event"), event: RunEventRecord }),
  // A running run went quiet, or spoke again (quiet_since null); a `run_updated` comes with it.
  z.strictObject({
    type: z.literal("run_quiet"),
    run_id: z.string(),
    dot_id: z.string(),
    quiet_since: nullable(z.string()),
    quiet_limit_secs: nullable(z.number().int()),
  }),
  z.strictObject({ type: z.literal("approval_requested"), approval: Approval }),
  z.strictObject({ type: z.literal("approval_decided"), approval: Approval }),
  z.strictObject({ type: z.literal("approval_updated"), approval: Approval }),
  // The dot's schedule row was made, changed or deleted.
  z.strictObject({ type: z.literal("schedule_updated"), dot_id: z.string() }),
  // A slot was skipped because the dot was busy (sent with a `schedule_updated`).
  z.strictObject({ type: z.literal("schedule_skipped"), dot_id: z.string(), skip: ScheduleSkip }),
  // A topic of the dot was named, archived or unarchived, or runs moved between its topics.
  z.strictObject({ type: z.literal("topics_changed"), dot_id: z.string() }),
  // A Library item was added, changed, removed or checked (an MCP server's catalog included).
  z.strictObject({ type: z.literal("library_updated"), item_id: z.string() }),
  // The dot's schedule needs attention now (sent once, with a `schedule_updated`).
  z.strictObject({
    type: z.literal("schedule_attention"),
    dot_id: z.string(),
    run_id: z.string(),
    error: nullable(z.string()),
  }),
  // A dot posted a note or asked a question.
  z.strictObject({ type: z.literal("message_posted"), message: Message }),
  // A message was read, answered or dismissed.
  z.strictObject({ type: z.literal("message_updated"), message: Message }),
  // A follow-up of the dot was scheduled, fired, cancelled or skipped.
  z.strictObject({ type: z.literal("follow_ups_updated"), dot_id: z.string() }),
  // The person looked at the dot's conversation, or the core marked the viewed dot seen.
  z.strictObject({ type: z.literal("dot_seen"), dot_id: z.string() }),
  // A memory of the dot was saved, changed or deleted, by a run or by the person.
  z.strictObject({ type: z.literal("memories_updated"), dot_id: z.string() }),
  // A memory of the project in the folder `root` was saved, changed or deleted through Sage.
  z.strictObject({ type: z.literal("project_memories_updated"), root: z.string() }),
  // A call changed the app's data: its screen reads again.
  z.strictObject({ type: z.literal("app_data_changed"), app: z.string() }),
  // A dot proposed an app, or the person decided a proposal: the review card reads it again.
  z.strictObject({ type: z.literal("app_proposal_changed"), id: z.string(), dot_id: z.string() }),
  // A dot proposed instructions, or a proposal was decided or replaced: the card reads it again.
  z.strictObject({
    type: z.literal("instruction_proposal_changed"),
    id: z.string(),
    dot_id: z.string(),
  }),
  // The log of what the maker `dot_id` did in one chat topic changed: it made a dot.
  z.strictObject({
    type: z.literal("making_updated"),
    dot_id: z.string(),
    root_run_id: z.string(),
  }),
  // The maker `dot_id` asked for a dot, or a change to one it made, that needs the person's
  // answer: a request waits. The app notifies, as for an approval.
  z.strictObject({
    type: z.literal("make_requested"),
    request_id: z.string(),
    dot_id: z.string(),
    root_run_id: z.string(),
    title: z.string(),
    name: z.string(),
    purpose: z.string(),
  }),
  // A run of the maker `dot_id` made a dot. `typed`: the person typed the message that
  // started the run, so nothing notifies.
  z.strictObject({
    type: z.literal("dot_made"),
    dot_id: z.string(),
    root_run_id: z.string(),
    maker_name: z.string(),
    made_dot_id: z.string(),
    name: z.string(),
    purpose: z.string(),
    typed: z.boolean(),
  }),
  // A watcher of the dot was added, changed, paused, resumed, deleted or had an event.
  z.strictObject({
    type: z.literal("watcher_updated"),
    dot_id: z.string(),
    watcher_id: z.string(),
  }),
  // Dots paused a watcher; the app notifies on it.
  z.strictObject({
    type: z.literal("watcher_paused"),
    dot_id: z.string(),
    watcher_id: z.string(),
    name: z.string(),
    reason: PausedReason,
    error: nullable(z.string()),
  }),
  // An org was joined, updated, fetched (by Refresh, its timer or the start-up fetch) or
  // removed: its status, policy or values may have changed.
  z.strictObject({ type: z.literal("org_updated"), org_id: z.string() }),
  // An Inbox item was snoozed, unsnoozed, marked done or undone, came back, or its mark went.
  z.strictObject({ type: z.literal("inbox_updated") }),
  // Snoozed items came back in one wake pass (the app notifies); an `inbox_updated` goes with it.
  z.strictObject({ type: z.literal("snooze_ended"), items: z.array(InboxMark) }),
  // A goal of the workspace was added, changed, done or undone, or deleted, or a deleted dot
  // left it unlinked: the Intents screen reads it again.
  z.strictObject({
    type: z.literal("intents_updated"),
    org_id: nullable(z.string()),
    workspace_id: z.string(),
  }),
  // A project's graph started building, made progress, or finished or failed.
  z.strictObject({ type: z.literal("graph_updated"), status: GraphStatus }),
  // A scheduled message was scheduled, edited, cancelled, sent or failed, or its waiting reason
  // changed (the app notifies on a failure).
  z.strictObject({ type: z.literal("scheduled_message_updated"), message: ScheduledMessage }),
  // A new limit reading, or a hold that started, ended or changed what it holds; `change` is
  // set when a hold started or ended (the app notifies).
  z.strictObject({
    type: z.literal("limits_updated"),
    limits: LimitsState,
    change: nullable(HoldChange),
  }),
  // A team, its members or its projects were made, changed or deleted.
  z.strictObject({ type: z.literal("team_updated"), team_id: z.string() }),
  // A workflow of the team was made, changed or deleted, or its team's members changed.
  z.strictObject({
    type: z.literal("workflow_updated"),
    team_id: z.string(),
    workflow_id: z.string(),
  }),
  // A workflow run started, moved to another step, waited or ended. Lazy: the run's schema is
  // declared with the teams, below.
  z.strictObject({ type: z.literal("workflow_run_updated"), run: z.lazy(() => WorkflowRun) }),
]);

export const ClaudeStatus = z.strictObject({
  program: nullable(z.string()),
  version: nullable(z.string()),
  tested_version: z.string(),
  mismatch: z.boolean(),
});
export const Status = z.strictObject({
  port: z.number().int(),
  server_error: nullable(z.string()),
  claude: ClaudeStatus,
  schedules_paused: z.boolean(),
  restart_required: z.boolean(),
  data_dir: z.string(),
});

/// One model in a picker (model switcher spec section 2.1): the id a dot stores, the name shown
/// and what it is for ("" for a model a local endpoint lists).
export const ModelOption = z.strictObject({
  id: z.string(),
  label: z.string(),
  hint: z.string(),
});
export type ModelOption = z.infer<typeof ModelOption>;

// Which runs Open Sage tells of aloud when they end: none, those the person started, or all.
// A run handed over by voice is told of whatever this says.
export const DoneNotices = z.enum(["off", "mine", "all"]);
export type DoneNotices = z.infer<typeof DoneNotices>;
export const Settings = z.strictObject({
  port: z.number().int(),
  max_concurrent_runs: z.number().int(),
  claude_path: nullable(z.string()),
  tested_claude_version: z.string(),
  local_endpoints: z.array(z.string()),
  autostart: z.boolean(),
  // Keep this PC from sleeping on its own while a workflow needs Sage.
  keep_awake: z.boolean(),
  schedules_paused: z.boolean(),
  global_instructions: z.string(),
  // A dot's note notifies; a question always does.
  notify_on_notes: z.boolean(),
  // The Edge program dots browse with; null uses the installed one.
  edge_path: nullable(z.string()),
  // Background Claude runs wait at these shares of the 5-hour and weekly windows (percent).
  hold_enabled: z.boolean(),
  hold_share_five_hour: z.number().int(),
  hold_share_weekly: z.number().int(),
  // Dots installs a downloaded update by itself when idle (updates UI spec section 4.2).
  auto_install_updates: z.boolean(),
  // The vault entry holding the GitHub token Dots publishes with; null when it does not.
  publish_token: nullable(z.string()),
  // Seconds a run may stay quiet before it is stopped (60 to 86400); a dot may override it.
  quiet_limit_secs: z.number().int(),
  // A topic idle for this many days is archived; 0 never (topic tools spec section 3.3).
  auto_archive_days: z.number().int(),
  // The model a new Claude dot starts with (model switcher spec section 2.2).
  default_model: z.string(),
  // "Answer from my phone": a listener on the PC's private network addresses serves the Inbox
  // to paired phones. Off by default; applies at once.
  phone_enabled: z.boolean(),
  phone_port: z.number().int(),
  // Caps for all dots together (spend caps design); null is no cap.
  spend_daily_usd: nullable(z.number()),
  spend_daily_tokens: nullable(z.number().int()),
  spend_monthly_usd: nullable(z.number()),
  // The model of each size Auto picks from (auto model spec section 3).
  auto_models: z.strictObject({
    small: z.string(),
    standard: z.string(),
    large: z.string(),
  }),
  // Every Claude run's final answer gets a quick automatic check (result check spec).
  check_results: z.boolean(),
  // The Claude model the result check uses.
  checker_model: z.string(),
  // After a run that did some work, Sage saves what it learned as memories (memory spec
  // section 8).
  memory_capture: z.boolean(),
  // The Claude model Open Dot, the voice assistant, thinks with.
  open_dot_model: z.string(),
  // Open Dot listens and speaks; off by default, and with it off nothing voice-related runs.
  voice_enabled: z.boolean(),
  // Which of the ten voices speaks (0 to 9) and how fast (0.8 to 1.4).
  voice_id: z.number().int(),
  voice_speed: z.number(),
  // The global shortcut that opens Open Dot (Tauri accelerator form); "" is none.
  voice_hotkey: z.string(),
  voice_wake_phrase: z.boolean(),
  voice_interrupt_by_talking: z.boolean(),
  voice_tone: z.boolean(),
  open_dot_commands: z.boolean(),
  // Device ids; null is the system's default.
  voice_mic: nullable(z.string()),
  voice_speaker: nullable(z.string()),
  // Notices are said aloud while Open Dot is idle.
  voice_notices: z.boolean(),
  // The notice of an approval is its question, and the answer is listened for.
  voice_ask_approvals: z.boolean(),
  voice_done_notices: DoneNotices,
  // When sessions are compacted or started fresh, unless a dot has its own rules.
  context_rules: ContextRules,
});
export const SettingsSaved = z.strictObject({
  settings: Settings,
  restart_required: z.boolean(),
});
// Where Microsoft Edge and Node.js (npx) were found (browser spec section 7).
export const BrowserStatus = z.strictObject({
  edge: nullable(z.string()),
  npx: nullable(z.string()),
});

// The company's Claude Code managed settings (managed policy). `path` is null when the machine
// has none; `error` is set when a file could not be read.
export const ManagedPolicy = z.strictObject({
  path: nullable(z.string()),
  blocks_skipping_asks: z.boolean(),
  forced_ask: z.array(z.string()),
  forced_deny: z.array(z.string()),
  managed_rules_only: z.boolean(),
  error: nullable(z.string()),
});
export const ConflictKind = z.enum(["deny"]);
// One thing the dot's policy would allow that a company deny rule refuses.
export const ManagedConflict = z.strictObject({
  kind: ConflictKind,
  rule: z.string(),
  dot_rule: z.string(),
});
export const ManagedCheck = z.strictObject({
  managed: ManagedPolicy,
  conflicts: z.array(ManagedConflict),
});

// Where a dot's schedule stands (Scheduler v2 spec §8). Times are RFC 3339 local.
// `next_fire` is null when nothing more fires (disabled, not active, nothing left);
// `retry_at` and `retry_attempt` are set only while a retry waits.
export const ScheduleView = z.strictObject({
  status: ScheduleStatus,
  fired_count: z.number().int(),
  next_fire: nullable(z.string()),
  retry_at: nullable(z.string()),
  retry_attempt: nullable(z.number().int()),
  attention: nullable(z.strictObject({ run_id: z.string(), error: nullable(z.string()) })),
  // The last slot skipped because the dot was busy (UTC), and the skips since its last run.
  last_skipped_at: nullable(z.string()),
  skipped_since_run: z.number().int(),
});

export const DotOverview = z.strictObject({
  dot: Dot,
  active_run: nullable(Run),
  last_run: nullable(Run),
  // Null without a schedule.
  schedule_state: nullable(ScheduleView),
  // Its open questions and pending approvals.
  needs_you: z.number().int(),
  // `needs_you`, plus its runs that ended and its notes posted since it was last seen.
  unread: z.number().int(),
  // How many dots it made that exist now: the "2" of "can make sols · 2 of 10".
  made_dots: z.number().int(),
});

export const PendingApproval = z.strictObject({
  ...approvalShape,
  dot_id: z.string(),
  dot_name: z.string(),
});
export const ReviewRun = z.strictObject({
  ...runShape,
  dot_name: z.string(),
  worktree_exists: z.boolean(),
});
// A chat message that did not reach its dot, not retried or discarded yet.
export const UndeliveredMessage = z.strictObject({
  ...runShape,
  dot_name: z.string(),
});
// A schedule whose occurrence failed in the end ("Needs attention").
export const NeedsAttention = z.strictObject({
  dot_id: z.string(),
  dot_name: z.string(),
  run_id: z.string(),
  error: nullable(z.string()),
  failed_at: z.string(),
});
export const DotRef = z.strictObject({ id: z.string(), name: z.string() });
// An MCP server whose tool list waits for review in a scope; its tools ask there until it is
// accepted. A server can be listed once per scope.
export const ToolsChanged = z.strictObject({
  server_id: z.string(),
  name: z.string(),
  // `personal` or an org id: accepting accepts that scope's list.
  scope: z.string(),
  // The dots of that scope that use it.
  dots: z.array(DotRef),
});
// Instructions a dot proposed for itself, and what the person decided (conversational chat
// spec section 4). `base` is the dot's instructions when it proposed.
export const InstructionStatus = z.enum(["pending", "approved", "rejected", "replaced"]);
export const InstructionProposal = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  run_id: z.string(),
  root_run_id: z.string(),
  base: z.string(),
  instructions: z.string(),
  reason: z.string(),
  status: InstructionStatus,
  answer_run_id: nullable(z.string()),
  created_at: z.string(),
  decided_at: nullable(z.string()),
});
export const PendingInstructions = z.strictObject({
  proposal: InstructionProposal,
  dot_name: z.string(),
});

export const Inbox = z.strictObject({
  approvals: z.array(PendingApproval),
  review_runs: z.array(ReviewRun),
  // Newest failure first.
  attention: z.array(NeedsAttention),
  // Personal's first, then each joined org's; by server name within a scope.
  tools_changed: z.array(ToolsChanged),
  // Watchers Dots paused, newest first.
  watchers: z.array(PausedWatcher),
  // Background runs held for Claude usage, oldest first.
  held: z.array(HeldRun),
  // Instructions dots proposed that wait for the person, newest first.
  instructions: z.array(PendingInstructions),
  // Apps dots sent for review that wait for the person, newest first. Lazy: the proposal's
  // schema is declared with the apps, below.
  app_reviews: z.array(z.lazy(() => PendingAppReview)),
  // Teams with a member dot outside the team's account or workspace.
  team_scope: z.array(z.lazy(() => TeamScopeIssue)),
  // Chat messages that did not reach their dot, newest first; not in `review_runs`.
  not_delivered: z.array(UndeliveredMessage).default([]),
  // Marks of items back from snooze, newest first. The items stay in their sections.
  back: z.array(InboxMark).default([]),
  // Marks of snoozed items, soonest back first. The items are left out of their sections.
  snoozed: z.array(InboxMark).default([]),
  // Marks of items done in the last 7 days, newest first. Left out of their sections too.
  done: z.array(InboxMark).default([]),
  // The waiting messages that are hidden (snoozed, or done however long ago): the questions
  // and notes come with the messages, so the Inbox leaves these out.
  hidden_messages: z.array(z.string()).default([]),
  // Workflow runs that wait for the person (a check, the budget, the send-back cap or a failed
  // step), newest first.
  workflows: z.array(z.lazy(() => WaitingWorkflowRun)),
  // Requests of makers that wait for the person, newest first.
  make_requests: z.array(z.lazy(() => PendingMakeRequest)),
});
// What a maker's request asks for: a new dot, a change to a dot it made, or a job for one.
export const RequestKind = z.enum(["make", "change", "job"]);
export type RequestKind = z.infer<typeof RequestKind>;
// Where a request stands: it waits; it was allowed, made without the extras or refused;
// something it names has gone, so only refusing is left; or it was dropped without an answer.
export const RequestStatus = z.enum([
  "waiting",
  "allowed",
  "made_without",
  "refused",
  "gone",
  "discarded",
]);
export type RequestStatus = z.infer<typeof RequestStatus>;
// The person's answer on an ask card.
export const MakeDecision = z.enum(["allow", "without", "refuse"]);
export type MakeDecision = z.infer<typeof MakeDecision>;
// A make request, a request to change a made dot, or a job for a made dot that holds more than
// its maker, that waits for the person, as the Inbox lists it. `dot_id` and `dot_name` are the
// maker's; `name` is the dot's as it is called now; `status` is "waiting" or "gone".
export const PendingMakeRequest = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  dot_name: z.string(),
  root_run_id: z.string(),
  kind: RequestKind,
  name: z.string(),
  purpose: z.string(),
  title: z.string(),
  lines: z.array(z.string()),
  // What the card shows beyond the maker's reach, as a digest: an answer sends it back, as it
  // sends the card's limit line, and is refused when the request would now give something else.
  shown: nullable(z.string()),
  status: RequestStatus,
  created_at: z.string(),
});
export type PendingMakeRequest = z.infer<typeof PendingMakeRequest>;
// A maker's request as stored (dots-make-dots design section 7). `spec` is the dot as asked and
// `without` the same with the extras removed. `extras`, `over` and `ask` are the core's own
// record of what is beyond reach, of the limit and of a change as asked: the card says all of
// it in words (`MakeRequestCard`), so the UI reads none of them. Everything a maker wrote is
// here as it wrote it: `name`, `purpose`, `first_job` and the spec's instructions and model.
export const MakeRequest = z.strictObject({
  id: z.string(),
  maker_dot_id: z.string(),
  run_id: z.string(),
  root_run_id: z.string(),
  kind: RequestKind,
  // The made dot a change or a job is for; null for a new dot.
  dot_id: nullable(z.string()),
  name: z.string(),
  purpose: z.string(),
  spec: DotSpec,
  without: DotSpec,
  extras: z.array(z.unknown()),
  over: nullable(z.unknown()),
  create_folder: nullable(z.string()),
  // The first job given with a new dot; for a request of the kind `job`, the job itself.
  first_job: nullable(z.string()),
  status: RequestStatus,
  gone_reason: nullable(z.string()),
  created_at: z.string(),
  decided_at: nullable(z.string()),
  // The dot an answer made, changed or gave the job to; null once it is deleted.
  made_dot_id: nullable(z.string()),
  ask: nullable(z.unknown()),
});
export type MakeRequest = z.infer<typeof MakeRequest>;
// The ask card (design section 7.2), built by the core on each read against the maker as it
// is then. `limit` and `shown` go back with the answer exactly as they were read: the core
// refuses an answer to a card that no longer says what the request would give.
export const MakeRequestCard = z.strictObject({
  request: MakeRequest,
  maker_name: z.string(),
  // The dot's name now.
  name: z.string(),
  title: z.string(),
  // What is beyond the maker's reach, one per line, then the limit when one is passed. A
  // job's lines end with where the made dot's final message goes.
  lines: z.array(z.string()),
  // For a change: every setting it names, one short line each.
  asked: z.array(z.string()),
  instructions: nullable(z.string()),
  schedule: nullable(z.string()),
  limit: nullable(z.string()),
  shown: nullable(z.string()),
  can_allow: z.boolean(),
  can_without: z.boolean(),
  // Why Allow is off: what this PC's role does not allow, or what has gone.
  blocked: nullable(z.string()),
});
export type MakeRequestCard = z.infer<typeof MakeRequestCard>;
// Where a job stands, and how it ended (design section 8).
export const JobStatus = z.enum(["working", "waiting_answer", "ended"]);
export const JobEnd = z.enum(["succeeded", "failed", "cancelled", "deleted"]);
export type JobEnd = z.infer<typeof JobEnd>;
const makingCardShape = {
  // The log entry the card is built from: the same from read to read.
  id: z.string(),
  maker_dot_id: z.string(),
  maker_name: z.string(),
  // The maker's run that did it: the card shows after that run.
  run_id: z.string(),
  root_run_id: z.string(),
  // The made dot while it exists; null once it is gone, and for an ask for a new dot.
  dot_id: nullable(z.string()),
  dot_name: z.string(),
  created_at: z.string(),
};
const jobCardShape = {
  job_id: z.string(),
  // The job's text, as the maker wrote it.
  message: z.string(),
  // The made dot's run the card opens, and whether it still exists.
  job_run_id: nullable(z.string()),
  run_exists: z.boolean(),
  // Null when the job went with its made dot.
  status: nullable(JobStatus),
  how: nullable(JobEnd),
};
// One card of a maker's chat topic (design section 11), oldest first in `making_cards`.
export const MakingCard = z.discriminatedUnion("kind", [
  z.strictObject({
    ...makingCardShape,
    kind: z.literal("made"),
    purpose: z.string(),
    schedule: nullable(z.string()),
    // What it uses, in one line; null once the dot is gone.
    uses: nullable(z.string()),
  }),
  z.strictObject({
    ...makingCardShape,
    kind: z.literal("asked"),
    request_id: z.string(),
    // The whole ask card as it is now; null when the request is gone.
    card: nullable(MakeRequestCard),
  }),
  z.strictObject({ ...makingCardShape, kind: z.literal("changed"), what: z.array(z.string()) }),
  z.strictObject({ ...makingCardShape, kind: z.literal("deleted") }),
  z.strictObject({ ...makingCardShape, ...jobCardShape, kind: z.literal("job_started") }),
  z.strictObject({ ...makingCardShape, ...jobCardShape, kind: z.literal("job_waiting") }),
  z.strictObject({ ...makingCardShape, ...jobCardShape, kind: z.literal("job_ended") }),
]);
export type MakingCard = z.infer<typeof MakingCard>;
// A member dot that is not in its team's account or workspace, as the Inbox lists it.
export const TeamScopeIssue = z.strictObject({
  team_id: z.string(),
  team_name: z.string(),
  dot_id: z.string(),
  dot_name: z.string(),
  reason: z.string(),
});
export type TeamScopeIssue = z.infer<typeof TeamScopeIssue>;
// What a waiting workflow run waits for: the person's check, more budget, a send-back past the
// cap, or a decision about a failed step (retry or stop).
export const WaitingOn = z.enum(["check", "budget", "send_backs", "step_failed"]);
export type WaitingOn = z.infer<typeof WaitingOn>;
// A workflow run that waits for the person, as the Inbox lists it. The workflow is null once it
// is deleted; the step is null before the first one; the origin dot is the one whose chat
// started the run.
export const WaitingWorkflowRun = z.strictObject({
  id: z.string(),
  team_id: z.string(),
  team_name: z.string(),
  workflow_id: nullable(z.string()),
  workflow_name: nullable(z.string()),
  task: z.string(),
  waiting_on: WaitingOn,
  step_name: nullable(z.string()),
  origin_dot_id: nullable(z.string()),
  test: z.boolean(),
  started_at: z.string(),
});
export type WaitingWorkflowRun = z.infer<typeof WaitingWorkflowRun>;

// Teams and workflows (teams spec sections 3 to 11). Members and steps name dots by id.
export const MemberSpec = z.strictObject({ dot_id: z.string(), role: z.string() });
export type MemberSpec = z.infer<typeof MemberSpec>;
// A team as it is saved. Its account and workspace are fixed once it is made.
export const TeamSpec = z.strictObject({
  name: z.string(),
  description: z.string(),
  members: z.array(MemberSpec),
  org_id: nullable(z.string()),
  workspace_id: z.string(),
});
export type TeamSpec = z.infer<typeof TeamSpec>;
export const TeamMember = z.strictObject({
  dot_id: z.string(),
  dot_name: z.string(),
  role: z.string(),
});
export type TeamMember = z.infer<typeof TeamMember>;
// A team's local git repo. `default_branch` null: found as worktrees find it.
export const ProjectSpec = z.strictObject({
  name: z.string(),
  repo_path: z.string(),
  default_branch: nullable(z.string()),
  remote: z.string(),
});
export type ProjectSpec = z.infer<typeof ProjectSpec>;
export const Project = z.strictObject({
  id: z.string(),
  team_id: z.string(),
  created_at: z.string(),
  updated_at: z.string(),
  ...ProjectSpec.shape,
});
export type Project = z.infer<typeof Project>;
export const Team = z.strictObject({
  id: z.string(),
  name: z.string(),
  description: z.string(),
  members: z.array(TeamMember),
  projects: z.array(Project),
  org_id: nullable(z.string()),
  workspace_id: z.string(),
  created_at: z.string(),
  updated_at: z.string(),
});
export type Team = z.infer<typeof Team>;

export const WorkflowTrigger = z.enum(["chat", "manual", "schedule", "webhook", "telegram"]);
export type WorkflowTrigger = z.infer<typeof WorkflowTrigger>;
export const WorkflowRunStatus = z.enum(["running", "waiting", "succeeded", "failed", "cancelled"]);
export type WorkflowRunStatus = z.infer<typeof WorkflowRunStatus>;
export const StepRunStatus = z.enum([
  "running",
  "waiting",
  "succeeded",
  "failed",
  "cancelled",
  "skipped",
]);
export type StepRunStatus = z.infer<typeof StepRunStatus>;
// How `gh pr merge` merges; squash when the JSON leaves it out.
export const MergeMethod = z.enum(["merge", "squash", "rebase"]);
export type MergeMethod = z.infer<typeof MergeMethod>;
// What a branch step compares its labels with: the outcome reported before it, or the project.
export const BranchOn = z.enum(["outcome", "project"]);
export type BranchOn = z.infer<typeof BranchOn>;

// What starts a workflow run (section 5.1). A webhook's task and project are the fallbacks for
// a body without them; a schedule's project is named.
export const Trigger = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("manual") }),
  z.strictObject({ kind: z.literal("chat"), starters: z.array(z.string()) }),
  z.strictObject({
    kind: z.literal("schedule"),
    schedule: Schedule,
    task: z.string(),
    // Blank: the team's own folder.
    project: z.string(),
    // The newest slot missed while Sage was closed starts once, when under a day old.
    catch_up: z.boolean(),
  }),
  z.strictObject({
    kind: z.literal("webhook"),
    task: nullable(z.string()),
    project: nullable(z.string()),
  }),
  // A message to a Telegram bot starts it (connected workflows spec section 3): `token` names
  // the variable that holds the bot's token, `chats` the ids of the chats it listens to.
  z.strictObject({
    kind: z.literal("telegram"),
    token: z.string(),
    chats: z.array(z.string()),
    project: z.string(),
  }),
]);
export type Trigger = z.infer<typeof Trigger>;
// What needs Sage open (always-on workflows spec section 2): workflows that start on a
// schedule or a Telegram message, and runs that wait for a time.
export const Standing = z.strictObject({
  schedules: z.number().int(),
  listeners: z.number().int(),
  waits: z.number().int(),
  next_wait: nullable(z.string()),
});
export type Standing = z.infer<typeof Standing>;
// A chat a Telegram bot heard from lately, for a trigger's settings to offer.
export const SeenChat = z.strictObject({ id: z.string(), name: z.string() });
export type SeenChat = z.infer<typeof SeenChat>;
// What a delegate step's member may start (section 5.3).
export const Delegate = z.strictObject({
  may_start: z.array(z.string()),
  at_once: z.number().int(),
  total: z.number().int(),
});
export type Delegate = z.infer<typeof Delegate>;

// A step (sections 5.2 to 5.6): its id is made by the builder, unique across the whole tree.
// The kind's fields sit beside `id` and `name`, and a deploy's mode's beside those.
const stepShape = { id: z.string(), name: z.string() };
// What makes an agent step's run cheaper (lean workflows spec section 2). `model` null: the
// member's own model. `reads` null: every earlier step's summary, the older ones cut short;
// a list: those steps' summaries, each whole.
export const StepOptions = z.strictObject({
  model: nullable(ModelTier),
  lean: z.boolean(),
  reads: nullable(z.array(z.string())),
});
export type StepOptions = z.infer<typeof StepOptions>;
export const AgentStep = z.strictObject({
  ...stepShape,
  kind: z.literal("agent"),
  member: z.string(),
  job: z.string(),
  // Earlier agent steps it may send work back to, by id.
  can_send_back_to: z.array(z.string()),
  // The labels it may report, for a branch on outcome after it.
  outcomes: z.array(z.string()),
  delegate: nullable(Delegate),
  options: StepOptions,
  // The names of the outputs it gives: its reply ends with each in a block of its name.
  produces: z.array(z.string()),
});
export type AgentStep = z.infer<typeof AgentStep>;
// `send_back_to` null: the nearest agent step before it on its path.
export const CheckStep = z.strictObject({
  ...stepShape,
  kind: z.literal("check"),
  send_back_to: nullable(z.string()),
});
export type CheckStep = z.infer<typeof CheckStep>;
const deployShape = { ...stepShape, kind: z.literal("deploy") };
export const DeployStep = z.discriminatedUnion("mode", [
  z.strictObject({ ...deployShape, mode: z.literal("branch") }),
  z.strictObject({ ...deployShape, mode: z.literal("push") }),
  z.strictObject({ ...deployShape, mode: z.literal("pr") }),
  z.strictObject({ ...deployShape, mode: z.literal("pr_merge"), merge_method: MergeMethod }),
  z.strictObject({
    ...deployShape,
    mode: z.literal("member"),
    member: z.string(),
    job: z.string(),
  }),
]);
export type DeployStep = z.infer<typeof DeployStep>;
export type DeployMode = DeployStep["mode"];
// A step Sage itself does, with no model (general workflows spec section 6): one HTTP request,
// or one file written into the project's folder. Its texts may hold `{{…}}` marks. An action
// that sends needs a check before it unless it is `unattended`.
export const HttpMethod = z.enum(["get", "post", "put", "patch", "delete"]);
export type HttpMethod = z.infer<typeof HttpMethod>;
export const ActionHeader = z.strictObject({ name: z.string(), value: z.string() });
export type ActionHeader = z.infer<typeof ActionHeader>;
const actionShape = { ...stepShape, kind: z.literal("action"), unattended: z.boolean() };
export const ActionStep = z.discriminatedUnion("action", [
  z.strictObject({
    ...actionShape,
    action: z.literal("http"),
    method: HttpMethod,
    url: z.string(),
    headers: z.array(ActionHeader),
    body: z.string(),
  }),
  z.strictObject({
    ...actionShape,
    action: z.literal("file"),
    path: z.string(),
    content: z.string(),
  }),
  // A message to a Telegram chat, as the bot whose token the variable `token` holds.
  z.strictObject({
    ...actionShape,
    action: z.literal("telegram"),
    token: z.string(),
    chat: z.string(),
    text: z.string(),
  }),
]);
export type ActionStep = z.infer<typeof ActionStep>;
// A step that waits for a time (general workflows spec section 7): some minutes, the next
// `at` (HH:MM, on `weekday` when set), or the date and time one of the run's inputs holds.
const waitShape = { ...stepShape, kind: z.literal("wait") };
export const WaitStep = z.discriminatedUnion("wait", [
  z.strictObject({ ...waitShape, wait: z.literal("minutes"), minutes: z.number().int() }),
  z.strictObject({
    ...waitShape,
    wait: z.literal("time"),
    at: z.string(),
    weekday: nullable(Weekday),
  }),
  z.strictObject({ ...waitShape, wait: z.literal("input"), input: z.string() }),
]);
export type WaitStep = z.infer<typeof WaitStep>;
// A branch holds steps of its own, so its schemas are typed by hand and read `Step` lazily.
export type BranchPath = { label: string; steps: Step[] };
export type BranchStep = {
  id: string;
  name: string;
  kind: "branch";
  on: BranchOn;
  paths: BranchPath[];
  otherwise: Step[];
};
export type Step = AgentStep | CheckStep | DeployStep | ActionStep | WaitStep | BranchStep;
export const BranchPath: z.ZodType<BranchPath> = z.strictObject({
  label: z.string(),
  steps: z.array(z.lazy(() => Step)),
});
export const BranchStep: z.ZodType<BranchStep> = z.strictObject({
  ...stepShape,
  kind: z.literal("branch"),
  on: BranchOn,
  paths: z.array(BranchPath),
  otherwise: z.array(z.lazy(() => Step)),
});
export const Step: z.ZodType<Step> = z.union([
  AgentStep,
  CheckStep,
  DeployStep,
  ActionStep,
  WaitStep,
  BranchStep,
]);
// The limits of one workflow run (section 5.7).
export const Budget = z.strictObject({
  max_runs: z.number().int(),
  max_tokens: z.number().int(),
  max_minutes: z.number().int(),
  max_send_backs: z.number().int(),
});
export type Budget = z.infer<typeof Budget>;
// Something a run is started with besides its task (general workflows spec section 3). A
// `date_time` is written `YYYY-MM-DDTHH:MM`, in this PC's time.
export const InputKind = z.enum(["text", "long_text", "date_time"]);
export type InputKind = z.infer<typeof InputKind>;
export const InputField = z.strictObject({
  name: z.string(),
  label: z.string(),
  kind: InputKind,
  required: z.boolean(),
  default: nullable(z.string()),
});
export type InputField = z.infer<typeof InputField>;
export const Definition = z.strictObject({
  trigger: Trigger,
  steps: z.array(Step),
  budget: Budget,
  inputs: z.array(InputField),
});
export type Definition = z.infer<typeof Definition>;
// A workflow as the builder saves it.
export const WorkflowSpec = z.strictObject({
  name: z.string(),
  definition: Definition,
  enabled: z.boolean(),
});
export type WorkflowSpec = z.infer<typeof WorkflowSpec>;
// A workflow Sage drafted from a description (plain workflows spec section 2): its name, its
// definition, and what the person still has to do before it can run.
export const WorkflowDraft = z.strictObject({
  name: z.string(),
  definition: Definition,
  notes: z.array(z.string()),
});
export type WorkflowDraft = z.infer<typeof WorkflowDraft>;
// A workflow's newest run, for the team page.
export const LastRun = z.strictObject({
  id: z.string(),
  status: WorkflowRunStatus,
  started_at: z.string(),
  test: z.boolean(),
});
export type LastRun = z.infer<typeof LastRun>;
// `problem`: why it cannot start now (the team changed under it). Runs in flight keep the
// definition they started with. The webhook token itself is shown once, when it is made.
export const Workflow = z.strictObject({
  id: z.string(),
  team_id: z.string(),
  created_at: z.string(),
  updated_at: z.string(),
  problem: nullable(z.string()),
  has_webhook_token: z.boolean(),
  runs_in_flight: z.number().int(),
  last_run: nullable(LastRun),
  ...WorkflowSpec.shape,
});
export type Workflow = z.infer<typeof Workflow>;
// The first refusal a save of the builder's draft would give, and the step it names (null:
// the name, the trigger, the budget or the list of steps).
export const WorkflowProblem = z.strictObject({
  step_id: nullable(z.string()),
  message: z.string(),
});
export type WorkflowProblem = z.infer<typeof WorkflowProblem>;
// Which workflow runs to list, newest first; a field left out does not narrow them, no
// statuses is any status, no limit is all.
export const WorkflowRunFilter = z.strictObject({
  team_id: nullable(z.string()),
  workflow_id: nullable(z.string()),
  statuses: z.array(WorkflowRunStatus),
  limit: nullable(z.number().int()),
});
export type WorkflowRunFilter = z.infer<typeof WorkflowRunFilter>;

// A branch a step produced, and the dot run whose branch it is (section 6).
export const BranchRef = z.strictObject({
  run_id: z.string(),
  branch: z.string(),
  worktree_path: z.string(),
  base_commit: nullable(z.string()),
});
export type BranchRef = z.infer<typeof BranchRef>;
// What a member a delegate step started handed back; its branch is null once it is gone.
export const MemberHandoff = z.strictObject({
  dot_id: z.string(),
  task: z.string(),
  status: RunStatus,
  summary: z.string(),
  branch: nullable(z.string()),
});
export type MemberHandoff = z.infer<typeof MemberHandoff>;
// What a finished step passes to the next ones (section 6).
export const Handoff = z.strictObject({
  summary: z.string(),
  branches: z.array(BranchRef),
  outcome: nullable(z.string()),
  members: z.array(MemberHandoff),
  // The outputs an agent step gave, by name, with what the person changed at a check.
  outputs: z.record(z.string(), z.string()),
});
export type Handoff = z.infer<typeof Handoff>;
// A branch and the commit the check page showed (null: the branch is gone), sent with Approve.
export const CheckTip = z.strictObject({ branch: z.string(), commit: nullable(z.string()) });
export type CheckTip = z.infer<typeof CheckTip>;
// A check's decision, or the path a branch step took. An approval recorded before the
// approved tips were kept has no `branches`.
export const StepDecision = z.union([
  z.strictObject({
    decision: z.literal("approved"),
    note: nullable(z.string()),
    branches: z.array(CheckTip).optional(),
  }),
  z.strictObject({ decision: z.literal("sent_back"), note: z.string() }),
  z.strictObject({ path: nullable(z.string()) }),
]);
export type StepDecision = z.infer<typeof StepDecision>;
// What a deploy did to one branch.
export const DeployedBranch = z.strictObject({
  branch: z.string(),
  commit: z.string(),
  pushed: z.boolean(),
  pr_url: nullable(z.string()),
  auto_merge: z.boolean(),
});
export type DeployedBranch = z.infer<typeof DeployedBranch>;
// `ready`: the branches were kept and listed as ready, not pushed. `error` is left out of a
// deploy that succeeded.
export const DeployResult = z.strictObject({
  branches: z.array(DeployedBranch),
  ready: z.boolean(),
  error: z.string().optional(),
});
export type DeployResult = z.infer<typeof DeployResult>;
// One step's execution. `send_back`: what an agent step asked to send back, performed when it
// succeeds; `notice`: what the run page says about the attempt beyond its status.
export const StepRun = z.strictObject({
  id: z.string(),
  workflow_run_id: z.string(),
  step_id: z.string(),
  attempt: z.number().int(),
  status: StepRunStatus,
  handoff: nullable(Handoff),
  decision: nullable(StepDecision),
  error: nullable(z.string()),
  outcome: nullable(z.string()),
  notice: nullable(z.string()),
  send_back: nullable(z.strictObject({ to: z.string(), note: z.string() })),
  deploy_result: nullable(DeployResult),
  started_at: z.string(),
  ended_at: nullable(z.string()),
});
export type StepRun = z.infer<typeof StepRun>;
export const SentBy = z.enum(["person", "agent"]);
export type SentBy = z.infer<typeof SentBy>;
// The last send-back: performed, or `held` at the cap until the person allows one more.
export const SendBack = z.strictObject({
  from: z.string(),
  to: z.string(),
  note: z.string(),
  by: SentBy,
  held: z.boolean(),
});
export type SendBack = z.infer<typeof SendBack>;
// One execution of a workflow with its copy of the definition and its step runs, oldest first.
// The workflow and the project are null once they are deleted. `spent_tokens` counts new input
// and output; cache reads are shown beside it, not counted.
export const WorkflowRun = z.strictObject({
  // What it was started with besides the task, by input name.
  inputs: z.record(z.string(), z.string()),
  id: z.string(),
  workflow_id: nullable(z.string()),
  team_id: z.string(),
  definition: Definition,
  project_id: nullable(z.string()),
  project: ProjectSpec,
  task: z.string(),
  trigger: WorkflowTrigger,
  origin_run_id: nullable(z.string()),
  test: z.boolean(),
  status: WorkflowRunStatus,
  waiting_on: nullable(WaitingOn),
  current_step: nullable(z.string()),
  budget: Budget,
  send_backs: z.number().int(),
  send_back: nullable(SendBack),
  spent_runs: z.number().int(),
  spent_tokens: z.number().int(),
  spent_cache_read: z.number().int(),
  active_ms: z.number().int(),
  error: nullable(z.string()),
  started_at: z.string(),
  ended_at: nullable(z.string()),
  steps: z.array(StepRun),
});
export type WorkflowRun = z.infer<typeof WorkflowRun>;
// A branch the waiting check shows, with the commit at its tip now (null: the branch is gone).
export const ShownBranch = z.strictObject({
  branch: z.string(),
  run_id: z.string(),
  commit: nullable(z.string()),
});
export type ShownBranch = z.infer<typeof ShownBranch>;
// What the check a workflow run waits on shows; Approve sends its branches back as `CheckTip`s,
// and Approve and Send back name its step run (`step_run_id`, the one the check waits on).
export const CheckView = z.strictObject({
  // The outputs of the step shown, for the person to read and change.
  outputs: z.array(z.strictObject({ name: z.string(), text: z.string() })),
  step_id: z.string(),
  step_run_id: z.string(),
  summary: z.string(),
  branches: z.array(ShownBranch),
});
export type CheckView = z.infer<typeof CheckView>;
// A dot run that works for one of a workflow run's step runs, as the run page links it. A resume
// or a reply continues a thread under the same `root_run_id`.
export const StepDotRun = z.strictObject({
  step_run_id: z.string(),
  run_id: z.string(),
  root_run_id: z.string(),
  dot_id: z.string(),
  dot_name: z.string(),
  status: RunStatus,
  started_at: nullable(z.string()),
});
export type StepDotRun = z.infer<typeof StepDotRun>;

// The Library (MCP/skills spec section 2 and 9). `${VAR}` in a server's config stays a
// reference: the core reads the environment when the server starts.
export const McpServerConfig = z.discriminatedUnion("transport", [
  z.strictObject({
    transport: z.literal("stdio"),
    command: z.string(),
    args: z.array(z.string()),
    cwd: nullable(z.string()),
    env: z.record(z.string(), z.string()),
  }),
  z.strictObject({
    transport: z.literal("http"),
    url: z.string(),
    headers: z.record(z.string(), z.string()),
  }),
]);
export const SkillConfig = z.strictObject({ path: z.string() });
export const PluginConfig = z.strictObject({
  path: z.string(),
  // `<plugin>@<marketplace>` when picked from the installed Claude Code plugins.
  installed_id: nullable(z.string()),
  run_hooks: z.boolean(),
});
// A folder of documents dots read with the `context` tool (context library spec section 3).
export const ContextConfig = z.strictObject({
  path: z.string(),
  description: z.string(),
  // Every dot uses it, ticked or not.
  every_dot: z.boolean(),
});
// Where an app came from (app library spec section 8).
export const AppOrigin = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("bundled"), release: z.string() }),
  z.strictObject({ kind: z.literal("proposed") }),
]);
// An app in the Library (app library spec sections 4 and 6); Dots keeps its code and data.
export const AppConfig = z.strictObject({
  title: z.string(),
  description: z.string(),
  version: z.number(),
  // Kept for "Roll back" while the update after it ran no migrations.
  previous_version: nullable(z.number()),
  // The highest version Dots has given it; a roll back keeps it (0: the active version).
  last_version: z.number(),
  every_dot: z.boolean(),
  // "Can start dots": off until the person switches it on.
  can_start_dots: z.boolean(),
  origin: AppOrigin,
  // A bundled app the person changed: Dots no longer updates it.
  changed: z.boolean(),
  // The person answered the one-time prompt to let a bundled app start dots, or set the switch.
  start_asked: z.boolean(),
});
// What an app may reach outside its data; v1 has one grant.
export const Permission = z.enum(["start_dots"]);
// Who called an app: the person on its screen, a dot in a run, or Dots itself (`on_run_end`).
export const AppActor = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("person") }),
  z.strictObject({ kind: z.literal("dot"), id: z.string(), name: z.string(), run_id: z.string() }),
  z.strictObject({ kind: z.literal("dots") }),
]);
// One file of an app: its text when it is UTF-8, else its bytes in base64.
export const AppFile = z.strictObject({
  path: z.string(),
  text: nullable(z.string()),
  base64: nullable(z.string()),
});
// A logged call: every call of a tool that writes, and of `on_run_end`.
export const AppCall = z.strictObject({
  id: z.string(),
  app_id: z.string(),
  tool: z.string(),
  actor: AppActor,
  run_id: nullable(z.string()),
  input: z.unknown(),
  // The call's `ctx.now`.
  now: z.string(),
  // The ids `ctx.id()` gave.
  ids: z.array(z.string()),
  result: z.unknown(),
  error: nullable(z.string()),
  changes: z.number(),
  took_ms: z.number(),
  at: z.string(),
});
export const TestResult = z.strictObject({
  file: z.string(),
  // Empty for a file that could not run.
  name: z.string(),
  passed: z.boolean(),
  error: nullable(z.string()),
});
export const ProposalStatus = z.enum(["pending", "added", "changes_asked", "discarded"]);
// Data a removed app of the same name kept that fits a new app's migrations: the review card
// offers to start on it.
export const KeptOffer = z.strictObject({
  id: z.string(),
  title: z.string(),
  removed_at: z.string(),
  bytes: z.number(),
  // The new app's migrations that would run on it.
  migrations: z.array(z.string()),
});
// A tool of an app, as a review card and the Apps screen list it.
export const ToolSummary = z.strictObject({
  name: z.string(),
  description: z.string(),
  writes: z.boolean(),
});
// What a review card's summary shows.
export const ProposalSummary = z.strictObject({
  title: z.string(),
  description: z.string(),
  tools: z.array(ToolSummary),
  // Empty for "Nothing".
  permissions: z.array(Permission),
  tests: z.strictObject({ results: z.array(TestResult) }),
  files: z.number(),
  bytes: z.number(),
  // The migrations accepting it runs: every one for a new app, the new ones for a change.
  migrations: z.array(z.string()),
  // The version a change was checked against; null for a new app.
  update_from: nullable(z.number()),
  kept_data: nullable(KeptOffer),
});
// An app a dot proposed, and what the person decided (app library spec section 6.2).
export const AppProposal = z.strictObject({
  id: z.string(),
  dot_id: z.string(),
  run_id: z.string(),
  root_run_id: z.string(),
  app_name: z.string(),
  app_id: nullable(z.string()),
  base_version: nullable(z.number()),
  note: z.string(),
  summary: ProposalSummary,
  status: ProposalStatus,
  answer: nullable(z.string()),
  answer_run_id: nullable(z.string()),
  created_at: z.string(),
  decided_at: nullable(z.string()),
});
// An app proposal that waits for the person, as the Inbox lists it.
export const PendingAppReview = z.strictObject({
  dot_id: z.string(),
  dot_name: z.string(),
  proposal: AppProposal,
});
export type PendingAppReview = z.infer<typeof PendingAppReview>;
// The person's answer on a review card.
export const ProposalDecision = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("add") }),
  // "Add to library" on the kept data the card offered.
  z.strictObject({ kind: z.literal("add_with_kept_data") }),
  z.strictObject({ kind: z.literal("ask_for_changes"), text: z.string() }),
  z.strictObject({ kind: z.literal("discard") }),
]);

// An item's config with its kind: what `library_add` and `library_update` take.
export const LibraryConfig = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("mcp_server"), config: McpServerConfig }),
  z.strictObject({ kind: z.literal("skill"), config: SkillConfig }),
  z.strictObject({ kind: z.literal("plugin"), config: PluginConfig }),
  z.strictObject({ kind: z.literal("context"), config: ContextConfig }),
  z.strictObject({ kind: z.literal("app"), config: AppConfig }),
]);
const libraryItemShape = {
  id: z.string(),
  name: z.string(),
  // The plugin an MCP server comes from; it goes with the plugin.
  owner_id: nullable(z.string()),
  created_at: z.string(),
  updated_at: z.string(),
};
// One strict object per kind: the item's fields and its config sit side by side in the JSON.
const libraryItemOf = <E extends z.ZodRawShape>(extra: E) =>
  z.discriminatedUnion("kind", [
    z.strictObject({
      kind: z.literal("mcp_server"),
      config: McpServerConfig,
      ...libraryItemShape,
      ...extra,
    }),
    z.strictObject({
      kind: z.literal("skill"),
      config: SkillConfig,
      ...libraryItemShape,
      ...extra,
    }),
    z.strictObject({
      kind: z.literal("plugin"),
      config: PluginConfig,
      ...libraryItemShape,
      ...extra,
    }),
    z.strictObject({
      kind: z.literal("context"),
      config: ContextConfig,
      ...libraryItemShape,
      ...extra,
    }),
    z.strictObject({
      kind: z.literal("app"),
      config: AppConfig,
      ...libraryItemShape,
      ...extra,
    }),
  ]);
export const LibraryItem = libraryItemOf({});
// A tool of `tools/list` as the server sent it (camelCase, optional fields left out).
export const McpTool = z.object({
  name: z.string(),
  title: z.string().optional(),
  description: z.string().optional(),
  inputSchema: z.unknown(),
  annotations: z.unknown().optional(),
});
export const McpCatalog = z.strictObject({
  server_id: z.string(),
  status: CatalogStatus,
  accepted_fingerprint: nullable(z.string()),
  // `tools/list` results (arrays of `McpTool`), kept as JSON.
  accepted_tools: nullable(z.unknown()),
  seen_fingerprint: nullable(z.string()),
  seen_tools: nullable(z.unknown()),
  checked_at: nullable(z.string()),
  error: nullable(z.string()),
});
export const SkillDetail = z.strictObject({ description: z.string() });
export const ContextDetail = z.strictObject({
  documents: z.number().int(),
  // False when the walk stopped at its bound: `documents` is a lower bound.
  complete: z.boolean(),
});
export const PluginDetail = z.strictObject({
  version: nullable(z.string()),
  description: nullable(z.string()),
  // Qualified: `<plugin>:<skill>`.
  skills: z.array(z.string()),
  commands: z.array(z.string()),
  agents: z.array(z.string()),
  // The names of its MCP server items.
  servers: z.array(z.string()),
  has_hooks: z.boolean(),
  warnings: z.array(z.string()),
});
// An MCP server's catalog in one scope: `personal` or an org id.
export const ScopedCatalog = z.strictObject({
  scope: z.string(),
  catalog: McpCatalog,
  // A catalog row exists in that scope (a Check or a run made it); none reads `unchecked`.
  stored: z.boolean(),
  // The dots of that scope that use the server, whose runs read this catalog.
  used_by: z.array(DotRef),
});
// Where a Library item was added from (add from GitHub).
export const EntrySource = z.strictObject({
  source: z.string(),
  commit: z.string(),
  folder: z.string(),
  ref_name: nullable(z.string()),
});
export const LibraryEntry = libraryItemOf({
  // The dots that use it; for a plugin's server, the dots that use the plugin.
  used_by: z.array(DotRef),
  // A server's Personal catalog.
  catalog: nullable(McpCatalog),
  // A server's catalog in Personal, then in each joined org by name; empty for other items.
  catalogs: z.array(ScopedCatalog),
  // The origins confirmed for an http server, by scope; empty for other items.
  confirmed_origins: z.record(z.string(), z.array(z.string())),
  // The `${VAR}` of a server's config that the environment of Dots does not set.
  missing_variables: z.array(z.string()),
  skill: nullable(SkillDetail),
  plugin: nullable(PluginDetail),
  context: nullable(ContextDetail),
  // Why a skill, plugin or context folder could not be read.
  problem: nullable(z.string()),
  // A skill whose folder is in Dots' skills folder: removing it deletes the folder too.
  dots_folder: z.boolean(),
  // The repository and commit it was added from; null for an item added any other way.
  source: nullable(EntrySource),
});
export const ContextDocument = z.strictObject({
  path: z.string(),
  title: z.string(),
  summary: z.string(),
});
// A collection's first documents (`context_documents`); `total` counts them all.
export const ContextDocuments = z.strictObject({
  documents: z.array(ContextDocument),
  total: z.number().int(),
  truncated: z.boolean(),
  // False when the walk stopped at its bound: `total` is a lower bound.
  complete: z.boolean(),
});
export const McpProbe = z.strictObject({ tools: z.array(McpTool), fingerprint: z.string() });
export const ScannedSkill = z.strictObject({
  name: z.string(),
  description: z.string(),
  path: z.string(),
  // Why `name` cannot be a Library name.
  name_error: nullable(z.string()),
});
// What the Create skill dialog asks for: a first draft of `idea`, or `current` changed as
// `change` says.
export const DraftRequest = z.strictObject({
  idea: z.string(),
  model: z.string(),
  current: nullable(z.string()),
  change: nullable(z.string()),
});
// The setup agent's view (setup agent spec §6).
export const SetupRound = z.strictObject({
  questions: z.array(z.string()),
  answers: z.array(z.string()),
});
export const SetupProposal = z.strictObject({
  name: z.string(),
  instructions: z.string(),
  folder: nullable(z.string()),
  schedule: nullable(Schedule),
  preset: Preset,
  extras: z.array(z.string()),
  uses: Uses,
  first_message: z.string(),
  notes: z.string(),
});
export const SetupRequest = z.strictObject({
  description: z.string(),
  rounds: z.array(SetupRound),
  current: nullable(SetupProposal),
  change: nullable(z.string()),
  skip: z.boolean(),
});
export const SetupAnswer = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("questions"), questions: z.array(z.string()) }),
  z.strictObject({
    kind: z.literal("proposal"),
    proposal: SetupProposal,
    new_dot_root: z.string(),
  }),
]);
export const SetupApplied = z.strictObject({
  dot: Dot,
  run_id: nullable(z.string()),
  run_error: nullable(z.string()),
  // What the check at apply time changed in the proposal; empty when nothing.
  notes: z.string(),
});
// The name and description the Library will show for a draft that can be saved.
export const DraftSummary = z.strictObject({
  name: z.string(),
  description: z.string(),
});
export const InstalledPlugin = z.strictObject({
  id: z.string(),
  name: z.string(),
  marketplace: nullable(z.string()),
  scope: nullable(z.string()),
  install_path: z.string(),
  version: nullable(z.string()),
  exists: z.boolean(),
});
// A Claude Code agent file found on this PC and the dot it would become (import agents spec).
// `picked`: a file of a folder or a file the person added; `project` is then that place.
export const AgentSourceKind = z.enum(["user", "project", "plugin", "picked"]);
// `sol`: a sol saved as a file by Sage, not an agent file.
export const AgentFormat = z.enum(["agent", "sol"]);
export const ScannedAgent = z.strictObject({
  source: AgentSourceKind,
  plugin: nullable(z.string()),
  project: nullable(z.string()),
  format: AgentFormat,
  path: z.string(),
  name: z.string(),
  description: nullable(z.string()),
  model: nullable(z.string()),
  // null: the file lists no tools, so the agent has them all.
  tools: nullable(z.array(z.string())),
  warnings: z.array(z.string()),
  already_imported: z.boolean(),
  // Why the file can't be imported; null when it can.
  error: nullable(z.string()),
});
export const AgentImport = z.strictObject({
  created: z.array(Dot),
  failed: z.array(z.strictObject({ path: z.string(), reason: z.string() })),
});
// An account's kit (account kit spec §3): what an admin shares with everyone. It holds no
// value of a variable, no sign-in and no folder of a PC.
export const KitPluginFrom = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("repo"), source: z.string(), commit: z.string() }),
  z.strictObject({
    kind: z.literal("marketplace"),
    plugin: z.string(),
    marketplace: z.string(),
    source: z.string().optional(),
    version: z.string().optional(),
  }),
]);
export const KitServer = z.discriminatedUnion("transport", [
  z.strictObject({
    transport: z.literal("stdio"),
    command: z.string(),
    args: z.array(z.string()),
    env: z.record(z.string(), z.string()),
  }),
  z.strictObject({
    transport: z.literal("http"),
    url: z.string(),
    headers: z.record(z.string(), z.string()),
  }),
]);
export const KitContext = z.strictObject({
  name: z.string(),
  required: z.boolean(),
  text: z.string(),
});
export const KitVariable = z.strictObject({ name: z.string(), note: z.string() });
export const Kit = z.strictObject({
  v: z.number(),
  org_id: z.string(),
  issued_at: z.string(),
  seq: z.number(),
  skills: z.array(
    z.strictObject({
      name: z.string(),
      required: z.boolean(),
      files: z.record(z.string(), z.string()),
    }),
  ),
  plugins: z.array(
    z.strictObject({
      name: z.string(),
      required: z.boolean(),
      from: KitPluginFrom,
      hooks: z.boolean(),
    }),
  ),
  apps: z.array(z.strictObject({ name: z.string(), required: z.boolean(), server: KitServer })),
  context: z.array(KitContext),
  env: z.array(KitVariable),
  // A sol as a sol file holds one.
  sols: z.array(z.strictObject({ name: z.string(), sol: z.unknown() })),
});
export const KitLeakKind = z.enum([
  "secret",
  "home_folder",
  "install_id",
  "user_name",
  "computer_name",
  "email",
  "local_path",
  "local_address",
]);
// One thing a kit would give away. `shown` of a secret says only what kind it reads as.
export const KitLeak = z.strictObject({
  place: z.string(),
  kind: KitLeakKind,
  shown: z.string(),
  // Nothing lets it through: it must be taken out.
  blocks: z.boolean(),
  allowed: z.boolean(),
});
export const KitDraft = z.strictObject({
  kit: Kit,
  bytes: z.number(),
  leaks: z.array(KitLeak),
  notes: z.array(z.string()),
  problems: z.array(z.string()),
});
export const KitSaved = z.strictObject({
  org_id: z.string(),
  seq: z.number(),
  hash: z.string(),
  // The fingerprint of the Sage ID that signed: what the admin reads to a member.
  signer: z.string(),
});
export const KitOfferState = z.enum(["new", "same", "newer", "older"]);
export const KitOffer = z.strictObject({
  kit: Kit,
  hash: z.string(),
  signer_key: z.string(),
  signer_fingerprint: z.string(),
  // What the signer calls themselves. It proves nothing.
  signer_name: z.string(),
  trusted: z.boolean(),
  other_signers: z.array(z.strictObject({ fingerprint: z.string(), name: z.string() })),
  last_seq: nullable(z.number()),
  state: KitOfferState,
  // Code that would run on this PC, allowed by `key`.
  code: z.array(
    z.strictObject({ key: z.string(), kind: z.string(), name: z.string(), what: z.string() }),
  ),
});
export const KitItemNote = z.strictObject({
  kind: z.string(),
  name: z.string(),
  why: z.string(),
});
export const KitInstalled = z.strictObject({
  org_id: z.string(),
  seq: z.number(),
  installed: z.array(KitItemNote),
  waiting: z.array(KitItemNote),
  skipped: z.array(KitItemNote),
  missing_variables: z.array(z.string()),
});
// Whether the environment of Dots sets a variable. Never its value.
export const EnvVariable = z.strictObject({ name: z.string(), set: z.boolean() });
export const EntryKind = z.enum(["plain", "secret"]);
// A personal variable of the Env tab. A secret's value never leaves the core: it is null.
export const EnvEntry = z.strictObject({
  name: z.string(),
  kind: EntryKind,
  value: nullable(z.string()),
  created_at: z.string(),
  updated_at: z.string(),
  // The Personal dots that grant this name.
  used_by: z.array(DotRef),
  // A secret whose value is gone from Credential Manager: it must be set again.
  value_missing: z.boolean(),
});

// Orgs (env vault spec §6 and §9). No answer ever holds a secret value or sign-in details.
// The person's sign-in details for an org's source, sent to `org_join` and `org_update`.
export const SourceCreds = z.discriminatedUnion("kind", [
  // An OpenBao or Vault token.
  z.strictObject({ kind: z.literal("token"), token: z.string() }),
  // A username and password for a `userpass` or `ldap` mount.
  z.strictObject({ kind: z.literal("login"), username: z.string(), password: z.string() }),
  // An Infisical machine identity.
  z.strictObject({
    kind: z.literal("machine"),
    client_id: z.string(),
    client_secret: z.string(),
  }),
  // This PC's age identity for a SOPS file.
  z.strictObject({ kind: z.literal("age"), identity: z.string() }),
]);
// How an org's dots may read Personal entries: never, when the org lacks the name, or before
// the org's entry.
export const PersonalMode = z.enum(["deny", "fallback", "override"]);
// The names an org's dots may be granted: a name matches an `allow` glob and no `deny` glob
// (deny wins). A glob's `*` stands for any run of characters, and case does not matter.
export const UseRules = z.strictObject({ allow: z.array(z.string()), deny: z.array(z.string()) });
// This PC's place on an account's signed member list.
export const Membership = z.enum(["legacy", "waiting", "active", "removed"]);
// A role on an account's member list.
export const Role = z.enum(["owner", "admin", "member", "viewer"]);
const orgSummaryShape = {
  id: z.string(),
  name: z.string(),
  // `openbao`, `infisical` or `sops`; empty when the org's settings are damaged.
  source_kind: z.string(),
  // The address, the site or the file location.
  address: z.string(),
  // The policy key's id, 16 upper-case hex digits.
  key_fingerprint: z.string(),
  // The status in plain words, with why the last fetch failed.
  status_text: z.string(),
  // The last good fetch, RFC 3339.
  last_fetch_at: nullable(z.string()),
  // Until when the offline copy may be used; null without one.
  copy_until: nullable(z.string()),
  // The accepted policy in plain words, a line per field.
  policy_summary: z.array(z.string()),
  // The accepted policy's `personal` mode: whether the org's dots may read Personal entries;
  // null while no policy is accepted.
  personal_mode: nullable(PersonalMode),
  // The accepted policy's `shell_secrets`: whether a dot's shell may be given a secret.
  shell_secrets: z.boolean(),
  // The accepted policy's `use` globs; null while no policy is accepted.
  use_rules: nullable(UseRules),
  // This PC's place on the account's member list.
  membership: Membership,
  // This PC's role on the list, while active.
  role: nullable(Role),
  // The `seq` of the last member list accepted; null before the first.
  roster_seq: nullable(z.number()),
  // Why the last member list fetched was not accepted, while the one before it is kept.
  roster_error: nullable(z.string()),
  // How many members the kept list has; null when no list is kept.
  member_count: nullable(z.number()),
  // The words a run of the account is refused with while this PC is not on the member list
  // (waiting, its Dots ID changed, or removed); null otherwise.
  not_member_text: nullable(z.string()),
  // The request code this PC made for the account, while it waits to be added; null otherwise.
  request_code: nullable(z.string()),
};
// This install's Dots ID. `name` and `email` are empty until the person sets them.
export const Identity = z.strictObject({
  // The public key, in base64: what the person shares to be added to an account.
  public_key: z.string(),
  // The short form of the public key people compare by eye.
  fingerprint: z.string(),
  name: z.string(),
  email: z.string(),
});
// The account and workspace the person works in now.
export const CurrentScope = z.strictObject({ account: z.string(), workspace: z.string() });
// An org as Settings shows it, by its status.
export const OrgSummary = z.discriminatedUnion("status", [
  z.strictObject({ status: z.literal("connected"), ...orgSummaryShape }),
  // The source could not be reached; the copy is used until `until`, null without one.
  z.strictObject({ status: z.literal("offline"), until: nullable(z.string()), ...orgSummaryShape }),
  z.strictObject({ status: z.literal("revoked"), ...orgSummaryShape }),
  z.strictObject({ status: z.literal("policy_invalid"), error: z.string(), ...orgSummaryShape }),
  z.strictObject({ status: z.literal("expired"), ...orgSummaryShape }),
  // A SOPS join waiting for the admin to add this PC's key.
  z.strictObject({ status: z.literal("pending"), ...orgSummaryShape }),
]);
// How an OpenBao or Vault join code signs in: a token, or a username and password against a
// `userpass` or `ldap` mount.
export const BaoAuth = z.enum(["token", "userpass", "ldap"]);
// The invite a version 2 join code offers: which invite, the role it gives, when it ends.
export const InviteOffer = z.strictObject({
  id: z.string(),
  role: Role,
  expires_at: z.string(),
});
// What a join code would join, or change for an org joined already (Update). Nothing is
// fetched for it.
export const JoinPreview = z.strictObject({
  org_id: z.string(),
  name: z.string(),
  source_kind: z.string(),
  address: z.string(),
  key_fingerprint: z.string(),
  // How an OpenBao code signs in, so Join asks for a token or a username and password; null
  // for Infisical (a machine identity) and SOPS (this PC's key).
  auth: nullable(BaoAuth),
  existing: z.boolean(),
  // For Update, what the code changes, in plain words; a new policy key gets a warning.
  changes: z.array(z.string()),
  // For Update, the code brings another policy key; the last line of changes warns of it.
  key_changed: z.boolean(),
  // For Update, the code changes an OpenBao or Infisical source's settings, or the kind of
  // source: the saved sign-in details are not sent to it, so they must be given again.
  source_changed: z.boolean(),
  // The role the code offers as a personal invite; null for a plain code.
  invite: nullable(InviteOffer),
});
// A member's role in one workspace.
export const WorkspaceRole = z.enum(["admin", "member", "viewer"]);
// One PC (Dots ID) of a member; `signs` is true for one of the policy's admins.
export const KeyView = z.strictObject({
  key: z.string(),
  fingerprint: z.string(),
  is_me: z.boolean(),
  signs: z.boolean(),
});
export const MemberView = z.strictObject({
  id: z.string(),
  name: z.string(),
  email: z.string(),
  role: Role,
  keys: z.array(KeyView),
  workspaces: z.record(z.string(), WorkspaceRole),
  added_at: z.string(),
  // An Owner: only the owner's key, in dots-admin, may change them.
  owner_locked: z.boolean(),
});
export const InviteState = z.enum(["open", "used", "expired", "revoked"]);
export const InviteView = z.strictObject({
  id: z.string(),
  email: z.string(),
  role: Role,
  created_at: z.string(),
  expires_at: z.string(),
  state: InviteState,
});
// A signed member list that was not published, with the reason.
export const DraftView = z.strictObject({
  base_seq: z.number(),
  seq: z.number(),
  summary: z.string(),
  error: z.string(),
  created_at: z.string(),
  // The signed list, to copy into a SOPS file.
  signed: z.string(),
});
// The Members tab of an org (`member_list`).
export const MembersView = z.strictObject({
  seq: z.number(),
  members: z.array(MemberView),
  can_manage: z.boolean(),
  can_sign: z.boolean(),
  sign_blocker: nullable(z.string()),
  publishes: z.boolean(),
  invites: z.array(InviteView),
  draft: nullable(DraftView),
});
// A new invite and the join code that carries it (`invite_create`).
export const CreatedInvite = z.strictObject({
  invite: InviteView,
  code: z.string(),
});
// The member a request's email names; approving adds the PC to them.
export const JoinsMember = z.strictObject({
  id: z.string(),
  name: z.string(),
  role: Role,
});
// What a request code asks (`request_inspect`); `problem` says why it can't be approved.
export const RequestPreview = z.strictObject({
  name: z.string(),
  email: z.string(),
  key: z.string(),
  fingerprint: z.string(),
  invite: nullable(InviteView),
  role: nullable(Role),
  joins_member: nullable(JoinsMember),
  age_recipient: nullable(z.string()),
  problem: nullable(z.string()),
});
// A git or GitHub action a workspace's guardrails can protect (guardrails spec §3.1).
export const GitAction = z.enum([
  "push_main",
  "force_push",
  "delete_branch",
  "tags",
  "merge_pr",
  "release",
]);
// How a workspace's guardrails treat this PC's dots: a Member's protected calls are refused and
// its policy has a ceiling; an Admin's protected calls always ask.
export const GuardRole = z.enum(["member", "admin"]);
// A workspace's guardrails, on the signed member list. Every field is required.
export const Guardrails = z.strictObject({
  // Globs relative to the dot's folder: `*` within a folder, `**` across folders.
  protected_paths: z.array(z.string()),
  protected_git: z.array(GitAction),
  // Command patterns, like `terraform apply`; `rm -rf` covers every spelling of it.
  protected_commands: z.array(z.string()),
  // The highest preset a Member's dot may use: read-only, sandboxed or trusted.
  member_max_preset: Preset,
});
// One change to the member list, sent to `member_edit`.
export const RosterEdit = z.discriminatedUnion("kind", [
  z.strictObject({
    kind: z.literal("approve"),
    request: z.string(),
    role: nullable(Role),
    confirm_no_invite: z.boolean(),
  }),
  z.strictObject({ kind: z.literal("set_role"), member_id: z.string(), role: Role }),
  z.strictObject({ kind: z.literal("remove"), member_id: z.string() }),
  z.strictObject({ kind: z.literal("remove_key"), member_id: z.string(), key: z.string() }),
  z.strictObject({ kind: z.literal("add_workspace"), name: z.string() }),
  z.strictObject({ kind: z.literal("rename_workspace"), id: z.string(), name: z.string() }),
  z.strictObject({ kind: z.literal("delete_workspace"), id: z.string() }),
  z.strictObject({
    kind: z.literal("set_workspaces"),
    member_id: z.string(),
    workspaces: z.record(z.string(), WorkspaceRole),
  }),
  // A workspace's guardrails; null removes them.
  z.strictObject({
    kind: z.literal("set_guardrails"),
    workspace_id: z.string(),
    guardrails: nullable(Guardrails),
  }),
]);
// What this PC may not do in a workspace, or with a dot, each in the core's own refusal; null is
// allowed. The UI switches its controls off by these and never decides a role itself.
export const Refusals = z.strictObject({
  edit: nullable(z.string()),
  run: nullable(z.string()),
  answer: nullable(z.string()),
  create_api_keys: nullable(z.string()),
});
// An API key as the keys tab lists it: never the key text, only its prefix. Whether keys may be
// made in its workspace is in the workspace's refusals.
export const ApiKeyView = z.strictObject({
  id: z.string(),
  scope: z.string(),
  workspace_id: z.string(),
  workspace_name: z.string(),
  name: z.string(),
  prefix: z.string(),
  created_at: z.string(),
  last_used_at: nullable(z.string()),
  revoked_at: nullable(z.string()),
});
// Where the phone view stands (phone view spec section 10): listening or not, its https
// addresses (the QR code's first), its certificate's SHA-256 fingerprint, and why it is not
// listening although it is on.
export const PhoneStatus = z.strictObject({
  running: z.boolean(),
  port: z.number().int(),
  addresses: z.array(z.string()),
  fingerprint: nullable(z.string()),
  error: nullable(z.string()),
  pairing: z.boolean(),
});
// A pairing in progress: the QR code's link with its one-time token, the code to type, and the
// QR code as one SVG path of `qr_size` modules square.
export const PairingView = z.strictObject({
  url: z.string(),
  code: z.string(),
  address: z.string(),
  fingerprint: z.string(),
  expires_at: z.string(),
  qr_size: z.number().int(),
  qr_path: z.string(),
});
// A paired phone; its credential never leaves the core.
export const PhoneDevice = z.strictObject({
  id: z.string(),
  name: z.string(),
  created_at: z.string(),
  last_seen_at: nullable(z.string()),
  last_ip: nullable(z.string()),
});
// One thing a phone did (the audit trail).
export const PhoneAction = z.strictObject({
  device_id: z.string(),
  device_name: z.string(),
  action: z.string(),
  target: z.string(),
  summary: z.string(),
  at: z.string(),
});
// What making a key answers: the key and its text, which exists only in this answer.
export const CreatedApiKey = z.strictObject({
  key: ApiKeyView,
  secret: z.string(),
});
// What `dot_access` answers for one dot: the refusals of its account and workspace.
export const DotAccess = Refusals;
// A workspace as this PC sees it: its account (`personal` or an org's id), its own use rules
// narrowing the account's, and what this PC may do in it.
export const WorkspaceView = z.strictObject({
  scope: z.string(),
  id: z.string(),
  name: z.string(),
  use_rules: nullable(UseRules),
  // This PC's role in it; null in Personal and in an account with no member list.
  my_role: nullable(WorkspaceRole),
  // Whether this PC may rename, add or delete workspaces here.
  can_manage: z.boolean(),
  // What this PC may not do with the workspace's dots.
  refusals: Refusals,
});
// The Guardrails tab of one workspace (`workspace_guardrails`).
export const GuardrailsView = z.strictObject({
  org_id: z.string(),
  workspace_id: z.string(),
  workspace_name: z.string(),
  // The member list's seq: the `baseSeq` of `workspace_guardrails_set`.
  seq: z.number(),
  // null: the workspace has none.
  guardrails: nullable(Guardrails),
  // What "Use defaults" fills in.
  defaults: Guardrails,
  git_actions: z.array(z.strictObject({ action: GitAction, label: z.string() })),
  // Why this PC's role may not change them; null when it may.
  edit_refusal: nullable(z.string()),
  // Why this PC can't sign the member list; null when it can.
  sign_blocker: nullable(z.string()),
  // How they treat this PC's dots in the workspace; null when they don't apply.
  applies_as: nullable(GuardRole),
  // What an older Dots does with a list that has guardrails: shown before signing.
  compat_note: z.string(),
});
// A role's permission as the core names it, for the "What each role can do" table (Rust
// `accounts::Permission`; not an app's `Permission`).
export const RolePermission = z.enum([
  "view",
  "edit_dots",
  "run_dots",
  "answer_approvals",
  "grant_entries",
  "add_mcp",
  "create_api_keys",
  "edit_goals",
  "manage_members",
  "manage_workspaces",
  "manage_guardrails",
  "manage_kit",
  "sign_roster",
]);
// One row of the table (`role_matrix`): the roles that have the permission, and a condition.
export const RoleRow = z.strictObject({
  permission: RolePermission,
  action: z.string(),
  roles: z.array(Role),
  note: nullable(z.string()),
});
// The policy ceiling of a dot (`dot_ceiling`) or of a workspace for a new dot
// (`policy_ceiling`). Every refusal is the core's own words, to show as they are.
export const PolicyCeiling = z.strictObject({
  applies_as: nullable(GuardRole),
  workspace_name: nullable(z.string()),
  // The highest preset this PC's dots may use there; null: no ceiling.
  max_preset: nullable(Preset),
  // Read-only, Sandboxed, Trusted and Custom, each with why it may not be picked. Custom's
  // refusal is always null: a custom policy is judged by `policy_refusal`.
  presets: z.array(z.strictObject({ preset: Preset, refusal: nullable(z.string()) })),
  // Why the given (or the dot's own) policy can't be saved.
  policy_refusal: nullable(z.string()),
  // `dot_ceiling` only: the text the dot's runs are held with.
  held: nullable(z.string()),
  // What the workspace protects.
  protected: nullable(Guardrails),
});
// What the guardrails find in an approval's call (`approval_guardrail`). With `needs_admin`,
// this PC is a Member there and can't approve it; otherwise it always asks.
export const ApprovalGuardrail = z.strictObject({
  what: z.string(),
  workspace_name: z.string(),
  needs_admin: z.boolean(),
  text: z.string(),
});
// How a member-list edit ended: published (the org's new row), or kept as a draft.
export const EditOutcome = z.discriminatedUnion("outcome", [
  z.strictObject({ outcome: z.literal("published"), summary: OrgSummary }),
  z.strictObject({ outcome: z.literal("draft"), draft: DraftView }),
]);
// An org's entry for the Env tab. A secret's value is always null.
export const OrgEntry = z.strictObject({
  name: z.string(),
  kind: EntryKind,
  value: nullable(z.string()),
  // A Personal entry of the same name cannot take its place.
  locked: z.boolean(),
  // The org's dots that grant this name.
  used_by: z.array(DotRef),
});
// What an audit record says happened (env vault spec §10): a variable given or refused, or what
// a fetch of the account's source came to.
export const AuditEvent = z.enum([
  "resolved",
  "denied",
  "fetched",
  "offline",
  "revoked",
  "expired",
  "policy_invalid",
]);
// A History row: kept on this PC only (`local`, the account sends no records), waiting to be
// sent, sent, or dropped unsent from a full queue.
export const HistoryState = z.enum(["local", "queued", "sent", "dropped"]);
// One row of an account's History. Never a value.
export const HistoryRow = z.strictObject({
  id: z.string(),
  at: z.string(),
  event: AuditEvent,
  name: nullable(z.string()),
  consumer: nullable(z.string()),
  dot_name: nullable(z.string()),
  // A code: why a variable was refused, or what an expiry or revocation was.
  reason: nullable(z.string()),
  state: HistoryState,
});
// How sending an account's records stands; times are RFC 3339.
export const SendState = z.strictObject({
  last_sent_at: nullable(z.string()),
  last_error: nullable(z.string()),
  failed_at: nullable(z.string()),
  next_try_at: nullable(z.string()),
});
// An account's History, newest first, and how sending stands. `endpoint` is null when the
// account sends no records.
export const AuditView = z.strictObject({
  endpoint: nullable(z.string()),
  queued: z.number().int().nonnegative(),
  send: SendState,
  history: z.array(HistoryRow),
});
// Whether a dot's grant resolves in its scope now, or why not.
export const GrantState = z.enum([
  "ok",
  "not_granted",
  "not_defined",
  "denied_by_policy",
  "shell_secrets_forbidden",
  "org_offline",
  "org_expired",
  "org_revoked",
  "policy_invalid",
  "org_removed",
  // This PC is not on the account's member list: waiting to be added, or removed.
  "not_member",
]);
// Where a value comes from: the dot's org, or Personal.
export const ValueSource = z.enum(["org", "personal"]);
// One grant of a dot as its editor shows it (`dot_variables`). It never holds a value.
export const GrantStatus = z.strictObject({
  // `mcp:<server>` or `shell`.
  consumer: z.string(),
  name: z.string(),
  status: GrantState,
  // Why it does not resolve, in the words of the run event; null when it resolves.
  text: nullable(z.string()),
  // Where its value comes from, or would but for the shell's secrets rule.
  source: nullable(ValueSource),
  // The value that resolves, or would but for the shell's secrets rule, is a secret.
  secret: z.boolean(),
});

export const FileDiff = z.strictObject({
  path: z.string(),
  status: FileStatus,
  patch: z.string(),
  binary: z.boolean(),
});
export const WorktreeDiff = z.strictObject({
  files: z.array(FileDiff),
  truncated: z.boolean(),
  exists: z.boolean(),
});

// The Code screen: one folder of a sol's folder, folders first.
export const CodeEntry = z.strictObject({
  name: z.string(),
  dir: z.boolean(),
  // Bytes; 0 for a folder.
  size: z.number().int(),
});
export const CodeListing = z.strictObject({
  entries: z.array(CodeEntry),
  // The folder holds more than the screen lists.
  truncated: z.boolean(),
});
// A file as the Code screen opens it. `stamp` goes back with a save, so a file changed on disk
// since is not overwritten unseen.
export const CodeFile = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("text"), text: z.string(), stamp: z.string() }),
  z.strictObject({ state: z.literal("binary"), size: z.number().int() }),
  z.strictObject({ state: z.literal("too_large"), size: z.number().int() }),
]);
export const CodeSaved = z.strictObject({ stamp: z.string() });
// A language server the Code screen can use, with whether its program is on this PC.
// `languages` are the names in screens/code/languages.ts.
export const ServerInfo = z.strictObject({
  id: z.string(),
  name: z.string(),
  languages: z.array(z.string()),
  found: z.boolean(),
});
// What a language server tells the screen (the `lsp` event): one message, as the JSON it
// sent, or its end.
export const LspEvent = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("message"), id: z.string(), message: z.string() }),
  z.strictObject({ kind: z.literal("exit"), id: z.string() }),
]);
export type ServerInfo = z.infer<typeof ServerInfo>;
export type LspEvent = z.infer<typeof LspEvent>;
// A search of the files of a sol (the Code screen): the lines that hold the text, one match a
// line, in the order of their paths. `line` and `column` count from 1.
export const SearchMatch = z.strictObject({
  path: z.string(),
  line: z.number().int(),
  column: z.number().int(),
  text: z.string(),
});
export const SearchResults = z.strictObject({
  matches: z.array(SearchMatch),
  // More matched, or more files exist, than the search went through.
  truncated: z.boolean(),
});
// What git says of a file that differs from the last commit.
export const GitMark = z.enum(["modified", "added", "deleted", "untracked", "conflict"]);
export const CodeStatus = z.strictObject({
  // The folder is in a git repository; false, with no files, when it is not.
  git: z.boolean(),
  files: z.array(z.strictObject({ path: z.string(), mark: GitMark })),
  truncated: z.boolean(),
});
export type SearchMatch = z.infer<typeof SearchMatch>;
export type SearchResults = z.infer<typeof SearchResults>;
export type GitMark = z.infer<typeof GitMark>;
export type CodeStatus = z.infer<typeof CodeStatus>;
// What a terminal of the Code screen tells it (the `terminal` event): text its shell printed,
// or the end of the shell with its exit code when it has one.
export const TerminalEvent = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("output"), id: z.string(), data: z.string() }),
  z.strictObject({ kind: z.literal("exit"), id: z.string(), code: nullable(z.number().int()) }),
]);
export type TerminalEvent = z.infer<typeof TerminalEvent>;
// One side of a file a run changed: its text, or why it is not shown. `absent`: no file on
// this side (the run added the file, or deleted it).
export const CodeSide = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("text"), text: z.string() }),
  z.strictObject({ state: z.literal("absent") }),
  z.strictObject({ state: z.literal("binary") }),
  z.strictObject({ state: z.literal("too_large") }),
]);
// A file a run changed, as it was before the run and as the run left it.
export const FileSides = z.strictObject({ before: CodeSide, after: CodeSide });
export type CodeSide = z.infer<typeof CodeSide>;
export type FileSides = z.infer<typeof FileSides>;
export type CodeEntry = z.infer<typeof CodeEntry>;
export type CodeListing = z.infer<typeof CodeListing>;
export type CodeFile = z.infer<typeof CodeFile>;

// What a folder run changed in its folder, from its checkpoint (undo spec section 3).
export const ChangesState = z.enum(["recording", "recorded", "unavailable"]);
export const ChangedFile = z.strictObject({
  path: z.string(),
  status: FileStatus,
  // Dots kept what it needs to put the file back.
  undoable: z.boolean(),
  reason: nullable(z.string()),
});
export const RunChanges = z.strictObject({
  run_id: z.string(),
  state: ChangesState,
  // The folder is in a git repository: files it ignores are not tracked.
  git: z.boolean(),
  files: z.array(ChangedFile),
  note: nullable(z.string()),
  undone_at: nullable(z.string()),
});
// What undo (or redo) would do to one file now.
export const FileAction = z.enum(["ready", "conflict", "done", "cannot"]);
export const PlannedFile = z.strictObject({
  path: z.string(),
  status: FileStatus,
  action: FileAction,
  reason: nullable(z.string()),
});
export const ChangesPreview = z.strictObject({
  run_id: z.string(),
  // The run's changes were undone: the action is redo.
  redo: z.boolean(),
  files: z.array(PlannedFile),
  diff: WorktreeDiff,
  // Later runs in the same folder that changed some of the same files.
  later_runs: z.array(z.string()),
});
export const UndoOutcome = z.strictObject({
  redo: z.boolean(),
  restored: z.array(z.string()),
  skipped: z.array(PlannedFile),
  changes: RunChanges,
});

// `cancelled`: the user declined a native confirmation; nothing was changed.
export const CmdErrorKind = z.enum(["not_found", "invalid", "not_allowed", "conflict", "internal", "cancelled"]);
export const CmdError = z.strictObject({ kind: CmdErrorKind, message: z.string() });
export const StartupError = z.strictObject({
  message: z.string(),
  log_dir: z.string(),
  backup: z.string(),
  // The version Go back installs after a failed update; null when there is none.
  go_back: nullable(z.string()),
});

/// What an install is for: a new version, the same one again, or the one before the update.
export const Purpose = z.enum(["update", "repair", "go_back"]);

/// What the update strip shows (apps/dots-app/src/update.rs).
export const UpdateNote = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("none") }),
  z.strictObject({
    state: z.literal("ready"),
    version: z.string(),
    working: z.array(z.string()),
    error: nullable(z.string()),
  }),
  z.strictObject({
    state: z.literal("waiting"),
    version: z.string(),
    waiting_for: z.array(z.string()),
    purpose: Purpose,
  }),
  z.strictObject({ state: z.literal("installing"), version: z.string(), purpose: Purpose }),
  z.strictObject({ state: z.literal("failed"), error: z.string() }),
  // The new version did not start properly; back_to is the version Go back installs.
  z.strictObject({
    state: z.literal("unhealthy"),
    version: z.string(),
    back_to: nullable(z.string()),
  }),
  z.strictObject({
    state: z.literal("withdrawn"),
    version: z.string(),
    back_to: nullable(z.string()),
  }),
  z.strictObject({ state: z.literal("updated_itself"), version: z.string(), at: z.string() }),
]);

/// Settings › Updates (updates UI spec section 4.1).
export const UpdateStatus = z.strictObject({
  version: z.string(),
  checks_on: z.boolean(),
  checked_at: nullable(z.string()),
  ready: nullable(z.string()),
  last_error: nullable(z.string()),
  go_back: nullable(z.string()),
  auto_install: z.boolean(),
  publisher: z.boolean(),
  // Why the last install, repair or go back did not happen.
  install_error: nullable(z.string()),
});

/// Whether this Dots publishes (updates UI spec section 5.1).
export const PublisherState = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("none") }),
  z.strictObject({ state: z.literal("checking") }),
  z.strictObject({ state: z.literal("publisher"), login: z.string() }),
  z.strictObject({ state: z.literal("refused"), reason: z.string() }),
]);
export const PublisherStatus = z.strictObject({
  token: nullable(z.string()),
  state: PublisherState,
});
export const PullOpened = z.strictObject({ number: z.number().int(), url: z.string() });

/// The Releases page (updates UI spec section 5).
export const Setup = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("done") }),
  z.strictObject({ state: z.literal("needed") }),
  // The secrets are in; the pull request with the public key is what is left.
  z.strictObject({ state: z.literal("key_pending") }),
  z.strictObject({
    state: z.literal("half_done"),
    secrets: z.number().int(),
    pubkey: z.boolean(),
  }),
]);
export const MergedPull = z.strictObject({ number: z.number().int(), title: z.string() });
export const ReleaseInfo = z.strictObject({
  id: z.number().int(),
  tag: z.string(),
  name: z.string(),
  body: z.string(),
  prerelease: z.boolean(),
  draft: z.boolean(),
  url: z.string(),
  published_at: nullable(z.string()),
});
export const JobInfo = z.strictObject({
  name: z.string(),
  status: z.string(),
  conclusion: nullable(z.string()),
  steps: z.array(z.tuple([z.string(), z.string(), nullable(z.string())])),
});
export const RunInfo = z.strictObject({
  id: z.number().int(),
  status: z.string(),
  conclusion: nullable(z.string()),
  url: z.string(),
  jobs: z.array(JobInfo),
});
export const Stage = z.discriminatedUnion("stage", [
  z.strictObject({ stage: z.literal("waiting") }),
  z.strictObject({ stage: z.literal("testing") }),
  z.strictObject({ stage: z.literal("building") }),
  z.strictObject({ stage: z.literal("signing") }),
  z.strictObject({ stage: z.literal("published") }),
  z.strictObject({ stage: z.literal("failed"), step: z.string() }),
]);
export const Trial = z.strictObject({
  version: z.string(),
  rc: z.number().int(),
  tag: z.string(),
  release: nullable(ReleaseInfo),
  run: nullable(RunInfo),
  stage: Stage,
  newer_on_master: z.number().int(),
  notes: z.string(),
});
export const Promotion = z.strictObject({
  version: z.string(),
  tag: z.string(),
  run: nullable(RunInfo),
  stage: Stage,
});
export const PageState = z.strictObject({
  setup: Setup,
  live: nullable(ReleaseInfo),
  trial: nullable(Trial),
  promotion: nullable(Promotion),
  changes: z.array(MergedPull),
  suggested: z.string(),
  // Each version's next trial number.
  next_rcs: z.record(z.string(), z.number().int()),
});

/// What "Check for updates" found.
export const CheckOutcome = z.discriminatedUnion("state", [
  z.strictObject({ state: z.literal("off") }),
  z.strictObject({ state: z.literal("up_to_date") }),
  z.strictObject({ state: z.literal("ready"), version: z.string() }),
  z.strictObject({ state: z.literal("failed"), error: z.string() }),
]);

/// A version's notes ("What's new").
export const ReleaseNotes = z.strictObject({
  version: z.string(),
  body: z.string(),
  url: z.string(),
});

/// Validation limits of the core that the dot editor and Settings mirror, and the attempts a
/// scheduled occurrence has at most, which the Dots list and the run view name. The contract
/// test checks them against the Rust constants.
export const LIMITS = {
  max_timeout_secs: 604800,
  min_quiet_limit_secs: 60,
  max_quiet_limit_secs: 86400,
  max_approval_wait_secs: 280,
  max_concurrent_runs: 16,
  max_schedule_attempts: 6,
  max_global_instructions: 32768,
  max_memories: 200,
  max_memory_text: 500,
  max_core_memory_text: 160,
  max_project_memories: 300,
  max_watcher_name: 80,
  max_make_per_run: 10,
  max_make_total: 50,
  min_cap_usd: 0.01,
  max_cap_usd: 100000,
  max_cap_tokens: 10000000000,
  spend_warn_at: 0.8,
  context_min_pct: 10,
  context_max_pct: 95,
} as const;

/// The person's answer for a topic's context (context rules spec section 6).
export const ContextChoice = z.enum(["compact", "fresh", "keep_going"]);
export type ContextChoice = z.infer<typeof ContextChoice>;

/// A topic's context meter and its "start fresh?" question.
export const ThreadContext = z.strictObject({
  root_run_id: z.string(),
  fill: nullable(z.number().int()),
  window: z.number().int(),
  rules: ContextRules,
  keep_going: z.boolean(),
  request: nullable(z.enum(["compact", "fresh"])),
  asks_fresh: z.boolean(),
});
export type ThreadContext = z.infer<typeof ThreadContext>;

/// A compaction or fresh start of a run's session.
export const ContextEvent = z.strictObject({
  id: z.string(),
  run_id: z.string(),
  dot_id: z.string(),
  root_run_id: z.string(),
  kind: z.enum(["compact", "clear"]),
  trigger: z.enum(["auto", "manual"]),
  fill_before: z.number().int(),
  // Unknown for a fresh start until its first turn.
  fill_after: nullable(z.number().int()),
  // The session compacted, or the one a fresh start left.
  from_session: nullable(z.string()),
  // What Dots' extra CLI call used (in and out); null for the CLI's own compaction.
  tokens: nullable(z.number().int()),
  // False for a compaction that failed or left the session over the compact threshold.
  ok: z.boolean(),
  at: z.string(),
});
export type ContextEvent = z.infer<typeof ContextEvent>;

/// A run's compactions and fresh starts, with its dot's totals and rules.
export const RunContextReport = z.strictObject({
  events: z.array(ContextEvent),
  dot_compactions: z.number().int(),
  dot_clears: z.number().int(),
  rules: ContextRules,
});
export type RunContextReport = z.infer<typeof RunContextReport>;

export type EngineKind = z.infer<typeof EngineKind>;
export type LimitReading = z.infer<typeof LimitReading>;
export type LimitsState = z.infer<typeof LimitsState>;
export type HoldChange = z.infer<typeof HoldChange>;
export type UsagePeriod = z.infer<typeof UsagePeriod>;
export type UsageSummary = z.infer<typeof UsageSummary>;
export type OpenDotUsage = z.infer<typeof OpenDotUsage>;
export type UsageRow = z.infer<typeof UsageRow>;
export type UsageRun = z.infer<typeof UsageRun>;
export type ClaudeTotals = z.infer<typeof ClaudeTotals>;
export type ClaudeProject = z.infer<typeof ClaudeProject>;
export type ClaudeBlock = z.infer<typeof ClaudeBlock>;
export type ClaudeUsage = z.infer<typeof ClaudeUsage>;
export type ClaudeScan = z.infer<typeof ClaudeScan>;
export type HoldReason = z.infer<typeof HoldReason>;
export type HeldRun = z.infer<typeof HeldRun>;
export type WorkspaceMode = z.infer<typeof WorkspaceMode>;
export type TriggerKind = z.infer<typeof TriggerKind>;
export type RunStatus = z.infer<typeof RunStatus>;
export type ApprovalStatus = z.infer<typeof ApprovalStatus>;
export type ApplyState = z.infer<typeof ApplyState>;
export type Action = z.infer<typeof Action>;
export type Preset = z.infer<typeof Preset>;
export type FileStatus = z.infer<typeof FileStatus>;
export type ScheduleStatus = z.infer<typeof ScheduleStatus>;
export type LibraryKind = z.infer<typeof LibraryKind>;
export type CatalogStatus = z.infer<typeof CatalogStatus>;
export type Rule = z.infer<typeof Rule>;
export type Policy = z.infer<typeof Policy>;
export type Weekday = z.infer<typeof Weekday>;
export type ScheduleRule = z.infer<typeof ScheduleRule>;
export type Until = z.infer<typeof Until>;
export type Schedule = z.infer<typeof Schedule>;
export type Uses = z.infer<typeof Uses>;
export type DotSpec = z.infer<typeof DotSpec>;
export type Dot = z.infer<typeof Dot>;
export type Run = z.infer<typeof Run>;
export type ResultCheck = z.infer<typeof ResultCheck>;
export type RunEventRecord = z.infer<typeof RunEventRecord>;
export type RunEventData = z.infer<typeof RunEventData>;
export type Approval = z.infer<typeof Approval>;
export type RuleCandidate = z.infer<typeof RuleCandidate>;
export type ApprovalGuard = z.infer<typeof ApprovalGuard>;
export type RuntimeEvent = z.infer<typeof RuntimeEvent>;
export type ClaudeStatus = z.infer<typeof ClaudeStatus>;
export type Status = z.infer<typeof Status>;
export type Settings = z.infer<typeof Settings>;
export type SettingsSaved = z.infer<typeof SettingsSaved>;
export type BrowserStatus = z.infer<typeof BrowserStatus>;
export type ManagedPolicy = z.infer<typeof ManagedPolicy>;
export type ConflictKind = z.infer<typeof ConflictKind>;
export type ManagedConflict = z.infer<typeof ManagedConflict>;
export type ManagedCheck = z.infer<typeof ManagedCheck>;
export type ScheduleView = z.infer<typeof ScheduleView>;
export type ScheduleSkip = z.infer<typeof ScheduleSkip>;
export type ScheduledStatus = z.infer<typeof ScheduledStatus>;
export type ScheduledWait = z.infer<typeof ScheduledWait>;
export type ScheduledMessage = z.infer<typeof ScheduledMessage>;
export type DotOverview = z.infer<typeof DotOverview>;
export type PendingApproval = z.infer<typeof PendingApproval>;
export type ReviewRun = z.infer<typeof ReviewRun>;
export type NeedsAttention = z.infer<typeof NeedsAttention>;
export type DotRef = z.infer<typeof DotRef>;
export type ToolsChanged = z.infer<typeof ToolsChanged>;
export type Inbox = z.infer<typeof Inbox>;
export type InboxKind = z.infer<typeof InboxKind>;
export type InboxKey = z.infer<typeof InboxKey>;
export type InboxMark = z.infer<typeof InboxMark>;
export type UndeliveredMessage = z.infer<typeof UndeliveredMessage>;
export type InstructionProposal = z.infer<typeof InstructionProposal>;
export type PendingInstructions = z.infer<typeof PendingInstructions>;
export type McpServerConfig = z.infer<typeof McpServerConfig>;
export type SkillConfig = z.infer<typeof SkillConfig>;
export type PluginConfig = z.infer<typeof PluginConfig>;
export type LibraryConfig = z.infer<typeof LibraryConfig>;
export type LibraryItem = z.infer<typeof LibraryItem>;
// An installed app as the Apps screen lists it.
export const AppRow = z.strictObject({
  item: LibraryItem,
  // The names of the dots that use it.
  dots: z.array(z.string()),
  // Why its code cannot be read: it is left out of runs until it can.
  error: nullable(z.string()),
  // The tools its screen may call; none while its code cannot be read.
  tools: z.array(ToolSummary),
  // What it asks to reach outside its data: "start_dots" for "Can start dots".
  permissions: z.array(Permission),
});
export type AppRow = z.infer<typeof AppRow>;
// Data a removed app kept (app library spec section 10).
export const KeptData = z.strictObject({
  id: z.string(),
  name: z.string(),
  title: z.string(),
  removed_at: z.string(),
  bytes: z.number(),
});
export type KeptData = z.infer<typeof KeptData>;
// An app that comes with Dots and is not installed: "Install Projects", with the kept data it
// may start on (app library spec section 8).
export const BundledOffer = z.strictObject({
  name: z.string(),
  title: z.string(),
  description: z.string(),
  kept: nullable(KeptOffer),
});
export type BundledOffer = z.infer<typeof BundledOffer>;
// Where a run an app started is: the dot's conversation at the topic's root.
export const RunLink = z.strictObject({
  dot_id: z.string(),
  root_run_id: z.string(),
});
export type RunLink = z.infer<typeof RunLink>;
export type AppFile = z.infer<typeof AppFile>;
export type AppCall = z.infer<typeof AppCall>;
export type AppProposal = z.infer<typeof AppProposal>;
export type ProposalDecision = z.infer<typeof ProposalDecision>;
export type McpTool = z.infer<typeof McpTool>;
export type McpCatalog = z.infer<typeof McpCatalog>;
export type SkillDetail = z.infer<typeof SkillDetail>;
export type PluginDetail = z.infer<typeof PluginDetail>;
export type LibraryEntry = z.infer<typeof LibraryEntry>;
export type EntrySource = z.infer<typeof EntrySource>;
export type ContextConfig = z.infer<typeof ContextConfig>;
export type AppConfig = z.infer<typeof AppConfig>;
export type AppOrigin = z.infer<typeof AppOrigin>;
export type ContextDocuments = z.infer<typeof ContextDocuments>;
export type McpProbe = z.infer<typeof McpProbe>;
export type ScannedSkill = z.infer<typeof ScannedSkill>;
export type DraftRequest = z.infer<typeof DraftRequest>;
export type SetupRound = z.infer<typeof SetupRound>;
export type SetupProposal = z.infer<typeof SetupProposal>;
export type SetupRequest = z.infer<typeof SetupRequest>;
export type SetupAnswer = z.infer<typeof SetupAnswer>;
export type SetupApplied = z.infer<typeof SetupApplied>;
export type DraftSummary = z.infer<typeof DraftSummary>;
export type InstalledPlugin = z.infer<typeof InstalledPlugin>;
export type AgentSourceKind = z.infer<typeof AgentSourceKind>;
export type ScannedAgent = z.infer<typeof ScannedAgent>;
export type AgentImport = z.infer<typeof AgentImport>;
export type Kit = z.infer<typeof Kit>;
export type KitContext = z.infer<typeof KitContext>;
export type KitVariable = z.infer<typeof KitVariable>;
export type KitLeak = z.infer<typeof KitLeak>;
export type KitDraft = z.infer<typeof KitDraft>;
export type KitSaved = z.infer<typeof KitSaved>;
export type KitOffer = z.infer<typeof KitOffer>;
export type KitItemNote = z.infer<typeof KitItemNote>;
export type KitInstalled = z.infer<typeof KitInstalled>;
// What an admin picked for a kit: Library items by name, sols by id.
export type KitPick = { name: string; required: boolean };
export type KitPicks = {
  org_id: string;
  skills: KitPick[];
  plugins: (KitPick & { repo: { source: string; commit: string } | null })[];
  apps: KitPick[];
  context: KitContext[];
  env: KitVariable[];
  sols: string[];
  // The names of this PC the admin lets through, each as the draft showed it.
  allowed: { place: string; kind: KitLeak["kind"]; shown: string }[];
};
// The person's yes to a kit they were shown.
export type KitAnswer = {
  hash: string;
  signer_key: string;
  trust_signer: boolean;
  run: string[];
};
export type EnvVariable = z.infer<typeof EnvVariable>;
export type EntryKind = z.infer<typeof EntryKind>;
export type EnvEntry = z.infer<typeof EnvEntry>;
export type ScopedCatalog = z.infer<typeof ScopedCatalog>;
export type SourceCreds = z.infer<typeof SourceCreds>;
export type Identity = z.infer<typeof Identity>;
export type CurrentScope = z.infer<typeof CurrentScope>;
export type OrgSummary = z.infer<typeof OrgSummary>;
export type Role = z.infer<typeof Role>;
export type BaoAuth = z.infer<typeof BaoAuth>;
export type JoinPreview = z.infer<typeof JoinPreview>;
export type MembersView = z.infer<typeof MembersView>;
export type MemberView = z.infer<typeof MemberView>;
export type InviteView = z.infer<typeof InviteView>;
export type DraftView = z.infer<typeof DraftView>;
export type CreatedInvite = z.infer<typeof CreatedInvite>;
export type RequestPreview = z.infer<typeof RequestPreview>;
export type RosterEdit = z.infer<typeof RosterEdit>;
export type WorkspaceView = z.infer<typeof WorkspaceView>;
export type Refusals = z.infer<typeof Refusals>;
export type ApiKeyView = z.infer<typeof ApiKeyView>;
export type PhoneStatus = z.infer<typeof PhoneStatus>;
export type PairingView = z.infer<typeof PairingView>;
export type PhoneDevice = z.infer<typeof PhoneDevice>;
export type PhoneAction = z.infer<typeof PhoneAction>;
export type DotAccess = z.infer<typeof DotAccess>;
export type WorkspaceRole = z.infer<typeof WorkspaceRole>;
export type EditOutcome = z.infer<typeof EditOutcome>;
export type GitAction = z.infer<typeof GitAction>;
export type GuardRole = z.infer<typeof GuardRole>;
export type Guardrails = z.infer<typeof Guardrails>;
export type GuardrailsView = z.infer<typeof GuardrailsView>;
export type RolePermission = z.infer<typeof RolePermission>;
export type RoleRow = z.infer<typeof RoleRow>;
export type PolicyCeiling = z.infer<typeof PolicyCeiling>;
export type ApprovalGuardrail = z.infer<typeof ApprovalGuardrail>;
export type OrgEntry = z.infer<typeof OrgEntry>;
export type AuditEvent = z.infer<typeof AuditEvent>;
export type HistoryRow = z.infer<typeof HistoryRow>;
export type AuditView = z.infer<typeof AuditView>;
export type PersonalMode = z.infer<typeof PersonalMode>;
export type UseRules = z.infer<typeof UseRules>;
export type GrantState = z.infer<typeof GrantState>;
export type ValueSource = z.infer<typeof ValueSource>;
export type GrantStatus = z.infer<typeof GrantStatus>;
export type FileDiff = z.infer<typeof FileDiff>;
export type WorktreeDiff = z.infer<typeof WorktreeDiff>;
export type ChangedFile = z.infer<typeof ChangedFile>;
export type RunChanges = z.infer<typeof RunChanges>;
export type FileAction = z.infer<typeof FileAction>;
export type PlannedFile = z.infer<typeof PlannedFile>;
export type ChangesPreview = z.infer<typeof ChangesPreview>;
export type UndoOutcome = z.infer<typeof UndoOutcome>;
export type CmdErrorKind = z.infer<typeof CmdErrorKind>;
export type CmdError = z.infer<typeof CmdError>;
export type StartupError = z.infer<typeof StartupError>;
export type MessageKind = z.infer<typeof MessageKind>;
export type FollowUpStatus = z.infer<typeof FollowUpStatus>;
export type Message = z.infer<typeof Message>;
export type FollowUp = z.infer<typeof FollowUp>;
export type MemorySource = z.infer<typeof MemorySource>;
export type MemoryKind = z.infer<typeof MemoryKind>;
export type MemoryScope = z.infer<typeof MemoryScope>;
export type Memory = z.infer<typeof Memory>;
export type ProjectMemories = z.infer<typeof ProjectMemories>;
export type Intent = z.infer<typeof Intent>;
export type IntentsView = z.infer<typeof IntentsView>;
export type IntentFields = z.infer<typeof IntentFields>;
export type SearchKind = z.infer<typeof SearchKind>;
export type SearchQuery = z.infer<typeof SearchQuery>;
export type SearchTarget = z.infer<typeof SearchTarget>;
export type SearchHit = z.infer<typeof SearchHit>;
export type WatcherKind = z.infer<typeof WatcherKind>;
export type PausedReason = z.infer<typeof PausedReason>;
export type FolderEvent = z.infer<typeof FolderEvent>;
export type GithubEvent = z.infer<typeof GithubEvent>;
export type FolderConfig = z.infer<typeof FolderConfig>;
export type EmailConfig = z.infer<typeof EmailConfig>;
export type GithubConfig = z.infer<typeof GithubConfig>;
export type WatcherConfig = z.infer<typeof WatcherConfig>;
export type WatchDay = z.infer<typeof WatchDay>;
export type WatchHours = z.infer<typeof WatchHours>;
export type Watcher = z.infer<typeof Watcher>;
export type PausedWatcher = z.infer<typeof PausedWatcher>;
export type UpdateNote = z.infer<typeof UpdateNote>;
export type UpdateStatus = z.infer<typeof UpdateStatus>;
export type CheckOutcome = z.infer<typeof CheckOutcome>;
export type ReleaseNotes = z.infer<typeof ReleaseNotes>;
export type PublisherStatus = z.infer<typeof PublisherStatus>;
export type PageState = z.infer<typeof PageState>;
export type Stage = z.infer<typeof Stage>;
export type Trial = z.infer<typeof Trial>;

// Connectors (connectors spec §3, §6): the apps Dots connects with a key or a sign-in. An entry
// never holds a value, a token or a grant.
export const ConnectorState = z.enum([
  "not_connected",
  "connected",
  "needs_sign_in",
  "error",
  "name_taken",
  "coming_soon",
]);
export const AuthKind = z.enum(["key", "oauth", "coming_soon"]);
export const Trust = z.enum(["official", "community"]);
export const Category = z.enum(["communication", "work", "developer", "search", "files", "business"]);
export const ServerTemplate = z.discriminatedUnion("transport", [
  z.strictObject({ transport: z.literal("http"), url: z.string(), bearer: nullable(z.string()) }),
  z.strictObject({
    transport: z.literal("stdio"),
    command: z.string(),
    args: z.array(z.string()),
    env: z.record(z.string(), z.string()),
  }),
]);
export const RuntimeNeed = z.strictObject({
  name: z.string(),
  command: z.string(),
  min_major: z.number().int(),
  download_url: z.string(),
});
export const FieldFormat = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("any") }),
  z.strictObject({ kind: z.literal("prefix"), prefixes: z.array(z.string()) }),
  z.strictObject({ kind: z.literal("email") }),
  z.strictObject({ kind: z.literal("letters"), length: z.number().int() }),
]);
export const KeyField = z.strictObject({
  key: z.string(),
  label: z.string(),
  variable: z.string(),
  secret: z.boolean(),
  placeholder: z.string(),
  hint: z.string(),
  format: FieldFormat,
  strip_spaces: z.boolean(),
});
export const ConnectorEntry = z.strictObject({
  id: z.string(),
  name: z.string(),
  description: z.string(),
  category: Category,
  icon: z.string(),
  // Who makes the MCP server, and whether that is the app's own company.
  maker: z.string(),
  trust: Trust,
  source_url: z.string(),
  auth: AuthKind,
  server: nullable(ServerTemplate),
  runtime: nullable(RuntimeNeed),
  fields: z.array(KeyField),
  instructions: z.strictObject({
    steps: z.array(z.string()),
    open_url: z.string(),
    open_label: z.string(),
  }),
  abilities: z.array(z.string()),
  note: nullable(z.string()),
  state: ConnectorState,
  // The Library server of a connected connector.
  server_id: nullable(z.string()),
  used_by: z.array(DotRef),
  error: nullable(z.string()),
  tools: nullable(z.number().int()),
  catalog_status: nullable(CatalogStatus),
});
export const RuntimeCheck = z.strictObject({
  needed: nullable(RuntimeNeed),
  found: nullable(z.string()),
  ok: z.boolean(),
});
export type ConnectorState = z.infer<typeof ConnectorState>;
export type ConnectorEntry = z.infer<typeof ConnectorEntry>;
export type KeyField = z.infer<typeof KeyField>;
export type RuntimeCheck = z.infer<typeof RuntimeCheck>;

// Open Dot's voice (Open Dot design spec, step 3): the `voice` event and the voice commands
// (apps/dots-app/src/voice/events.rs).
export const VoiceState = z.enum(["off", "idle", "listening", "thinking", "speaking", "asking"]);
// What Open Dot would do, read from the real records (dots-core open_dot/act.rs).
export const Deed = z.discriminatedUnion("kind", [
  z.strictObject({
    kind: z.literal("approve"),
    approval_id: z.string(),
    dot_name: z.string(),
    tool: z.string(),
    target: z.string(),
  }),
  z.strictObject({
    kind: z.literal("deny"),
    approval_id: z.string(),
    dot_name: z.string(),
    tool: z.string(),
    target: z.string(),
  }),
  z.strictObject({ kind: z.literal("run"), dot_id: z.string(), dot_name: z.string() }),
  z.strictObject({
    kind: z.literal("answer"),
    message_id: z.string(),
    dot_name: z.string(),
    text: z.string(),
  }),
  z.strictObject({ kind: z.literal("command"), command: z.string(), why: z.string() }),
  z.strictObject({
    kind: z.literal("send"),
    dot_id: z.string(),
    dot_name: z.string(),
    text: z.string(),
    topic_root: nullable(z.string()),
  }),
]);
// Where Open Dot takes the person.
export const OpenTarget = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("dot"), dot_id: z.string() }),
  z.strictObject({ kind: z.literal("approval"), approval_id: z.string() }),
  z.strictObject({ kind: z.literal("inbox") }),
  z.strictObject({ kind: z.literal("settings") }),
  z.strictObject({ kind: z.literal("usage") }),
  z.strictObject({ kind: z.literal("home") }),
  z.strictObject({ kind: z.literal("connectors") }),
  z.strictObject({ kind: z.literal("apps") }),
  z.strictObject({ kind: z.literal("library") }),
  z.strictObject({ kind: z.literal("teams") }),
  z.strictObject({ kind: z.literal("intents") }),
]);
// What Open Dot shows beside its words.
export const OpenDotCard = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("proposal"), proposal: SetupProposal }),
  z.strictObject({ kind: z.literal("confirm"), deed: Deed }),
  z.strictObject({ kind: z.literal("list"), title: z.string(), lines: z.array(z.string()) }),
]);
export const VoiceStatus = z.strictObject({
  enabled: z.boolean(),
  installed: z.boolean(),
  downloading: z.boolean(),
  // The session is built and running.
  ready: z.boolean(),
  state: VoiceState,
  mic_open: z.boolean(),
  // The speech files' size in all.
  download_bytes: z.number().int(),
  hotkey_error: nullable(z.string()),
  trouble: nullable(z.string()),
});
export const VoiceEvent = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("state"), state: VoiceState, mic_open: z.boolean() }),
  z.strictObject({ kind: z.literal("level"), mic: z.number(), voice: z.number() }),
  z.strictObject({ kind: z.literal("hearing"), text: z.string() }),
  z.strictObject({ kind: z.literal("heard"), text: z.string() }),
  z.strictObject({ kind: z.literal("saying"), text: z.string() }),
  // What Open Sage is doing now, in a few words: shown, never said.
  z.strictObject({ kind: z.literal("step"), text: z.string() }),
  // `seq` names the question (1, 2, 3, ... per app run, far below 2^53): a pick sends it back.
  z.strictObject({
    kind: z.literal("ask"),
    question: z.string(),
    options: z.array(z.string()),
    seq: z.number().int(),
  }),
  z.strictObject({ kind: z.literal("card"), card: OpenDotCard }),
  z.strictObject({ kind: z.literal("open"), target: OpenTarget }),
  z.strictObject({ kind: z.literal("cleared") }),
  z.strictObject({ kind: z.literal("woke") }),
  // A voice setup is recording this take: the person says "Hey Sage" now.
  z.strictObject({
    kind: z.literal("setting_up"),
    take: z.number().int(),
    of: z.number().int(),
  }),
  z.strictObject({ kind: z.literal("trouble"), message: z.string() }),
  z.strictObject({
    kind: z.literal("download"),
    done_bytes: z.number().int(),
    total_bytes: z.number().int(),
  }),
  z.strictObject({ kind: z.literal("status"), status: VoiceStatus }),
]);
// What Open Sage has learned about the person (dots-core open_dot/memory.rs).
export const VoiceMemory = z.strictObject({
  learning: z.boolean(),
  notes: z.array(z.string()),
});
// What a voice setup found (apps/dots-app voice/events.rs).
export const VoiceSetup = z.strictObject({
  takes: z.number().int(),
  heard: z.number().int(),
  faint: z.boolean(),
  message: z.string(),
});
export const VoiceDevice = z.strictObject({
  id: z.string(),
  name: z.string(),
  default: z.boolean(),
});
export const VoiceDevices = z.strictObject({
  microphones: z.array(VoiceDevice),
  speakers: z.array(VoiceDevice),
});
// What the person is looking at, for Open Dot (dots-core open_dot/picture.rs).
export const View = z.strictObject({
  account: z.string(),
  workspace: z.string(),
  screen: z.string(),
  dot_id: nullable(z.string()),
  topic_root: nullable(z.string()),
});
export type VoiceState = z.infer<typeof VoiceState>;
export type Deed = z.infer<typeof Deed>;
export type OpenTarget = z.infer<typeof OpenTarget>;
export type OpenDotCard = z.infer<typeof OpenDotCard>;
export type VoiceStatus = z.infer<typeof VoiceStatus>;
export type VoiceEvent = z.infer<typeof VoiceEvent>;
export type VoiceDevice = z.infer<typeof VoiceDevice>;
export type VoiceDevices = z.infer<typeof VoiceDevices>;
export type VoiceSetup = z.infer<typeof VoiceSetup>;
export type VoiceMemory = z.infer<typeof VoiceMemory>;
export type View = z.infer<typeof View>;
