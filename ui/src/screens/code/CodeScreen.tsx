// The Code screen (code screen spec): a sol's folder as a file tree, its files in tabs, and an
// editor. Paths are relative to the sol's folder; the core refuses any that leads out of it.
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { FileCode, RefreshCw, Save, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Navigate, useBlocker, useNavigate, useParams } from "react-router";

import { CommandError, commands, toCommandError } from "@/api/commands";
import type { Dot } from "@/api/types";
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
import { Button } from "@/components/ui/button";
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select";
import { keys } from "@/lib/query";

import { CodeEditor, type EditorHandle } from "./CodeEditor";
import { FileTree } from "./FileTree";
import { languageLabel, languageOf } from "./languages";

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
              onClick={() => queryClient.invalidateQueries({ queryKey: ["code", dot.id, "dir"] })}
            >
              <RefreshCw aria-hidden />
            </Button>
          </>
        )}
      </header>
      {dot ? (
        // A sol's tabs are its own: another sol starts with none.
        <Workbench key={dot.id} dot={dot} onUnsaved={setUnsaved} />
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

/// An open file. `version` grows when the file is read from disk again, which starts its
/// document afresh.
type Tab = { path: string; version: number };

const tabKey = (tab: Tab) => `${tab.path}@${tab.version}`;

/// What stopped a save: the file changed on disk (`conflict`), or anything else.
type Trouble = { path: string; conflict: boolean; message: string };

function Workbench({ dot, onUnsaved }: { dot: Dot; onUnsaved: (count: number) => void }) {
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [active, setActive] = useState<string | null>(null);
  /// The paths with changes that are not saved.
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

  const tab = tabs.find((t) => t.path === active) ?? null;
  const key = tab ? tabKey(tab) : null;
  const file = useQuery({
    queryKey: [...keys.codeFile(dot.id, tab?.path ?? ""), tab?.version ?? 0],
    queryFn: () => commands.codeRead(dot.id, tab!.path),
    enabled: tab !== null,
    // The editor holds the file from here on; only Reload reads it again.
    staleTime: Infinity,
    gcTime: Infinity,
  });
  // The editor stays on the screen, hidden, while the open tab is not a text file: it holds
  // every tab's document, and what was typed in them would go with it.
  const held = useRef<{ key: string; name: string; text: string } | null>(null);
  const showing = key !== null && file.data?.state === "text";
  if (tab && showing && file.data?.state === "text") {
    held.current = { key: key!, name: baseName(tab.path), text: file.data.text };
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
    if (!tabs.some((t) => t.path === path)) {
      setTabs([...tabs, { path, version: serial.current++ }]);
    }
    setActive(path);
  }

  function close(path: string) {
    const at = tabs.findIndex((t) => t.path === path);
    if (at < 0) return;
    const rest = tabs.filter((t) => t.path !== path);
    stamps.current.delete(tabKey(tabs[at]!));
    setTabs(rest);
    setDirty((now) => now.filter((p) => p !== path));
    setTrouble((now) => (now?.path === path ? null : now));
    if (active === path) setActive((rest[at] ?? rest[at - 1])?.path ?? null);
  }

  function onDirty(docKey: string, isDirty: boolean) {
    const path = docKey.slice(0, docKey.lastIndexOf("@"));
    setDirty((now) => {
      const without = now.filter((p) => p !== path);
      return isDirty ? [...without, path] : without;
    });
  }

  /// Saves the open tab. `overwrite` writes over a file that changed on disk.
  async function save(overwrite = false) {
    if (!tab || !key || saving) return;
    const text = editor.current?.text(key);
    if (text == null) return;
    setSaving(true);
    try {
      const stamp = overwrite ? null : (stamps.current.get(key) ?? null);
      const saved = await commands.codeWrite(dot.id, tab.path, text, stamp);
      stamps.current.set(key, saved.stamp);
      editor.current?.markSaved(key);
      setTrouble(null);
    } catch (e) {
      const error = e instanceof CommandError ? e : toCommandError(e);
      setTrouble({ path: tab.path, conflict: error.kind === "conflict", message: error.message });
    } finally {
      setSaving(false);
    }
  }

  /// Reads the open tab's file from disk again; what was typed in it is dropped.
  function reload() {
    if (!tab) return;
    stamps.current.delete(tabKey(tab));
    const version = serial.current++;
    setTabs((now) => now.map((t) => (t.path === tab.path ? { ...t, version } : t)));
    setDirty((now) => now.filter((p) => p !== tab.path));
    setTrouble(null);
  }

  const isDirty = tab !== null && dirty.includes(tab.path);
  const mine = trouble && tab && trouble.path === tab.path ? trouble : null;

  return (
    <div className="flex min-h-0 flex-1">
      <aside className="flex w-56 shrink-0 flex-col border-r bg-card/40">
        <FileTree dotId={dot.id} active={active} onOpen={open} />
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
              const selected = t.path === active;
              const changed = dirty.includes(t.path);
              const name = baseName(t.path);
              return (
                <div
                  key={t.path}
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
                    onClick={() => setActive(t.path)}
                    className="flex items-center gap-1.5 py-1.5 pr-1 pl-3 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                  >
                    {name}
                    {changed && <span aria-hidden className="size-1.5 rounded-full bg-needs" />}
                  </button>
                  <button
                    type="button"
                    aria-label={`Close ${name}`}
                    title="Close"
                    onClick={() => (changed ? setClosing(t.path) : close(t.path))}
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
                ? `${baseName(mine.path)} changed on disk since you opened it. Your changes are not saved.`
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
              />
            </div>
          )}
        </div>
        {tab && file.data?.state === "text" && (
          <footer className="flex shrink-0 items-center gap-3 border-t px-3 py-1 text-xs text-muted-foreground">
            <span className="min-w-0 flex-1 truncate" title={tab.path}>
              {tab.path}
            </span>
            <span>{languageLabel(languageOf(tab.path))}</span>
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
      </section>
      <AlertDialog open={closing !== null} onOpenChange={(o) => !o && setClosing(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Close without saving?</AlertDialogTitle>
            <AlertDialogDescription>
              {closing ? baseName(closing) : "This file"} has changes that are not saved. They are
              lost if you close it.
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
