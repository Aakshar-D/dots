import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { FilePlus, FolderPlus, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";

import { commands } from "@/api/commands";
import type { AgentImport, ScannedAgent } from "@/api/types";
import { ErrorNote } from "@/components/ErrorNote";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { errorMessage } from "@/lib/notify";
import { invalidateDots, keys } from "@/lib/query";
import { PERSONAL, useCurrentScope } from "@/lib/scope";

/// Where an agent lives, as its group's heading says it.
function groupOf(agent: ScannedAgent): string {
  if (agent.source === "project") return `Project ${agent.project ?? ""}`;
  if (agent.source === "plugin") return `Plugin ${agent.plugin ?? ""}`;
  if (agent.source === "picked") return `From ${agent.project ?? ""}`;
  return "Your agents";
}

/// The agents in groups: the user's first, then each project, each plugin and each place the
/// person added, as the scan found them.
function grouped(agents: ScannedAgent[]): [string, ScannedAgent[]][] {
  const groups = new Map<string, ScannedAgent[]>();
  for (const agent of agents) {
    const name = groupOf(agent);
    groups.set(name, [...(groups.get(name) ?? []), agent]);
  }
  return [...groups];
}

/// What the agent's dot would run with: its model and its tools. A sol saved as a file brings
/// its own permissions, so no tools are listed for it.
function summary(agent: ScannedAgent): string {
  const model = agent.model && agent.model !== "inherit" ? agent.model : "default";
  if (agent.format === "sol") return `Model ${model} · A sol saved from Sage`;
  const tools = !agent.tools
    ? "All tools"
    : agent.tools.length === 0
      ? "No tools listed"
      : `Tools ${agent.tools.join(", ")}`;
  return `Model ${model} · ${tools}`;
}

/// Lists the Claude Code agents on this PC (import agents spec section 6), and the agents and
/// saved sols of the folders and files the person adds (section 9: another project, another
/// app's agents), and makes dots of the ones the person ticks, in the account and workspace in
/// view.
export function ImportAgentsDialog({ onClose }: { onClose: () => void }) {
  const qc = useQueryClient();
  const scope = useCurrentScope();
  // The folders and files the person added; the scan reads them with the usual places.
  const [places, setPlaces] = useState<string[]>([]);
  const scan = useQuery({
    queryKey: [...keys.claudeAgents, places],
    queryFn: () => commands.scanClaudeAgents(places),
    // The list stays while a place just added is read.
    placeholderData: keepPreviousData,
  });
  // Untouched agents follow the default: ticked unless they are a dot already.
  const [picked, setPicked] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [result, setResult] = useState<AgentImport>();

  const agents = scan.data ?? [];
  const ticked = (agent: ScannedAgent) =>
    agent.error === null && (picked[agent.path] ?? !agent.already_imported);
  const chosen = agents.filter(ticked).map((agent) => agent.path);
  // What is shown is not yet what the added places give: nothing is imported meanwhile.
  const reading = scan.isPlaceholderData;

  function add(more: string[]) {
    setPlaces((now) => [...now, ...more.filter((place) => !now.includes(place))]);
  }

  async function addFolder() {
    try {
      const folder = await open({
        directory: true,
        title: "A project folder, or a folder of agents",
      });
      if (typeof folder === "string") add([folder]);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  async function addFiles() {
    try {
      const files = await open({
        multiple: true,
        title: "Agent files, or sols saved from Sage",
        filters: [{ name: "Agents and sols", extensions: ["md", "json"] }],
      });
      if (typeof files === "string") add([files]);
      else if (Array.isArray(files)) add(files);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  async function importChosen() {
    setBusy(true);
    setError(undefined);
    try {
      const orgId = scope && scope.account !== PERSONAL ? scope.account : null;
      const done = await commands.importClaudeAgents(
        chosen,
        places,
        orgId,
        scope?.workspace ?? null,
      );
      setResult(done);
      // What was sent stays unticked: the scan still shows it as not imported until it is
      // read again, and importing it twice would make a second dot.
      setPicked((now) => ({ ...now, ...Object.fromEntries(chosen.map((path) => [path, false])) }));
      const made = done.created.length;
      if (made > 0) toast.success(made === 1 ? "1 sol made" : `${made} sols made`);
      invalidateDots(qc);
      await qc.invalidateQueries({ queryKey: keys.claudeAgents });
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Import agents</DialogTitle>
          <DialogDescription>
            Your Claude Code agents are listed for you. Add a folder or files to bring in agents
            from another project or another app, or sols saved from Sage. Each one you pick
            becomes a sol with its prompt, model and tools. Risky tools ask before each use.
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="outline" onClick={() => void addFolder()}>
            <FolderPlus aria-hidden /> Add a folder
          </Button>
          <Button size="sm" variant="outline" onClick={() => void addFiles()}>
            <FilePlus aria-hidden /> Add files
          </Button>
        </div>
        {places.length > 0 && (
          <ul aria-label="Added places" className="flex flex-col gap-1 text-xs">
            {places.map((place) => {
              // A file listed under another place (it was found there first) still counts.
              const found = agents.filter(
                (agent) => agent.project === place || agent.path.startsWith(place),
              ).length;
              return (
                <li key={place} className="flex items-center gap-2">
                  <span className="min-w-0 flex-1 truncate" title={place}>
                    {place}
                  </span>
                  {!reading && found === 0 && (
                    <span className="text-muted-foreground">No agents found here</span>
                  )}
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={`Remove ${place}`}
                    onClick={() => setPlaces(places.filter((other) => other !== place))}
                  >
                    <X aria-hidden />
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
        <div className="flex max-h-[60vh] flex-col gap-4 overflow-auto">
          {scan.isPending && <p className="text-sm text-muted-foreground">Looking for agents…</p>}
          {scan.isError && <ErrorNote error={scan.error} />}
          {scan.isSuccess && agents.length === 0 && places.length === 0 && (
            <p className="text-sm text-muted-foreground">
              No Claude Code agents were found in your agents folder, your sols' projects or
              your installed plugins. Add a folder or files to look elsewhere.
            </p>
          )}
          {grouped(agents).map(([name, list]) => (
            <fieldset key={name} aria-label={name} className="flex flex-col gap-2">
              <legend className="mb-1 text-xs font-medium text-muted-foreground">{name}</legend>
              {list.map((agent) => (
                <div key={agent.path} className="flex items-start gap-2 rounded-md border p-2">
                  {agent.error === null ? (
                    <input
                      type="checkbox"
                      className="mt-1"
                      aria-label={agent.name}
                      checked={ticked(agent)}
                      onChange={(e) => setPicked({ ...picked, [agent.path]: e.target.checked })}
                    />
                  ) : (
                    <span className="mt-1 w-[13px]" aria-hidden />
                  )}
                  <div className="flex min-w-0 flex-col gap-0.5 text-sm">
                    <span className="flex items-center gap-2">
                      <span className="font-medium">{agent.name}</span>
                      {agent.already_imported && (
                        <span className="text-xs text-muted-foreground">Already a sol</span>
                      )}
                    </span>
                    {agent.error !== null ? (
                      <span className="text-xs text-destructive">{agent.error}</span>
                    ) : (
                      <>
                        {agent.description && (
                          <span className="text-muted-foreground">{agent.description}</span>
                        )}
                        <span className="text-xs text-muted-foreground">{summary(agent)}</span>
                        {agent.warnings.map((warning) => (
                          <span key={warning} className="text-xs text-muted-foreground">
                            {warning}
                          </span>
                        ))}
                      </>
                    )}
                    <span className="truncate text-xs text-muted-foreground" title={agent.path}>
                      {agent.path}
                    </span>
                  </div>
                </div>
              ))}
            </fieldset>
          ))}
          {result && (
            <ul aria-label="Import result" className="flex flex-col gap-1 text-sm">
              {result.created.map((dot) => (
                <li key={dot.id}>Made {dot.name}</li>
              ))}
              {result.failed.map((failure) => (
                <li key={failure.path} className="text-destructive">
                  {failure.path}: {failure.reason}
                </li>
              ))}
            </ul>
          )}
          {error && (
            <p role="alert" className="text-sm text-destructive">
              {error}
            </p>
          )}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Close
          </Button>
          <Button
            disabled={busy || reading || chosen.length === 0}
            onClick={() => void importChosen()}
          >
            {chosen.length === 1 ? "Import 1 agent" : `Import ${chosen.length} agents`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
