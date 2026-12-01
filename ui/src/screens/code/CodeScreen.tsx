// The Code screen (code screen spec): a sol's folder as a file tree, its files in tabs, and an
// editor; and the changes of the sol's runs that wait for review, each file as a diff. Paths
// are relative to the sol's folder; the core refuses any that leads out of it.
import type { Extension } from "@codemirror/state";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { FileCode, RefreshCw, Save, SquareTerminal, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Navigate, useBlocker, useNavigate, useParams } from "react-router";
import { toast } from "sonner";

import { CommandError, commands, toCommandError } from "@/api/commands";
import type { CodeSide, Dot, GitMark } from "@/api/types";
import { EmptyState } from "@/components/EmptyState";
import { ErrorNote } from "@/components/ErrorNote";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select";
import { notifyError } from "@/lib/notify";
import { keys } from "@/lib/query";

import { ChangesPanel, diffId } from "./ChangesPanel";
import { CodeEditor, type EditorHandle } from "./CodeEditor";
import { DiffEditor, type DiffLayout } from "./DiffEditor";
import { FileTree, type TreeChange } from "./FileTree";
import { languageLabel, languageOf } from "./languages";
import { type HelpSession, serverFor, startHelp } from "./lsp";
import { SearchPanel } from "./SearchPanel";
import { TerminalPanel } from "./TerminalPanel";

/// A path's last part.
function baseName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

function megabytes(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export default function CodeScreen() {
  const { dotId } = useParams();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const dots = useQuery({ queryKey: keys.dots, queryFn: commands.listDots });
  // How many open files have changes that are not saved; leaving the screen asks first.
  const [unsaved, setUnsaved] = useState(0);
  const blocker = useBlocker(unsaved > 0);
  // The terminal under the editor. Closing it ends its shell.
  const [terminal, setTerminal] = useState(false);
  // Ctrl+` (Cmd+` on a Mac) opens and closes it, as in other editors.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "`" || !(e.ctrlKey || e.metaKey) || e.altKey) return;
      e.preventDefault();
      setTerminal((open) => !open);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (dots.isPending) return <p className="p-6 text-muted-foreground">Loading…</p>;
  if (dots.isError) {
    return (
      <div className="p-6">
        <ErrorNote error={dots.error} />
      </div>
    );
  }
  const dot = dots.data.find((d) => d.id === dotId);
  if (!dot && dots.data.length > 0) return <Navigate to={`/code/${dots.data[0]!.id}`} replace />;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 items-center gap-3 border-b px-4 py-2">
        <h1 className="text-lg font-semibold">Code</h1>
        {dot && (
          <>
            <NativeSelect
              size="sm"
              aria-label="Sol"
              value={dot.id}
              onChange={(e) => navigate(`/code/${e.target.value}`)}
            >
              {dots.data.map((d) => (
                <NativeSelectOption key={d.id} value={d.id}>
                  {d.name}
                </NativeSelectOption>
              ))}
            </NativeSelect>
            <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground" title={dot.workdir}>
              {dot.workdir}
            </span>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Refresh files"
              title="Refresh files"
              onClick={() => {
                for (const part of ["dir", "status"]) {
                  void queryClient.invalidateQueries({ queryKey: ["code", dot.id, part] });
                }
              }}
            >
              <RefreshCw aria-hidden />
            </Button>
            <Button
              variant={terminal ? "secondary" : "ghost"}
              size="icon-sm"
              aria-label="Terminal"
              aria-pressed={terminal}
              title="Terminal (Ctrl+`)"
              onClick={() => setTerminal((open) => !open)}
            >
              <SquareTerminal aria-hidden />
            </Button>
          </>
        )}
      </header>
      {dot ? (
        // A sol's tabs are its own: another sol starts with none.
        <Workbench
          key={dot.id}
          dot={dot}
          onUnsaved={setUnsaved}
          terminal={terminal}
          onCloseTerminal={() => setTerminal(false)}
        />
      ) : (
        <div className="p-6">
          <EmptyState icon={FileCode}>
            No sols yet. Make a sol on Home, and its folder opens here.
          </EmptyState>
        </div>
      )}
      <AlertDialog open={blocker.state === "blocked"}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Leave without saving?</AlertDialogTitle>
            <AlertDialogDescription>
              {unsaved === 1
                ? "One file has changes that are not saved. They are lost if you leave."
                : `${unsaved} files have changes that are not saved. They are lost if you leave.`}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel onClick={() => blocker.reset?.()}>Stay</AlertDialogCancel>
            <AlertDialogAction onClick={() => blocker.proceed?.()}>Leave</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

/// An open tab: a file of the folder (`run` null, `id` its path), or a run's change to a file,
/// shown as a diff. `version` is new each time a file is opened or read from disk again, which
/// starts its document afresh.
type Tab = { id: string; path: string; version: number; run: string | null };

const tabKey = (tab: Tab) => `${tab.id}@${tab.version}`;

/// What a tab is called: a diff says that it is one.
const tabName = (tab: Tab) => (tab.run ? `${baseName(tab.path)} (changes)` : baseName(tab.path));

type Pane = "files" | "search" | "changes";
const PANES: { id: Pane; label: string }[] = [
  { id: "files", label: "Files" },
  { id: "search", label: "Search" },
  { id: "changes", label: "Changes" },
];

/// What stopped a save: the file changed on disk (`conflict`), or anything else.
type Trouble = { id: string; conflict: boolean; message: string };

function Workbench(props: {
  dot: Dot;
  onUnsaved: (count: number) => void;
  /// Whether the terminal is shown under the editor.
  terminal: boolean;
  onCloseTerminal: () => void;
}) {
  const { dot, onUnsaved } = props;
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [active, setActive] = useState<string | null>(null);
  /// The left pane: the folder's files, or the changes of the runs that wait for review.
  const [pane, setPane] = useState<Pane>("files");
  /// The search match that was picked last: the editor puts the cursor there.
  const [goto, setGoto] = useState<{ id: string; line: number; column: number; n: number } | null>(
    null,
  );
  const queryClient = useQueryClient();
  // What git says changed in the folder, for the marks in the tree.
  const status = useQuery({
    queryKey: keys.codeStatus(dot.id),
    queryFn: () => commands.codeStatus(dot.id),
  });
  const marks = useMemo(
    () => new Map<string, GitMark>((status.data?.files ?? []).map((f) => [f.path, f.mark])),
    [status.data],
  );
  /// The ids of the file tabs with changes that are not saved.
  const [dirty, setDirty] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  /// The dirty tab the person asked to close, while the question is open.
  const [closing, setClosing] = useState<string | null>(null);
  const editor = useRef<EditorHandle>(null);
  /// Each document's stamp, from its first read and then from each save.
  const stamps = useRef(new Map<string, string>());

  useEffect(() => {
    onUnsaved(dirty.length);
  }, [dirty.length, onUnsaved]);
  // Gone with the screen: nothing is unsaved once it is left.
  useEffect(() => () => onUnsaved(0), [onUnsaved]);
  // With more tabs than fit, the open one is brought into view.
  const tabList = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const shown = tabList.current?.querySelector("[aria-selected=true]");
    // jsdom has no scrollIntoView.
    shown?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [active, tabs.length]);

  // The sol's runs that wait for review, as the Inbox lists them.
  const inbox = useQuery({ queryKey: keys.inbox, queryFn: commands.inbox });
  const reviews = (inbox.data?.review_runs ?? []).filter((run) => run.dot_id === dot.id);

  const tab = tabs.find((t) => t.id === active) ?? null;
  const fileTab = tab && !tab.run ? tab : null;
  const key = fileTab ? tabKey(fileTab) : null;
  const file = useQuery({
    queryKey: [...keys.codeFile(dot.id, fileTab?.path ?? ""), fileTab?.version ?? 0],
    queryFn: () => commands.codeRead(dot.id, fileTab!.path),
    enabled: fileTab !== null,
    // The editor holds the file from here on; only Reload reads it again.
    staleTime: Infinity,
    gcTime: Infinity,
  });
  // The editor stays on the screen, hidden, while the open tab is not a text file: it holds
  // every tab's document, and what was typed in them would go with it.
  const held = useRef<{ key: string; name: string; text: string } | null>(null);
  const showing = key !== null && file.data?.state === "text";
  if (fileTab && showing && file.data?.state === "text") {
    held.current = { key: key!, name: baseName(fileTab.path), text: file.data.text };
  }
  if (tabs.length === 0) held.current = null;
  // A document's first read gives its stamp. A later read of the same document (its cached
  // answer was dropped) must not: the editor still holds the older text.
  if (key && file.data?.state === "text" && !stamps.current.has(key)) {
    stamps.current.set(key, file.data.stamp);
  }

  /// The next tab's version: a file opened again is a new document, never an old one's key.
  const serial = useRef(0);

  function open(path: string) {
    if (!tabs.some((t) => t.id === path)) {
      setTabs([...tabs, { id: path, path, version: serial.current++, run: null }]);
    }
    setActive(path);
  }

  function openDiff(runId: string, path: string) {
    const id = diffId(runId, path);
    if (!tabs.some((t) => t.id === id)) {
      setTabs([...tabs, { id, path, version: serial.current++, run: runId }]);
    }
    setActive(id);
  }

  function close(id: string) {
    const at = tabs.findIndex((t) => t.id === id);
    if (at < 0) return;
    const rest = tabs.filter((t) => t.id !== id);
    stamps.current.delete(tabKey(tabs[at]!));
    setTabs(rest);
    setDirty((now) => now.filter((p) => p !== id));
    setTrouble((now) => (now?.id === id ? null : now));
    if (active === id) setActive((rest[at] ?? rest[at - 1])?.id ?? null);
  }

  function onDirty(docKey: string, isDirty: boolean) {
    const id = docKey.slice(0, docKey.lastIndexOf("@"));
    setDirty((now) => {
      const without = now.filter((p) => p !== id);
      return isDirty ? [...without, id] : without;
    });
  }

  /// Saves the open file. `overwrite` writes over a file that changed on disk.
  async function save(overwrite = false) {
    if (!fileTab || !key || saving) return;
    const text = editor.current?.text(key);
    if (text == null) return;
    setSaving(true);
    try {
      const stamp = overwrite ? null : (stamps.current.get(key) ?? null);
      const saved = await commands.codeWrite(dot.id, fileTab.path, text, stamp);
      stamps.current.set(key, saved.stamp);
      editor.current?.markSaved(key);
      setTrouble(null);
      void queryClient.invalidateQueries({ queryKey: keys.codeStatus(dot.id) });
    } catch (e) {
      const error = e instanceof CommandError ? e : toCommandError(e);
      setTrouble({ id: fileTab.id, conflict: error.kind === "conflict", message: error.message });
    } finally {
      setSaving(false);
    }
  }

  /// Reads the open file from disk again; what was typed in it is dropped.
  function reload() {
    if (!fileTab) return;
    stamps.current.delete(tabKey(fileTab));
    const version = serial.current++;
    setTabs((now) => now.map((t) => (t.id === fileTab.id ? { ...t, version } : t)));
    setDirty((now) => now.filter((p) => p !== fileTab.id));
    setTrouble(null);
  }

  /// The file tabs of `path`, or of files in it when it is a folder.
  const tabsOf = (path: string) =>
    tabs.filter((t) => !t.run && (t.path === path || t.path.startsWith(`${path}/`)));

  /// Why `path` cannot be renamed or deleted now: a tab of it has changes that are not saved.
  function blocked(path: string): string | null {
    const unsaved = tabsOf(path).find((t) => dirty.includes(t.id));
    return unsaved ? `Save or close ${baseName(unsaved.path)} first.` : null;
  }

  /// The tree made, renamed or deleted something: a new file is opened, and the tabs of what
  /// was renamed or deleted are closed, since their file is no longer at that path.
  function onTreeChange(change: TreeChange) {
    if (change.kind === "created") {
      if (!change.dir) open(change.path);
      return;
    }
    const gone = new Set(tabsOf(change.path).map((t) => t.id));
    if (gone.size === 0) return;
    const rest = tabs.filter((t) => !gone.has(t.id));
    for (const t of tabs) if (gone.has(t.id)) stamps.current.delete(tabKey(t));
    setTabs(rest);
    setTrouble((now) => (now && gone.has(now.id) ? null : now));
    if (active !== null && gone.has(active)) setActive(rest.at(-1)?.id ?? null);
  }

  /// Opens the file at a search match.
  function openAt(path: string, line: number, column: number) {
    open(path);
    setGoto((now) => ({ id: path, line, column, n: (now?.n ?? 0) + 1 }));
  }

  // Language help: a language server for the language of the open file, started on request.
  const servers = useQuery({
    queryKey: ["code", "lsp-servers"],
    queryFn: commands.lspServers,
    staleTime: Infinity,
  });
  /// The servers running for this sol, by server id.
  const sessions = useRef(new Map<string, HelpSession>());
  const [helping, setHelping] = useState<string[]>([]);
  const [startingHelp, setStartingHelp] = useState(false);
  /// The help of each document, made once: a new one would open the file on the server again.
  const helps = useRef(new Map<string, Extension | null>());
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    const running = sessions.current;
    return () => {
      here.current = false;
      for (const session of running.values()) session.stop();
      running.clear();
    };
  }, []);
  const server = fileTab ? serverFor(fileTab.path, servers.data ?? []) : null;
  const helpOn = server !== null && helping.includes(server.id);

  function helpEnded(id: string) {
    sessions.current.delete(id);
    helps.current.clear();
    setHelping((now) => now.filter((s) => s !== id));
  }

  /// Starts the server of the open file, or stops it. The app asks before the first start.
  async function toggleHelp() {
    if (!server || startingHelp) return;
    const running = sessions.current.get(server.id);
    if (running) {
      running.stop();
      helpEnded(server.id);
      return;
    }
    setStartingHelp(true);
    try {
      const session = await startHelp(dot.id, server, dot.workdir, () => {
        helpEnded(server.id);
        toast.info(`${server.name} ended.`);
      });
      // The screen was left while the person was asked: the server is not wanted any more.
      if (!here.current) return session.stop();
      sessions.current.set(server.id, session);
      helps.current.clear();
      setHelping((now) => [...now, server.id]);
    } catch (e) {
      const error = e instanceof CommandError ? e : toCommandError(e);
      if (error.kind !== "cancelled") notifyError(error);
    } finally {
      if (here.current) setStartingHelp(false);
    }
  }

  let help: Extension | null = null;
  if (fileTab && key && server && helpOn && showing) {
    if (!helps.current.has(key)) {
      helps.current.set(key, sessions.current.get(server.id)?.extensionFor(fileTab.path) ?? null);
    }
    help = helps.current.get(key) ?? null;
  }

  const isDirty = fileTab !== null && dirty.includes(fileTab.id);
  const mine = trouble && fileTab && trouble.id === fileTab.id ? trouble : null;
  const closingTab = tabs.find((t) => t.id === closing) ?? null;

  return (
    <div className="flex min-h-0 flex-1">
      <aside className="flex w-56 shrink-0 flex-col border-r bg-card/40">
        <div className="flex shrink-0 gap-1 border-b p-1">
          {PANES.map(({ id: which, label }) => (
            <button
              key={which}
              type="button"
              aria-pressed={pane === which}
              aria-label={
                which === "changes" && reviews.length > 0
                  ? `Changes, ${reviews.length} ${reviews.length === 1 ? "run" : "runs"} to review`
                  : undefined
              }
              onClick={() => setPane(which)}
              className={cn(
                "flex flex-1 items-center justify-center gap-1 rounded-md px-1 py-1 text-[13px] focus-visible:outline-2 focus-visible:outline-ring",
                pane === which
                  ? "bg-accent font-medium text-accent-foreground"
                  : "text-muted-foreground hover:bg-accent",
              )}
            >
              {label}
              {which === "changes" && reviews.length > 0 && (
                <Badge className="h-4 min-w-4 bg-needs px-1 text-[10px] text-needs-foreground">
                  {reviews.length}
                </Badge>
              )}
            </button>
          ))}
        </div>
        {pane === "files" ? (
          <FileTree
            dotId={dot.id}
            active={fileTab?.id ?? null}
            onOpen={open}
            marks={marks}
            blocked={blocked}
            onChange={onTreeChange}
          />
        ) : pane === "search" ? (
          <SearchPanel dotId={dot.id} onOpen={openAt} />
        ) : (
          <ChangesPanel runs={reviews} active={active} onOpen={openDiff} />
        )}
      </aside>
      <section aria-label="Editor" className="flex min-w-0 flex-1 flex-col">
        {tabs.length > 0 && (
          <div
            ref={tabList}
            role="tablist"
            aria-label="Open files"
            className="no-scrollbar flex shrink-0 overflow-x-auto border-b bg-card/40"
          >
            {tabs.map((t) => {
              const selected = t.id === active;
              const changed = dirty.includes(t.id);
              const name = tabName(t);
              return (
                <div
                  key={t.id}
                  className={cn(
                    "flex shrink-0 items-center border-r text-[13px]",
                    selected ? "bg-card text-foreground" : "text-muted-foreground hover:bg-accent",
                  )}
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    aria-label={changed ? `${name}, not saved` : name}
                    title={t.path}
                    onClick={() => setActive(t.id)}
                    className="flex items-center gap-1.5 py-1.5 pr-1 pl-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                  >
                    {name}
                    {changed && <span aria-hidden className="size-1.5 rounded-full bg-needs" />}
                  </button>
                  <button
                    type="button"
                    aria-label={`Close ${name}`}
                    title="Close"
                    onClick={() => (changed ? setClosing(t.id) : close(t.id))}
                    className="mr-1 flex size-5 items-center justify-center rounded-sm hover:bg-muted focus-visible:outline-2 focus-visible:outline-ring"
                  >
                    <X aria-hidden className="size-3" />
                  </button>
                </div>
              );
            })}
          </div>
        )}
        {mine && (
          <div
            role="alert"
            className="flex shrink-0 flex-wrap items-center gap-2 border-b border-needs-border bg-needs-surface px-3 py-2 text-needs"
          >
            <span className="min-w-0 flex-1">
              {mine.conflict
                ? `${baseName(fileTab!.path)} changed on disk since you opened it. Your changes are not saved.`
                : `Not saved: ${mine.message}`}
            </span>
            {mine.conflict && (
              <>
                <Button variant="outline" size="xs" onClick={reload}>
                  Reload from disk
                </Button>
                <Button variant="outline" size="xs" onClick={() => void save(true)}>
                  Overwrite
                </Button>
              </>
            )}
          </div>
        )}
        <div className="relative min-h-0 flex-1">
          {!tab ? (
            <div className="p-6">
              <EmptyState icon={FileCode}>Pick a file on the left to open it.</EmptyState>
            </div>
          ) : tab.run ? (
            <DiffPane key={tab.id} runId={tab.run} path={tab.path} />
          ) : file.isPending ? (
            <p className="p-6 text-muted-foreground">Loading…</p>
          ) : file.isError ? (
            <div className="p-6">
              <ErrorNote error={file.error} />
            </div>
          ) : file.data.state === "binary" ? (
            <p className="p-6 text-muted-foreground">
              {baseName(tab.path)} is not a text file, so it is not opened here.
            </p>
          ) : file.data.state === "too_large" ? (
            <p className="p-6 text-muted-foreground">
              {baseName(tab.path)} is {megabytes(file.data.size)}. Files over 2 MB are not opened
              here.
            </p>
          ) : null}
          {held.current && (
            <div className={cn("absolute inset-0", !showing && "hidden")}>
              <CodeEditor
                ref={editor}
                docKey={held.current.key}
                name={held.current.name}
                text={held.current.text}
                keep={tabs.map(tabKey)}
                onDirty={onDirty}
                onSave={() => void save()}
                reveal={
                  goto && showing && goto.id === fileTab?.id
                    ? { key: key!, line: goto.line, column: goto.column, n: goto.n }
                    : null
                }
                help={help}
              />
            </div>
          )}
        </div>
        {fileTab && file.data?.state === "text" && (
          <footer className="flex shrink-0 items-center gap-3 border-t px-3 py-1 text-xs text-muted-foreground">
            <span className="min-w-0 flex-1 truncate" title={fileTab.path}>
              {fileTab.path}
            </span>
            <span>{languageLabel(languageOf(fileTab.path))}</span>
            {server && (
              <Button
                variant={helpOn ? "secondary" : "outline"}
                size="xs"
                aria-pressed={helpOn}
                disabled={!server.found || startingHelp}
                title={
                  !server.found
                    ? `${server.name} is not installed on this PC.`
                    : helpOn
                      ? `${server.name} is running. Press to stop it.`
                      : `Completions and problems from ${server.name}.`
                }
                onClick={() => void toggleHelp()}
              >
                Language help
              </Button>
            )}
            <span role="status">{saving ? "Saving…" : isDirty ? "Not saved" : "Saved"}</span>
            <Button
              variant="outline"
              size="xs"
              title="Save (Ctrl+S)"
              disabled={!isDirty || saving}
              onClick={() => void save()}
            >
              <Save aria-hidden />
              Save
            </Button>
          </footer>
        )}
        {props.terminal && <TerminalPanel dotId={dot.id} onClose={props.onCloseTerminal} />}
      </section>
      <AlertDialog open={closing !== null} onOpenChange={(o) => !o && setClosing(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Close without saving?</AlertDialogTitle>
            <AlertDialogDescription>
              {closingTab ? baseName(closingTab.path) : "This file"} has changes that are not
              saved. They are lost if you close it.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep open</AlertDialogCancel>
            <AlertDialogAction
              onClick={() => {
                if (closing) close(closing);
                setClosing(null);
              }}
            >
              Close file
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

/// Why a side of a diff is not shown, or null when it can be.
function unshown(side: CodeSide): string | null {
  if (side.state === "binary") return "is not a text file";
  if (side.state === "too_large") return "is over 2 MB";
  return null;
}

/// Narrower than this, a diff starts as one column.
const SIDE_BY_SIDE_MIN = 640;

/// A run's change to one file: before the run on the left, after it on the right, or the two
/// in one column. Read only.
function DiffPane({ runId, path }: { runId: string; path: string }) {
  const sides = useQuery({
    queryKey: ["code", "sides", runId, path],
    queryFn: () => commands.runFileSides(runId, path),
  });
  const box = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useState<DiffLayout>("side");
  useLayoutEffect(() => {
    const width = box.current?.clientWidth ?? 0;
    if (width > 0 && width < SIDE_BY_SIDE_MIN) setLayout("inline");
  }, []);
  const name = baseName(path);

  let body;
  let what = "";
  if (sides.isPending) {
    body = <p className="p-6 text-muted-foreground">Loading…</p>;
  } else if (sides.isError) {
    body = (
      <div className="p-6">
        <ErrorNote error={sides.error} />
      </div>
    );
  } else {
    const { before, after } = sides.data;
    const why = unshown(before) ?? unshown(after);
    what =
      before.state === "absent"
        ? "The run added this file."
        : after.state === "absent"
          ? "The run deleted this file."
          : "Before the run, and after it.";
    body = why ? (
      <p className="p-6 text-muted-foreground">
        {name} {why}, so its changes are not shown here.
      </p>
    ) : (
      <div className="min-h-0 flex-1 overflow-auto">
        <DiffEditor
          name={name}
          before={before.state === "text" ? before.text : ""}
          after={after.state === "text" ? after.text : ""}
          layout={layout}
        />
      </div>
    );
  }
  return (
    <div ref={box} className="absolute inset-0 flex flex-col">
      <div className="flex shrink-0 items-center gap-3 border-b px-3 py-1 text-xs text-muted-foreground">
        <span className="min-w-0 flex-1 truncate" title={path}>
          {path}
        </span>
        <span>{what}</span>
        <Button
          variant="outline"
          size="xs"
          onClick={() => setLayout(layout === "side" ? "inline" : "side")}
        >
          {layout === "side" ? "One column" : "Side by side"}
        </Button>
      </div>
      {body}
    </div>
  );
}
