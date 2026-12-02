import { useQuery } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { useMemo, useState } from "react";

import { commands } from "@/api/commands";
import type { KitDraft, KitLeak, KitPicks, KitSaved, LibraryEntry } from "@/api/types";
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
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/notify";
import { keys } from "@/lib/query";

const SUFFIX = ".sage-kit.json";

/// What a leak is, in the words of the list.
const LEAK: Record<KitLeak["kind"], string> = {
  secret: "what reads as a secret",
  home_folder: "a home folder of a PC",
  install_id: "this PC's install id",
  user_name: "this PC's user name",
  computer_name: "this PC's name",
  email: "your email address",
  local_path: "a folder of one PC",
  local_address: "a machine of one network",
};

type Repo = { source: string; commit: string };

/// Makes a kit (account kit spec §13): the admin ticks skills, plugins, apps and sols, writes
/// the rules everyone works under, and checks the kit. The check lists whatever would give a
/// secret or a detail of this PC away; the kit is saved only once nothing is left. The core
/// makes the kit again from the picks when it saves: this screen decides nothing.
export function MakeKitDialog({ onClose }: { onClose: () => void }) {
  const library = useQuery({ queryKey: keys.library, queryFn: commands.libraryList });
  const dots = useQuery({ queryKey: keys.dots, queryFn: commands.listDots });
  const [orgId, setOrgId] = useState("");
  const [ticked, setTicked] = useState<Record<string, boolean>>({});
  const [repos, setRepos] = useState<Record<string, Repo>>({});
  const [rules, setRules] = useState("");
  const [allowed, setAllowed] = useState<KitPicks["allowed"]>([]);
  const [draft, setDraft] = useState<KitDraft>();
  // The picks the draft was made from: a change after it makes the draft stale.
  const [checkedFor, setCheckedFor] = useState<string>();
  const [saved, setSaved] = useState<KitSaved>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  const items = library.data ?? [];
  const of = (kind: LibraryEntry["kind"]) =>
    items.filter((item) => item.kind === kind && item.owner_id === null);
  const groups: [string, string, LibraryEntry[]][] = [
    ["Skills", "skill", of("skill")],
    ["Plugins", "plugin", of("plugin")],
    ["Apps", "app", of("mcp_server")],
  ];

  const picks: KitPicks = useMemo(() => {
    const names = (kind: string, list: LibraryEntry[]) =>
      list
        .filter((item) => ticked[`${kind}:${item.name}`])
        .map((item) => ({ name: item.name, required: false }));
    const all = library.data ?? [];
    const kind = (k: LibraryEntry["kind"]) =>
      all.filter((item) => item.kind === k && item.owner_id === null);
    return {
      org_id: orgId.trim(),
      skills: names("skill", kind("skill")),
      plugins: names("plugin", kind("plugin")).map((pick) => {
        const repo = repos[pick.name];
        const given = repo && (repo.source.trim() !== "" || repo.commit.trim() !== "");
        return { ...pick, repo: given ? repo : null };
      }),
      apps: names("app", kind("mcp_server")),
      context:
        rules.trim() === "" ? [] : [{ name: "house-rules", required: false, text: rules.trim() }],
      env: [],
      sols: (dots.data ?? []).filter((dot) => ticked[`sol:${dot.id}`]).map((dot) => dot.id),
      allowed,
    };
  }, [orgId, ticked, repos, rules, allowed, library.data, dots.data]);

  const fresh = draft !== undefined && checkedFor === JSON.stringify(picks);
  const open = draft?.leaks.filter((leak) => !leak.allowed) ?? [];
  const ready = fresh && draft.problems.length === 0 && open.length === 0;

  async function check(next: KitPicks) {
    setBusy(true);
    setError(undefined);
    setSaved(undefined);
    try {
      setDraft(await commands.kitDraft(next));
      setCheckedFor(JSON.stringify(next));
    } catch (e) {
      setDraft(undefined);
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  /// Lets a name of this PC through, or takes the yes back, and checks again.
  function letThrough(leak: KitLeak, yes: boolean) {
    const same = (other: KitPicks["allowed"][number]) =>
      other.place === leak.place && other.kind === leak.kind && other.shown === leak.shown;
    const next = yes
      ? [...allowed.filter((other) => !same(other)), { ...leak }].map((one) => ({
          place: one.place,
          kind: one.kind,
          shown: one.shown,
        }))
      : allowed.filter((other) => !same(other));
    setAllowed(next);
    void check({ ...picks, allowed: next });
  }

  async function saveKit() {
    setBusy(true);
    setError(undefined);
    try {
      const picked = await save({
        title: "Save the kit",
        defaultPath: `${picks.org_id}${SUFFIX}`,
        filters: [{ name: "Sage kit", extensions: ["json"] }],
      });
      if (typeof picked === "string") {
        const path = picked.toLowerCase().endsWith(SUFFIX) ? picked : `${picked}${SUFFIX}`;
        setSaved(await commands.kitSave(picks, path));
      }
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Make a kit</DialogTitle>
          <DialogDescription>
            Pick what your people should get. A kit holds no password, no key and no folder of
            this PC: Sage checks it before it is signed with your Sage ID.
          </DialogDescription>
        </DialogHeader>
        <div className="flex max-h-[62vh] flex-col gap-4 overflow-auto pr-1">
          <label className="flex flex-col gap-1 text-sm">
            <span className="font-medium">Team id</span>
            <Input
              value={orgId}
              placeholder="acme-eng"
              onChange={(e) => setOrgId(e.target.value)}
            />
            <span className="text-xs text-muted-foreground">
              Small letters, digits and dashes. Use the same id for every kit of this team.
            </span>
          </label>
          {library.isError && <ErrorNote error={library.error} />}
          {groups.map(([title, kind, list]) => (
            <fieldset key={kind} aria-label={title} className="flex flex-col gap-1">
              <legend className="mb-1 text-xs font-medium text-muted-foreground">{title}</legend>
              {list.length === 0 && (
                <span className="text-xs text-muted-foreground">None in your Library.</span>
              )}
              {list.map((item) => {
                const key = `${kind}:${item.name}`;
                const folderOnly =
                  item.kind === "plugin" && item.config.installed_id === null && ticked[key];
                const repo = repos[item.name] ?? { source: "", commit: "" };
                return (
                  <div key={key} className="flex flex-col gap-1">
                    <label className="flex items-center gap-2 text-sm">
                      <input
                        type="checkbox"
                        checked={ticked[key] ?? false}
                        onChange={(e) => setTicked({ ...ticked, [key]: e.target.checked })}
                      />
                      {item.name}
                    </label>
                    {folderOnly && (
                      <div className="ml-6 flex flex-col gap-1">
                        <span className="text-xs text-muted-foreground">
                          This plugin is a folder on this PC, and a kit holds no folder. Give the
                          repository it is kept in and the commit to share.
                        </span>
                        <Input
                          aria-label={`Repository of ${item.name}`}
                          placeholder="https://github.com/your-team/plugin"
                          value={repo.source}
                          onChange={(e) =>
                            setRepos({ ...repos, [item.name]: { ...repo, source: e.target.value } })
                          }
                        />
                        <Input
                          aria-label={`Commit of ${item.name}`}
                          placeholder="The commit, 40 characters"
                          value={repo.commit}
                          onChange={(e) =>
                            setRepos({ ...repos, [item.name]: { ...repo, commit: e.target.value } })
                          }
                        />
                      </div>
                    )}
                  </div>
                );
              })}
            </fieldset>
          ))}
          <fieldset aria-label="Sols" className="flex flex-col gap-1">
            <legend className="mb-1 text-xs font-medium text-muted-foreground">Sols</legend>
            {(dots.data ?? []).length === 0 && (
              <span className="text-xs text-muted-foreground">You have no sols yet.</span>
            )}
            {(dots.data ?? []).map((dot) => (
              <label key={dot.id} className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={ticked[`sol:${dot.id}`] ?? false}
                  onChange={(e) => setTicked({ ...ticked, [`sol:${dot.id}`]: e.target.checked })}
                />
                {dot.name}
              </label>
            ))}
            <span className="text-xs text-muted-foreground">
              A sol goes without its folder and its secrets, and arrives switched off.
            </span>
          </fieldset>
          <label className="flex flex-col gap-1 text-sm">
            <span className="font-medium">House rules</span>
            <Textarea
              value={rules}
              rows={4}
              placeholder="What every sol of your team should know or do."
              onChange={(e) => setRules(e.target.value)}
            />
          </label>

          {draft && fresh && (
            <section aria-label="Check" className="flex flex-col gap-2 rounded-md border p-3">
              {draft.problems.map((problem) => (
                <p key={problem} role="alert" className="text-sm text-destructive">
                  {problem}
                </p>
              ))}
              {draft.leaks.length > 0 && (
                <ul aria-label="What this kit would give away" className="flex flex-col gap-2">
                  {draft.leaks.map((leak) => (
                    <li
                      key={`${leak.place}|${leak.kind}|${leak.shown}`}
                      className="flex flex-col gap-0.5 text-sm"
                    >
                      <span>
                        <span className="font-medium">{leak.place}</span> holds {LEAK[leak.kind]}
                        {leak.kind !== "secret" && (
                          <>
                            : <code className="font-mono text-xs">{leak.shown}</code>
                          </>
                        )}
                      </span>
                      {leak.blocks ? (
                        <span className="text-xs text-destructive">
                          Take it out. Nothing lets this through.
                        </span>
                      ) : (
                        <label className="flex items-center gap-2 text-xs">
                          <input
                            type="checkbox"
                            checked={leak.allowed}
                            onChange={(e) => letThrough(leak, e.target.checked)}
                          />
                          Let it through: it is not about me or this PC
                        </label>
                      )}
                    </li>
                  ))}
                </ul>
              )}
              {draft.notes.map((note) => (
                <p key={note} className="text-xs text-muted-foreground">
                  {note}
                </p>
              ))}
              {ready && (
                <p className="text-sm">
                  Nothing of this PC is in the kit. It is {Math.ceil(draft.bytes / 1024)} KiB and
                  will be kit #{draft.kit.seq}.
                </p>
              )}
            </section>
          )}
          {saved && (
            <section aria-label="Saved" className="flex flex-col gap-1 rounded-md border p-3">
              <p className="text-sm font-medium">
                Kit #{saved.seq} for {saved.org_id} is saved.
              </p>
              <p className="text-sm">
                Give the file to your people. When they open it, Sage shows them a Sage ID. Read
                yours to them, so they know the kit is from you:
              </p>
              <code className="font-mono text-sm">{saved.signer}</code>
            </section>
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
            variant="outline"
            disabled={busy || picks.org_id === ""}
            onClick={() => void check(picks)}
          >
            Check the kit
          </Button>
          <Button disabled={busy || !ready} onClick={() => void saveKit()}>
            Sign and save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
