import { useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import { commands } from "@/api/commands";
import type { Kit, KitInstalled, KitItemNote, KitOffer } from "@/api/types";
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
import { invalidate, invalidateDots, keys } from "@/lib/query";

/// Where a plugin of a kit comes from, in one line.
function pluginFrom(plugin: Kit["plugins"][number]): string {
  const from = plugin.from;
  return from.kind === "repo"
    ? `${from.source} at ${from.commit.slice(0, 7)}`
    : `${from.plugin} of the ${from.marketplace} marketplace`;
}

/// The headers an app's address is sent, which name the variables it is given.
function sends(headers: Record<string, string>): string {
  const lines = Object.entries(headers).map(([name, value]) => `${name}: ${value}`);
  return lines.length === 0 ? "" : ` (sends ${lines.join(", ")})`;
}

/// What a kit holds, by kind, for the person to read before they say yes.
function Contents({ kit }: { kit: Kit }) {
  const rows: [string, string[]][] = [
    ["Skills", kit.skills.map((s) => `${s.name} (${Object.keys(s.files).length} files)`)],
    ["Plugins", kit.plugins.map((p) => `${p.name}: ${pluginFrom(p)}`)],
    [
      "Apps",
      kit.apps.map((a) =>
        a.server.transport === "http"
          ? `${a.name}: ${a.server.url}${sends(a.server.headers)}`
          : `${a.name}: ${[a.server.command, ...a.server.args].join(" ")}`,
      ),
    ],
    ["Sols", kit.sols.map((s) => s.name)],
    ["Variables you fill in", kit.env.map((v) => (v.note ? `${v.name}: ${v.note}` : v.name))],
  ];
  return (
    <section aria-label="What the kit holds" className="flex flex-col gap-2">
      {rows
        .filter(([, list]) => list.length > 0)
        .map(([title, list]) => (
          <div key={title} className="text-sm">
            <span className="text-xs font-medium text-muted-foreground">{title}</span>
            <ul className="ml-4 list-disc">
              {list.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          </div>
        ))}
      {kit.context.map((context) => (
        <details key={context.name} open className="text-sm">
          <summary className="cursor-pointer text-xs font-medium text-muted-foreground">
            Rules given to every sol on this PC, yours too: {context.name}
          </summary>
          <p className="mt-1 whitespace-pre-wrap">{context.text}</p>
        </details>
      ))}
    </section>
  );
}

function Notes({ title, notes }: { title: string; notes: KitItemNote[] }) {
  if (notes.length === 0) return null;
  return (
    <div className="text-sm">
      <span className="text-xs font-medium text-muted-foreground">{title}</span>
      <ul aria-label={title} className="ml-4 list-disc">
        {notes.map((note) => (
          <li key={`${note.kind}:${note.name}:${note.why}`}>
            {note.kind} {note.name}
            {note.why && <span className="text-muted-foreground">: {note.why}</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}

/// Opens a kit file (account kit spec §14). Nothing is installed by opening it. The person
/// sees who signed it, compares the Sage ID with what their admin read to them, reads what
/// the kit holds, and allows by name whatever would run on this PC. The core asks again in a
/// native dialog before it trusts a new signer or installs code.
export function OpenKitDialog({ onClose }: { onClose: () => void }) {
  const qc = useQueryClient();
  const [path, setPath] = useState<string>();
  const [offer, setOffer] = useState<KitOffer>();
  const [trust, setTrust] = useState(false);
  const [run, setRun] = useState<Record<string, boolean>>({});
  const [done, setDone] = useState<KitInstalled>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  async function choose() {
    setError(undefined);
    try {
      const picked = await open({
        multiple: false,
        title: "A kit file",
        filters: [{ name: "Sage kit", extensions: ["json"] }],
      });
      if (typeof picked !== "string") return;
      setBusy(true);
      setOffer(undefined);
      setDone(undefined);
      setTrust(false);
      setRun({});
      setPath(picked);
      setOffer(await commands.kitOpen(picked));
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  async function install() {
    if (!offer || !path) return;
    setBusy(true);
    setError(undefined);
    try {
      const report = await commands.kitInstall(path, {
        hash: offer.hash,
        signer_key: offer.signer_key,
        trust_signer: trust,
        run: offer.code.filter((code) => run[code.key]).map((code) => code.key),
      });
      setDone(report);
      setOffer(await commands.kitOpen(path));
      invalidate(qc, keys.library);
      invalidateDots(qc);
    } catch (e) {
      setError(errorMessage(e));
    }
    setBusy(false);
  }

  const older = offer?.state === "older";
  const canInstall = offer !== undefined && !older && (offer.trusted || trust);

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Open a kit</DialogTitle>
          <DialogDescription>
            A kit is a file your admin gives you with your team's skills, apps, rules and sols.
            Opening it installs nothing. You decide after you have seen who signed it.
          </DialogDescription>
        </DialogHeader>
        <div className="flex max-h-[62vh] flex-col gap-4 overflow-auto pr-1">
          <div>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void choose()}>
              Choose a kit file
            </Button>
          </div>
          {offer && (
            <>
              <section aria-label="Signer" className="flex flex-col gap-1 rounded-md border p-3">
                <p className="text-sm">
                  Kit #{offer.kit.seq} for <span className="font-medium">{offer.kit.org_id}</span>
                </p>
                <p className="text-sm">
                  Signed by Sage ID{" "}
                  <code className="font-mono text-sm">{offer.signer_fingerprint}</code>
                </p>
                {offer.signer_name && (
                  <p className="text-xs text-muted-foreground">
                    Calls themselves {offer.signer_name}. Anyone can write any name: go by the
                    Sage ID.
                  </p>
                )}
                {offer.trusted ? (
                  <p className="text-sm">You said before that this signer is your admin.</p>
                ) : (
                  <>
                    {offer.other_signers.length > 0 && (
                      <p role="alert" className="text-sm text-destructive">
                        This signer is new. You already trust{" "}
                        {offer.other_signers.map((s) => `${s.fingerprint} (${s.name})`).join(", ")}{" "}
                        for this team. A new signer is a second admin, or someone who is not one.
                      </p>
                    )}
                    <label className="flex items-start gap-2 text-sm">
                      <input
                        type="checkbox"
                        className="mt-1"
                        checked={trust}
                        onChange={(e) => setTrust(e.target.checked)}
                      />
                      My admin read this Sage ID to me, and it matches. This signer is my admin.
                    </label>
                  </>
                )}
                {offer.state === "same" && (
                  <p className="text-xs text-muted-foreground">This kit is the one installed.</p>
                )}
                {offer.state === "newer" && (
                  <p className="text-xs text-muted-foreground">
                    It is newer than kit #{offer.last_seq}, which is installed.
                  </p>
                )}
                {older && (
                  <p role="alert" className="text-sm text-destructive">
                    This kit is older than kit #{offer.last_seq}, which is installed. It will not
                    be installed.
                  </p>
                )}
              </section>
              <Contents kit={offer.kit} />
              {offer.code.length > 0 && (
                <fieldset aria-label="Runs on this PC" className="flex flex-col gap-1">
                  <legend className="mb-1 text-xs font-medium text-muted-foreground">
                    Only if you allow it, by name
                  </legend>
                  {offer.code.map((code) => (
                    <label key={code.key} className="flex items-start gap-2 text-sm">
                      <input
                        type="checkbox"
                        className="mt-1"
                        checked={run[code.key] ?? false}
                        onChange={(e) => setRun({ ...run, [code.key]: e.target.checked })}
                      />
                      <span>
                        Allow {code.kind} {code.name}: {code.what}
                      </span>
                    </label>
                  ))}
                </fieldset>
              )}
            </>
          )}
          {done && (
            <section aria-label="Result" className="flex flex-col gap-2 rounded-md border p-3">
              <Notes title="Installed" notes={done.installed} />
              <Notes title="Waiting for you" notes={done.waiting} />
              <Notes title="Left out" notes={done.skipped} />
              {done.missing_variables.length > 0 && (
                <p className="text-sm">
                  These variables have no value on this PC yet. Give each a value of your own:{" "}
                  {done.missing_variables.join(", ")}
                </p>
              )}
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
          <Button disabled={busy || !canInstall} onClick={() => void install()}>
            Install
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
