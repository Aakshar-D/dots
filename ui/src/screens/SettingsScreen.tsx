import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { Plus, Trash2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Link, Navigate, NavLink, useNavigate, useParams } from "react-router";
import { toast } from "sonner";

import { CommandError, commands } from "@/api/commands";
import { LIMITS, type Settings, type Status } from "@/api/types";
import { AppearanceSetting } from "@/components/AppearanceSetting";
import { BrowserSettings } from "@/components/BrowserSettings";
import { ContextRulesFields } from "@/components/ContextMeter";
import { ErrorNote } from "@/components/ErrorNote";
import { ReportProblemDialog } from "@/components/ReportProblemDialog";
import { Field } from "@/components/Field";
import { ModelPicker, useModels, withoutAuto } from "@/components/ModelPicker";
import { isAuto } from "@/lib/auto-model";
import { Page } from "@/components/Page";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { CapInput, SpendLine, useSpendToday } from "@/components/SpendCaps";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage, notifyError } from "@/lib/notify";
import { invalidate, keys, takeStatus } from "@/lib/query";
import { contextRulesError } from "@/lib/dot-rules";
import { tokenCapError, usdCapError } from "@/lib/spend";

import { ChatGptAccount } from "./ChatGptAccount";
import { Accounts } from "./Accounts";
import { PhoneSection } from "./PhoneSection";
import { ProfileSection } from "./ProfileSection";
import { KitSection } from "@/screens/kit/KitSection";
import { UpdatesSection } from "@/screens/UpdatesSection";
import { UsageCountsSection } from "@/screens/UsageCountsSection";
import { VoiceSection } from "@/screens/VoiceSection";

type Errors = {
  port?: string;
  max?: string;
  global?: string;
  share?: string;
  quiet?: string;
  archive?: string;
  model?: string;
  phonePort?: string;
  checker?: string;
  spendDailyUsd?: string;
  spendDailyTokens?: string;
  spendMonthlyUsd?: string;
  auto?: string;
  context?: string;
};

/// The Settings tabs, in the order they are listed; each id is its URL, `/settings/<id>`.
export const TABS = [
  { id: "general", label: "General" },
  { id: "account", label: "Account" },
  { id: "instructions", label: "Instructions" },
  { id: "claude", label: "Claude" },
  { id: "runs", label: "Runs & server" },
  { id: "phone", label: "Phone" },
  { id: "voice", label: "Voice" },
  { id: "models", label: "Local models" },
  { id: "browser", label: "Browser" },
  { id: "updates", label: "Updates" },
  { id: "help", label: "Help" },
] as const;

export type TabId = (typeof TABS)[number]["id"];

const isTab = (id: string | undefined): id is TabId => TABS.some((t) => t.id === id);

/// The tab that holds the field each error is about.
const ERROR_TAB: Record<keyof Errors, TabId> = {
  port: "runs",
  max: "runs",
  quiet: "runs",
  archive: "runs",
  global: "instructions",
  share: "claude",
  model: "claude",
  phonePort: "phone",
  checker: "claude",
  spendDailyUsd: "runs",
  spendDailyTokens: "runs",
  spendMonthlyUsd: "runs",
  auto: "claude",
  context: "runs",
};

/// The sizes Auto picks from, as Settings name them (auto model spec section 3).
const TIERS = [
  { id: "small", label: "Small" },
  { id: "standard", label: "Standard" },
  { id: "large", label: "Large" },
] as const;

/// The most days the idle-topic setting takes (`settings::MAX_AUTO_ARCHIVE_DAYS`).
const MAX_AUTO_ARCHIVE_DAYS = 3650;

/// The core's words for a hold share out of bounds (usage and limits spec section 4).
const SHARE_RULE = "A share is 10 to 100%, in steps of 5.";

/// The size of `text` in UTF-8 bytes, as the core counts it.
export const utf8Bytes = (text: string) => new TextEncoder().encode(text).length;

/// What is wrong with the numbers and the global instructions, mirroring `Settings::validate`
/// in the core.
export function settingsErrors(
  draft: Pick<Settings, "port" | "max_concurrent_runs"> &
    Partial<
      Pick<
        Settings,
        | "global_instructions"
        | "hold_share_five_hour"
        | "hold_share_weekly"
        | "quiet_limit_secs"
        | "auto_archive_days"
        | "default_model"
        | "phone_port"
        | "checker_model"
        | "spend_daily_usd"
        | "spend_daily_tokens"
        | "spend_monthly_usd"
        | "auto_models"
        | "context_rules"
      >
    >,
): Errors {
  const errors: Errors = {};
  if (utf8Bytes(draft.global_instructions ?? "") > LIMITS.max_global_instructions) {
    errors.global = "The global instructions are at most 32 KB.";
  }
  const whole = (n: number, min: number, max: number) => Number.isInteger(n) && n >= min && n <= max;
  if (!whole(draft.port, 1, 65535)) errors.port = "The port must be a whole number, 1 to 65535.";
  if (!whole(draft.max_concurrent_runs, 1, LIMITS.max_concurrent_runs)) {
    errors.max = `Runs at once must be a whole number, 1 to ${LIMITS.max_concurrent_runs}.`;
  }
  const share = (n: number | undefined) => n === undefined || (whole(n, 10, 100) && n % 5 === 0);
  if (!share(draft.hold_share_five_hour) || !share(draft.hold_share_weekly)) {
    errors.share = SHARE_RULE;
  }
  const quiet = draft.quiet_limit_secs;
  if (
    quiet !== undefined &&
    !(whole(quiet, LIMITS.min_quiet_limit_secs, LIMITS.max_quiet_limit_secs) && quiet % 60 === 0)
  ) {
    errors.quiet = `The quiet limit must be a whole number of minutes, 1 to ${LIMITS.max_quiet_limit_secs / 60}.`;
  }
  const archive = draft.auto_archive_days;
  if (archive !== undefined && !whole(archive, 0, MAX_AUTO_ARCHIVE_DAYS)) {
    errors.archive = `Days must be a whole number, 0 to ${MAX_AUTO_ARCHIVE_DAYS} (0 never archives).`;
  }
  if (draft.default_model !== undefined && draft.default_model.trim() === "") {
    errors.model = "Name the model new sols start with.";
  }
  const phonePort = draft.phone_port;
  if (phonePort !== undefined) {
    if (!whole(phonePort, 1, 65535)) {
      errors.phonePort = "The phone port must be a whole number, 1 to 65535.";
    } else if (phonePort === draft.port) {
      errors.phonePort = "The phone port must differ from the local server's port.";
    }
  }
  if (draft.checker_model !== undefined && draft.checker_model.trim() === "") {
    errors.checker = "Name the model that checks results.";
  }
  const dailyUsd = usdCapError(draft.spend_daily_usd ?? null);
  if (dailyUsd) errors.spendDailyUsd = dailyUsd;
  const dailyTokens = tokenCapError(draft.spend_daily_tokens ?? null);
  if (dailyTokens) errors.spendDailyTokens = dailyTokens;
  const monthlyUsd = usdCapError(draft.spend_monthly_usd ?? null);
  if (monthlyUsd) errors.spendMonthlyUsd = monthlyUsd;
  // Mirrors `AutoModels::validate`: each size names a model, and not Auto.
  const tiers = draft.auto_models ? Object.values(draft.auto_models) : [];
  if (tiers.some((m) => m.trim() === "" || isAuto(m) || /\s/.test(m.trim()))) {
    errors.auto = "Each size needs a model ID such as haiku, sonnet or opus.";
  }
  const context = draft.context_rules && contextRulesError(draft.context_rules);
  if (context) errors.context = context;
  return errors;
}

function Section(props: { title: string; children: ReactNode }) {
  return (
    <fieldset className="flex max-w-3xl flex-col gap-3 rounded-lg border p-4">
      <legend className="px-1 text-sm font-semibold">{props.title}</legend>
      {props.children}
    </fieldset>
  );
}

/// Settings › Help: report a problem (report a problem spec §2).
function HelpSection() {
  const [reporting, setReporting] = useState(false);
  return (
    <Section title="Help">
      <p className="text-xs text-muted-foreground">
        Something not working? Make a report to send to whoever helps you with Sage. You see all
        of it before you copy or save it.
      </p>
      <div>
        <Button type="button" size="sm" variant="outline" onClick={() => setReporting(true)}>
          Report a problem
        </Button>
      </div>
      {reporting && <ReportProblemDialog open onOpenChange={setReporting} />}
    </Section>
  );
}

const numberOf = (text: string) => (text === "" ? Number.NaN : Number(text));
const shown = (n: number) => (Number.isNaN(n) ? "" : n);

/// One local endpoint: remove it, or ask it for a tool call to see that it works.
function Endpoint(props: { url: string; onRemove: () => void }) {
  const [model, setModel] = useState("");
  const test = useMutation({
    mutationFn: () => commands.testEndpoint(props.url, model.trim()),
  });
  return (
    <li aria-label={props.url} className="flex flex-col gap-1.5 rounded-md border p-2">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-mono text-xs">{props.url}</span>
        <Input
          aria-label={`Model for ${props.url}`}
          placeholder="Model to test with"
          className="w-56"
          value={model}
          onChange={(e) => setModel(e.target.value)}
        />
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={test.isPending || model.trim() === ""}
          onClick={() => test.mutate()}
        >
          {test.isPending ? "Testing…" : "Test endpoint"}
        </Button>
        <Button
          type="button"
          size="icon-sm"
          variant="ghost"
          aria-label={`Remove ${props.url}`}
          onClick={props.onRemove}
        >
          <Trash2 aria-hidden />
        </Button>
      </div>
      {test.isSuccess && (
        <p role="status" className="text-xs text-success">
          {test.data}
        </p>
      )}
      {test.isError && (
        <p role="alert" className="text-xs text-destructive">
          {errorMessage(test.error)}
        </p>
      )}
    </li>
  );
}

function Form({
  stored,
  status,
  tab,
}: {
  stored: Settings;
  status: Status | undefined;
  tab: TabId;
}) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [draft, setDraft] = useState(stored);
  const [claudePath, setClaudePath] = useState(stored.claude_path ?? "");
  const [newEndpoint, setNewEndpoint] = useState("");
  const [endpointError, setEndpointError] = useState<string>();
  const [tried, setTried] = useState(false);
  const set = (change: Partial<Settings>) => setDraft({ ...draft, ...change });
  const claudeModels = useModels("claude", null);

  const save = useMutation({
    mutationFn: commands.updateSettings,
    onSuccess: (saved) => {
      qc.setQueryData(keys.settings, saved.settings);
      // Today's spend is shown against the caps.
      invalidate(qc, keys.spend);
      // A fixed hotkey clears its error: the voice status is read again.
      invalidate(qc, keys.voice);
      // A new dot starts with the default model.
      invalidate(qc, keys.newDotSpec);
      // A token chosen for publishing is checked at once (updates UI spec section 5.1).
      commands
        .publisherCheck()
        .then((status) => qc.setQueryData(keys.publisher, status))
        .catch(() => {})
        .finally(() => invalidate(qc, keys.updateStatus));
      // The restart banner comes from the status.
      invalidate(qc, keys.status);
      toast.success(saved.restart_required ? "Saved. Restart Sage to apply." : "Saved");
    },
  });
  // Declining a native confirmation is the user's own answer, not a failure. The answer names
  // the program that was not changed.
  const cancelled = save.error instanceof CommandError && save.error.kind === "cancelled";
  const declined = cancelled && save.error?.message === "the Claude program was not changed";
  const edgeDeclined = cancelled && save.error?.message === "the Edge program was not changed";
  const pause = useMutation({
    mutationFn: commands.setSchedulesPaused,
    onSuccess: (next) => {
      takeStatus(qc, next);
      // A pause or a resume moves every schedule's next run, which the Dots list holds.
      invalidate(qc, keys.overview);
    },
    onError: notifyError,
  });
  const markTested = useMutation({
    mutationFn: commands.markClaudeTested,
    onSuccess: (next) => takeStatus(qc, next),
    onError: notifyError,
  });

  const errors = settingsErrors(draft);
  const shareBad = tried && errors.share !== undefined;
  // The quiet limit, the idle days and the caps show their errors at once; the rest after a
  // Save.
  const atOnce = (key: keyof Errors) =>
    key === "quiet" || key === "archive" || key === "context" || key.startsWith("spend");
  const shownErrors = (Object.keys(errors) as (keyof Errors)[]).filter(
    (key) => tried || atOnce(key),
  );
  const tabsWithErrors = new Set(shownErrors.map((key) => ERROR_TAB[key]));
  // What Save would send, against what is stored: edits on other tabs are easy to forget.
  // Open Dot's switch is not part of the form: `voice_enable` saves it at once, so Save sends
  // the stored value and never turns voice back off or on.
  const toSave = {
    ...draft,
    voice_enabled: stored.voice_enabled,
    claude_path: claudePath.trim() || null,
    edge_path: draft.edge_path?.trim() || null,
  };
  const unsaved =
    JSON.stringify(toSave) !==
    JSON.stringify({
      ...stored,
      claude_path: stored.claude_path?.trim() || null,
      edge_path: stored.edge_path?.trim() || null,
    });
  function submit() {
    setTried(true);
    const bad = new Set((Object.keys(errors) as (keyof Errors)[]).map((key) => ERROR_TAB[key]));
    if (bad.size > 0) {
      // An error on a tab that is not showing would go unseen: open the first such tab.
      if (!bad.has(tab)) navigate(`/settings/${TABS.find((t) => bad.has(t.id))!.id}`);
      return;
    }
    save.mutate(toSave);
  }
  function addEndpoint() {
    const url = newEndpoint.trim();
    if (!/^http:\/\/[^\s/]+/.test(url)) {
      setEndpointError("An endpoint starts with http:// and names a host.");
      return;
    }
    if (!draft.local_endpoints.includes(url)) {
      set({ local_endpoints: [...draft.local_endpoints, url] });
    }
    setNewEndpoint("");
    setEndpointError(undefined);
  }

  const claude = status?.claude;
  const managed = useQuery({ queryKey: keys.managedPolicy, queryFn: commands.managedPolicy }).data;
  const content: Record<TabId, ReactNode> = {
    general: (
      <>
        <AppearanceSetting />

        <Section title="General">
          <div className="flex items-center gap-2">
            <Switch
              id="settings-autostart"
              checked={draft.autostart}
              onCheckedChange={(autostart) => set({ autostart })}
            />
            <Label htmlFor="settings-autostart">Start Sage when I sign in</Label>
          </div>
          <div className="flex flex-col gap-1">
            <div className="flex items-center gap-2">
              <Switch
                id="settings-keep-awake"
                checked={draft.keep_awake}
                onCheckedChange={(keep_awake) => set({ keep_awake })}
              />
              <Label htmlFor="settings-keep-awake">
                Keep this PC awake while a workflow needs Sage
              </Label>
            </div>
            <p className="text-xs text-muted-foreground">
              While a workflow is on a schedule, listens for messages or waits for a time, this
              PC does not go to sleep on its own. It still sleeps when you tell it to or close
              the lid. It uses more power.
            </p>
          </div>
          <div className="flex items-center gap-2">
            <Switch
              id="settings-notify-notes"
              checked={draft.notify_on_notes}
              onCheckedChange={(notify_on_notes) => set({ notify_on_notes })}
            />
            <Label htmlFor="settings-notify-notes">Notify on sol notes</Label>
          </div>
          <p className="text-xs text-muted-foreground">Questions from sols always notify.</p>
          <div className="flex items-center gap-2">
            <Switch
              id="settings-paused"
              checked={status?.schedules_paused ?? false}
              disabled={!status || pause.isPending}
              onCheckedChange={(paused) => pause.mutate(paused)}
            />
            <Label htmlFor="settings-paused">Pause schedules and watchers</Label>
          </div>
          <p className="text-xs text-muted-foreground">
            Pausing applies at once and is not part of Save. Webhooks, "Run now" and chat still
            work while schedules and watchers are paused.
          </p>
          <Field label="Data folder" htmlFor="settings-data-dir">
            <Input
              id="settings-data-dir"
              readOnly
              className="font-mono"
              value={status?.data_dir ?? ""}
            />
          </Field>
        </Section>

        <Section title="Connectors">
          <p className="text-xs text-muted-foreground">
            Connect Gmail, GitHub, Notion and other apps so your sols can use them, with a key or a
            sign-in.
          </p>
          <div>
            <Button type="button" size="sm" variant="outline" asChild>
              <Link to="/connectors">Open Connectors</Link>
            </Button>
          </div>
        </Section>
      </>
    ),
    account: (
      <>
        <ProfileSection />

        <KitSection />

        <ChatGptAccount />

        <Accounts />
      </>
    ),
    instructions: (
      <>
        <Section title="Global instructions">
          <Field
            label="Global instructions"
            htmlFor="settings-global"
            error={tried ? errors.global : undefined}
            hint={`Every sol's first prompt starts with these. A sol can switch them off in its editor. ${utf8Bytes(draft.global_instructions)} of ${LIMITS.max_global_instructions} bytes.`}
          >
            <Textarea
              id="settings-global"
              rows={6}
              value={draft.global_instructions}
              onChange={(e) => set({ global_instructions: e.target.value })}
            />
          </Field>
        </Section>
      </>
    ),
    claude: (
      <>
        <Section title="Claude Code CLI">
          <Field
            label="Default model"
            htmlFor="settings-default-model"
            error={tried ? errors.model : undefined}
          >
            <ModelPicker
              id="settings-default-model"
              value={draft.default_model}
              onChange={(default_model) => set({ default_model })}
              options={claudeModels.options}
            />
            <p className="text-xs text-muted-foreground">
              New sols start with this model. Existing sols keep theirs; change a sol's model in
              its editor or above its conversation.
            </p>
          </Field>
          <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1 text-xs">
            <dt className="text-muted-foreground">In use</dt>
            <dd className="min-w-0 font-mono break-all">{claude?.program ?? "not found"}</dd>
            <dt className="text-muted-foreground">Version</dt>
            <dd>{claude?.version ?? "unknown"}</dd>
            <dt className="text-muted-foreground">Tested with</dt>
            <dd>{claude?.tested_version ?? ""}</dd>
            <dt className="text-muted-foreground">Company policy</dt>
            <dd className="min-w-0" data-testid="managed-policy">
              {managed === undefined
                ? ""
                : managed.path === null
                  ? "None found"
                  : (
                      <>
                        Found at <span className="font-mono break-all">{managed.path}</span>
                      </>
                    )}
              {managed?.error && <span className="block text-destructive">{managed.error}</span>}
            </dd>
          </dl>
          {claude?.mismatch && (
            <div className="flex items-center gap-3">
              <p className="flex-1 text-xs text-needs">
                This version has not been tested with Sage. If your sols run as expected, mark it
                as tested.
              </p>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={markTested.isPending}
                onClick={() => markTested.mutate()}
              >
                Mark as tested
              </Button>
            </div>
          )}
          <Field
            label="Program path"
            htmlFor="settings-claude-path"
            error={declined ? "Not saved: you declined the change of the Claude program." : undefined}
            hint="Leave empty to find claude on your PATH. A new program must be confirmed in a system dialog, and takes effect after a restart."
          >
            <Input
              id="settings-claude-path"
              className="font-mono"
              value={claudePath}
              onChange={(e) => {
                setClaudePath(e.target.value);
                // "Not saved" is about the path that was declined, not about this one.
                if (declined) save.reset();
              }}
            />
          </Field>
        </Section>

        <Section title="Result check">
          <div className="flex items-center gap-2">
            <Switch
              id="settings-check-results"
              checked={draft.check_results}
              onCheckedChange={(check_results) => set({ check_results })}
            />
            <Label htmlFor="settings-check-results">Check every result</Label>
          </div>
          <p className="text-xs text-muted-foreground">
            Before a Claude sol's answer reaches you, a quick second look checks it did what was
            asked and flags concerns. It has no tools, takes a few seconds, and its usage counts
            toward the run. Short replies, local-model sols and team workflow steps are not
            checked. A sol can turn it off in its editor.
          </p>
          <Field
            label="Checker model"
            htmlFor="settings-checker-model"
            error={tried ? errors.checker : undefined}
          >
            <ModelPicker
              id="settings-checker-model"
              value={draft.checker_model}
              onChange={(checker_model) => set({ checker_model })}
              options={claudeModels.options}
            />
            <p className="text-xs text-muted-foreground">
              Haiku is the cheapest and fast enough for a second look.
            </p>
          </Field>
        </Section>
        <Section title="Auto model">
          <p className="text-xs text-muted-foreground">
            A sol set to Auto picks a size of model for each task: small for quick checks and
            light requests, large for hard work such as building, refactoring or debugging code,
            standard for the rest. Choose the model of each size.
          </p>
          {TIERS.map((tier) => (
            <Field
              key={tier.id}
              label={tier.label}
              htmlFor={`settings-auto-${tier.id}`}
              error={tried ? errors.auto : undefined}
            >
              <ModelPicker
                id={`settings-auto-${tier.id}`}
                value={draft.auto_models[tier.id]}
                onChange={(model) => set({ auto_models: { ...draft.auto_models, [tier.id]: model } })}
                options={withoutAuto(claudeModels.options)}
              />
            </Field>
          ))}
        </Section>

        <Section title="Claude usage">
          <div className="flex items-center gap-2">
            <Switch
              id="settings-hold"
              checked={draft.hold_enabled}
              onCheckedChange={(hold_enabled) => set({ hold_enabled })}
            />
            <Label htmlFor="settings-hold">Hold background sols when Claude usage is high</Label>
          </div>
          <p className="text-xs text-muted-foreground">
            Scheduled, watcher, follow-up, webhook and API runs wait while your Claude usage is at
            or above a share; chat and Run now never wait. Usage counts your own Claude use too.
          </p>
          <div className="flex flex-wrap gap-4">
            <Field label="5-hour window share (%)" htmlFor="settings-share-five">
              <Input
                id="settings-share-five"
                type="number"
                min={10}
                max={100}
                step={5}
                className="w-28"
                aria-invalid={shareBad || undefined}
                aria-describedby={shareBad ? "settings-share-error" : undefined}
                value={shown(draft.hold_share_five_hour)}
                onChange={(e) => set({ hold_share_five_hour: numberOf(e.target.value) })}
              />
            </Field>
            <Field label="Weekly window share (%)" htmlFor="settings-share-weekly">
              <Input
                id="settings-share-weekly"
                type="number"
                min={10}
                max={100}
                step={5}
                className="w-28"
                aria-invalid={shareBad || undefined}
                aria-describedby={shareBad ? "settings-share-error" : undefined}
                value={shown(draft.hold_share_weekly)}
                onChange={(e) => set({ hold_share_weekly: numberOf(e.target.value) })}
              />
            </Field>
          </div>
          {shareBad && (
            <p id="settings-share-error" role="alert" className="text-sm text-destructive">
              {errors.share}
            </p>
          )}
        </Section>
      </>
    ),
    runs: (
      <>
        <Section title="Local server and runs">
          <Field
            label="Port"
            htmlFor="settings-port"
            error={tried ? errors.port : undefined}
            hint="Webhooks and the Claude CLI's permission prompts reach Sage on 127.0.0.1 at this port. Takes effect after a restart."
          >
            <Input
              id="settings-port"
              type="number"
              className="w-40"
              value={shown(draft.port)}
              onChange={(e) => set({ port: numberOf(e.target.value) })}
            />
          </Field>
          <Field
            label="Runs at once"
            htmlFor="settings-max"
            error={tried ? errors.max : undefined}
            hint="More runs wait in the queue. Takes effect after a restart."
          >
            <Input
              id="settings-max"
              type="number"
              className="w-40"
              value={shown(draft.max_concurrent_runs)}
              onChange={(e) => set({ max_concurrent_runs: numberOf(e.target.value) })}
            />
          </Field>
          <Field
            label="Quiet limit for every sol"
            htmlFor="settings-quiet"
            error={errors.quiet}
            hint="If a run shows no output for this many minutes, Sage asks you; at twice this long it stops the run. A sol can set its own."
          >
            <Input
              id="settings-quiet"
              type="number"
              className="w-40"
              value={shown(draft.quiet_limit_secs / 60)}
              onChange={(e) => set({ quiet_limit_secs: numberOf(e.target.value) * 60 })}
            />
          </Field>
          <Field
            label="Archive topics idle for (days)"
            htmlFor="settings-archive"
            error={errors.archive}
            hint="A topic with no messages or runs for this many days moves to History's Archived list. A sol's current topic is never archived. 0 never archives."
          >
            <Input
              id="settings-archive"
              type="number"
              className="w-40"
              value={shown(draft.auto_archive_days)}
              onChange={(e) => set({ auto_archive_days: numberOf(e.target.value) })}
            />
          </Field>
        </Section>

        <SpendingSection draft={draft} set={set} errors={errors} />

        <Section title="Context">
          <p className="text-xs text-muted-foreground">
            A conversation that goes on sends everything said so far with each message, which
            uses up your Claude plan. Sage compacts a Claude conversation (a summary takes the
            place of old messages) when it is fairly full, and starts a fresh session with a
            summary when it is very full. A sol can have its own rules.
          </p>
          <ContextRulesFields
            id="settings-context"
            value={draft.context_rules}
            onChange={(context_rules) => set({ context_rules })}
            error={errors.context}
          />
        </Section>

        <Section title="Memory">
          <div className="flex items-center gap-2">
            <Switch
              id="settings-memory-capture"
              checked={draft.memory_capture}
              onCheckedChange={(memory_capture) => set({ memory_capture })}
            />
            <Label htmlFor="settings-memory-capture">Save memories after each run</Label>
          </div>
          <p className="text-xs text-muted-foreground">
            When a run that did some work ends, Sage saves one line about it and up to three
            facts worth keeping, for the project the sol works in. One small request to the
            cheapest model does this, after the run has ended, and its usage counts toward the
            run. It reads the run's final answer, never the whole conversation. Short replies
            and failed runs are skipped, and so is a sol whose Memory permission is not allow.
          </p>
        </Section>
      </>
    ),
    phone: (
      <>
        <Section title="Answer from my phone">
          <div className="flex items-center gap-2">
            <Switch
              id="settings-phone"
              checked={draft.phone_enabled}
              onCheckedChange={(phone_enabled) => set({ phone_enabled })}
            />
            <Label htmlFor="settings-phone">Answer from my phone</Label>
          </div>
          <p className="text-xs text-muted-foreground">
            Sage serves a small page to phones you pair, showing what waits for you in the Inbox:
            approvals, questions from sols and runs waiting for usage. It listens only on this PC's
            address on your home network, never the internet, and only while this is on. Use it only
            on a network you trust, such as your home Wi-Fi.
          </p>
          <p className="text-xs text-muted-foreground">
            The first time it turns on, Windows may ask whether Sage may use the network. Allow it for
            private networks only. Turning this off closes it at once.
          </p>
          {draft.phone_enabled !== stored.phone_enabled && (
            <p role="status" className="text-xs text-needs">
              Save to {draft.phone_enabled ? "turn it on" : "turn it off"}.
            </p>
          )}
          <Field
            label="Phone port"
            htmlFor="settings-phone-port"
            error={tried ? errors.phonePort : undefined}
            hint="The port phones open; not the local server's."
          >
            <Input
              id="settings-phone-port"
              type="number"
              className="w-40"
              value={shown(draft.phone_port)}
              onChange={(e) => set({ phone_port: numberOf(e.target.value) })}
            />
          </Field>
        </Section>

        <PhoneSection stored={stored.phone_enabled} />
      </>
    ),
    voice: <VoiceSection draft={draft} set={set} />,
    models: (
      <>
        <Section title="Local endpoints">
          <p className="text-xs text-muted-foreground">
            OpenAI-compatible servers that local sols can use, such as LM Studio or Ollama. Any
            http:// host is accepted, so a model server on your network works too. Requests carry
            your sols' instructions and file contents: list only servers you trust.
          </p>
          {draft.local_endpoints.length > 0 && (
            <ul className="flex flex-col gap-2">
              {draft.local_endpoints.map((url) => (
                <Endpoint
                  key={url}
                  url={url}
                  onRemove={() =>
                    set({ local_endpoints: draft.local_endpoints.filter((u) => u !== url) })
                  }
                />
              ))}
            </ul>
          )}
          <Field label="Add an endpoint" htmlFor="settings-new-endpoint" error={endpointError}>
            <div className="flex gap-2">
              <Input
                id="settings-new-endpoint"
                className="font-mono"
                placeholder="http://127.0.0.1:1234"
                value={newEndpoint}
                onChange={(e) => setNewEndpoint(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") addEndpoint();
                }}
              />
              <Button type="button" variant="outline" onClick={addEndpoint}>
                <Plus aria-hidden /> Add
              </Button>
            </div>
          </Field>
        </Section>
      </>
    ),
    browser: (
      <>
        <Section title="Browser">
          <BrowserSettings
            edgePath={draft.edge_path ?? ""}
            declined={edgeDeclined}
            onEdgePath={(edge_path) => {
              set({ edge_path });
              // "Not saved" is about the path that was declined, not about this one.
              if (edgeDeclined) save.reset();
            }}
          />
        </Section>
      </>
    ),
    updates: (
      <>
        <UpdatesSection
          autoInstall={draft.auto_install_updates}
          onAutoInstall={(auto_install_updates) => set({ auto_install_updates })}
          publishToken={draft.publish_token}
          onPublishToken={(publish_token) => set({ publish_token })}
        />
      </>
    ),
    help: (
      <>
        <HelpSection />

        <UsageCountsSection />
      </>
    ),
  };
  return (
    <Page
      title="Settings"
      actions={
        <>
          {unsaved && (
            <span role="status" className="text-xs text-muted-foreground">
              Unsaved changes
            </span>
          )}
          <Button
            size="sm"
            disabled={
              save.isPending || (Object.keys(errors) as (keyof Errors)[]).some(atOnce)
            }
            onClick={submit}
          >
            Save
          </Button>
        </>
      }
    >
      {save.isError && !cancelled && <ErrorNote error={save.error} />}
      <div className="flex flex-col gap-6 md:flex-row">
        <nav
          aria-label="Settings sections"
          className="flex shrink-0 flex-wrap gap-1 md:w-44 md:flex-col"
        >
          {TABS.map((t) => {
            const bad = tabsWithErrors.has(t.id);
            return (
              <NavLink
                key={t.id}
                to={`/settings/${t.id}`}
                className={({ isActive }) =>
                  cn(
                    "flex items-center gap-2 rounded-md px-2.5 py-1.5 text-sm font-medium whitespace-nowrap text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
                    isActive && "bg-muted text-foreground",
                  )
                }
              >
                <span className="flex-1">{t.label}</span>
                {bad && (
                  <>
                    <span aria-hidden className="size-1.5 rounded-full bg-destructive" />
                    <span className="sr-only">has errors</span>
                  </>
                )}
              </NavLink>
            );
          })}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-4">{content[tab]}</div>
      </div>
    </Page>
  );
}

/// Caps for every dot together (spend caps design), and what today and this month spent.
function SpendingSection(props: {
  draft: Settings;
  set: (change: Partial<Settings>) => void;
  errors: Errors;
}) {
  const { draft, set, errors } = props;
  const spend = useSpendToday().data;
  return (
    <Section title="Spending caps">
      <p className="text-xs text-muted-foreground">
        When every sol together reaches a cap, new runs wait until the day (or month) ends or you
        raise the cap; a run that goes over is stopped. Your own chats can run once anyway. Days
        start at local midnight. Costs are estimates: a Claude subscription does not bill per run,
        so this is what the runs would cost on the API. Leave a field empty for no cap. A sol can
        have its own daily caps.
      </p>
      {spend && (
        <div className="flex flex-col gap-1">
          <SpendLine
            label="Today"
            spend={spend.today}
            usdCap={spend.caps.daily_usd}
            tokenCap={spend.caps.daily_tokens}
            showTokens
          />
          <SpendLine label="This month" spend={spend.month} usdCap={spend.caps.monthly_usd} />
        </div>
      )}
      <div className="flex flex-wrap gap-4">
        <CapInput
          id="settings-spend-daily-usd"
          label="Daily cost cap (USD)"
          value={draft.spend_daily_usd}
          onChange={(spend_daily_usd) => set({ spend_daily_usd })}
          error={errors.spendDailyUsd}
        />
        <CapInput
          id="settings-spend-daily-tokens"
          label="Daily token cap"
          value={draft.spend_daily_tokens}
          onChange={(spend_daily_tokens) => set({ spend_daily_tokens })}
          error={errors.spendDailyTokens}
        />
        <CapInput
          id="settings-spend-monthly-usd"
          label="Monthly cost cap (USD)"
          value={draft.spend_monthly_usd}
          onChange={(spend_monthly_usd) => set({ spend_monthly_usd })}
          error={errors.spendMonthlyUsd}
        />
      </div>
    </Section>
  );
}

export function SettingsScreen() {
  const { tab } = useParams();
  const settings = useQuery({ queryKey: keys.settings, queryFn: commands.getSettings });
  const status = useQuery({ queryKey: keys.status, queryFn: commands.status }).data;
  if (!isTab(tab)) return <Navigate to="/settings" replace />;
  if (settings.isPending) return <Page title="Settings" />;
  if (settings.isError) {
    return (
      <Page title="Settings">
        <ErrorNote error={settings.error} />
      </Page>
    );
  }
  return <Form stored={settings.data} status={status} tab={tab} />;
}
