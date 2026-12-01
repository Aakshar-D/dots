import { useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import {
  ChevronDown,
  ChevronRight,
  Ellipsis,
  File,
  FilePlus,
  Folder,
  FolderOpen,
  FolderPlus,
} from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { type FormEvent, useState } from "react";
import { toast } from "sonner";

import { CommandError, commands, toCommandError } from "@/api/commands";
import type { CodeEntry, GitMark } from "@/api/types";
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
import { notifyError } from "@/lib/notify";
import { keys } from "@/lib/query";

/// `dir` and `name` joined as the core expects a path: `/` between the parts, none in front.
export function joinPath(dir: string, name: string): string {
  return dir ? `${dir}/${name}` : name;
}

/// The folder a path is in; "" for an entry of the sol's folder itself.
function parentOf(path: string): string {
  const cut = path.lastIndexOf("/");
  return cut < 0 ? "" : path.slice(0, cut);
}

/// What changed in the folder, so the screen can follow: a new file is opened, the tabs of a
/// renamed or deleted file are closed.
export type TreeChange =
  | { kind: "created"; path: string; dir: boolean }
  | { kind: "renamed"; path: string; to: string }
  | { kind: "deleted"; path: string };

const MARK: Record<GitMark, { letter: string; word: string; tone: string }> = {
  modified: { letter: "M", word: "changed", tone: "text-needs" },
  added: { letter: "A", word: "added", tone: "text-success" },
  untracked: { letter: "U", word: "new", tone: "text-success" },
  deleted: { letter: "D", word: "deleted", tone: "text-destructive" },
  conflict: { letter: "!", word: "in conflict", tone: "text-destructive" },
};

/// What the name box is asked for: a new file or folder in `dir`, or a new name for `path`.
type Asking =
  | { kind: "file" | "folder"; dir: string }
  | { kind: "rename"; path: string; dir: boolean };

type Shared = {
  dotId: string;
  /// The open tab's path, marked in the tree.
  active: string | null;
  onOpen: (path: string) => void;
  /// What git says of each changed file, by path.
  marks: Map<string, GitMark>;
  ask: (asking: Asking) => void;
  remove: (path: string) => void;
};

/// The files of a sol's folder as a tree. A folder's entries are read when it is first opened.
/// Each entry has a menu to rename or delete it, and a folder's to make a file or folder in
/// it; the two buttons on top make one in the sol's folder itself.
export function FileTree(props: {
  dotId: string;
  active: string | null;
  onOpen: (path: string) => void;
  marks: Map<string, GitMark>;
  /// Why `path` cannot be renamed or deleted now (a tab of it has unsaved changes), or null.
  blocked: (path: string) => string | null;
  onChange: (change: TreeChange) => void;
}) {
  const { dotId } = props;
  const queryClient = useQueryClient();
  const [asking, setAsking] = useState<Asking | null>(null);

  /// The folder was changed: what is listed, marked and found in it is read again.
  const done = (change: TreeChange) => {
    for (const part of ["dir", "status", "search"]) {
      void queryClient.invalidateQueries({ queryKey: ["code", dotId, part] });
    }
    props.onChange(change);
  };

  const ask = (next: Asking) => {
    const why = next.kind === "rename" ? props.blocked(next.path) : null;
    if (why) toast.error(why);
    else setAsking(next);
  };

  /// The core asks in a native dialog before it deletes; a no is not an error.
  const remove = (path: string) => {
    const why = props.blocked(path);
    if (why) return void toast.error(why);
    commands.codeDelete(dotId, path).then(
      () => done({ kind: "deleted", path }),
      (e) => {
        const error = e instanceof CommandError ? e : toCommandError(e);
        if (error.kind !== "cancelled") notifyError(error);
      },
    );
  };

  const shared: Shared = {
    dotId,
    active: props.active,
    onOpen: props.onOpen,
    marks: props.marks,
    ask,
    remove,
  };
  return (
    <>
      <div className="flex shrink-0 items-center justify-end gap-0.5 border-b px-1 py-0.5">
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label="New file"
          title="New file"
          onClick={() => ask({ kind: "file", dir: "" })}
        >
          <FilePlus aria-hidden />
        </Button>
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label="New folder"
          title="New folder"
          onClick={() => ask({ kind: "folder", dir: "" })}
        >
          <FolderPlus aria-hidden />
        </Button>
      </div>
      <nav aria-label="Files" className="min-h-0 flex-1 overflow-auto py-1 text-[13px]">
        <FolderEntries {...shared} dir="" depth={0} />
      </nav>
      {asking && (
        <NameDialog
          key={JSON.stringify(asking)}
          dotId={dotId}
          asking={asking}
          onClose={() => setAsking(null)}
          onDone={(change) => {
            setAsking(null);
            done(change);
          }}
        />
      )}
    </>
  );
}

/// Asks for a name and makes the file or folder, or renames the entry. The core's refusal (a
/// name that is taken, or is no file name) is shown under the box.
function NameDialog(props: {
  dotId: string;
  asking: Asking;
  onClose: () => void;
  onDone: (change: TreeChange) => void;
}) {
  const { asking, dotId } = props;
  const old = asking.kind === "rename" ? asking.path.slice(asking.path.lastIndexOf("/") + 1) : "";
  const [name, setName] = useState(old);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const where = asking.kind === "rename" ? parentOf(asking.path) : asking.dir;
  const title =
    asking.kind === "rename"
      ? `Rename ${old}`
      : `New ${asking.kind}${where ? ` in ${where}` : ""}`;

  async function submit(e: FormEvent) {
    e.preventDefault();
    const typed = name.trim();
    if (!typed || busy || typed === old) return;
    const path = joinPath(where, typed);
    setBusy(true);
    try {
      if (asking.kind === "rename") {
        await commands.codeRename(dotId, asking.path, path);
        props.onDone({ kind: "renamed", path: asking.path, to: path });
      } else {
        const dir = asking.kind === "folder";
        await commands.codeCreate(dotId, path, dir);
        props.onDone({ kind: "created", path, dir });
      }
    } catch (e) {
      setError((e instanceof CommandError ? e : toCommandError(e)).message);
      setBusy(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && props.onClose()}>
      <DialogContent>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>
              {asking.kind === "rename"
                ? "A name with a folder in front moves it there, as in docs/guide.md."
                : "The name of one file or folder. Nothing is written over."}
            </DialogDescription>
          </DialogHeader>
          <Input
            autoFocus
            aria-label="Name"
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? "name-error" : undefined}
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setError(null);
            }}
          />
          {error && (
            <p id="name-error" role="alert" className="text-sm text-destructive">
              {error}
            </p>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={props.onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={!name.trim() || busy || name.trim() === old}>
              {asking.kind === "rename" ? "Rename" : "Create"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

type TreeProps = Shared & { dir: string; depth: number };

function FolderEntries(props: TreeProps) {
  const { dotId, dir, depth } = props;
  const listing = useQuery({
    queryKey: keys.codeDir(dotId, dir),
    queryFn: () => commands.codeList(dotId, dir),
  });
  const pad = { paddingLeft: 8 + depth * 12 };
  if (listing.isPending) {
    return (
      <p style={pad} className="py-1 text-muted-foreground">
        Loading…
      </p>
    );
  }
  if (listing.isError) {
    return (
      <div className="px-2 py-1">
        <ErrorNote error={listing.error} />
      </div>
    );
  }
  const { entries, truncated } = listing.data;
  if (entries.length === 0) {
    return (
      <p style={pad} className="py-1 text-muted-foreground">
        {depth === 0 ? "This folder is empty." : "Empty"}
      </p>
    );
  }
  return (
    <ul aria-label={dir ? `Files in ${dir}` : undefined}>
      {entries.map((entry) => (
        <Entry key={entry.name} {...props} entry={entry} />
      ))}
      {truncated && (
        <li style={pad} className="py-1 text-muted-foreground">
          More files are here than this list shows.
        </li>
      )}
    </ul>
  );
}

const ROW =
  "flex min-w-0 flex-1 items-center gap-1 rounded-sm py-0.5 pr-1 text-left focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring";
const ITEM =
  "flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 outline-none select-none data-[highlighted]:bg-accent";

/// The menu of one entry: make a file or folder in a folder, rename, delete.
function Actions(props: Shared & { path: string; name: string; dir: boolean }) {
  const { path, dir, ask } = props;
  return (
    <DropdownMenu.Root modal={false}>
      <DropdownMenu.Trigger asChild>
        <button
          type="button"
          aria-label={`Actions for ${props.name}`}
          title="Rename, delete…"
          className="mr-1 flex size-5 shrink-0 items-center justify-center rounded-sm text-muted-foreground opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 hover:bg-muted focus-visible:outline-2 focus-visible:outline-ring data-[state=open]:opacity-100"
        >
          <Ellipsis aria-hidden className="size-3.5" />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="start"
          className="z-50 w-40 rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
        >
          {dir && (
            <>
              <DropdownMenu.Item className={ITEM} onSelect={() => ask({ kind: "file", dir: path })}>
                New file here
              </DropdownMenu.Item>
              <DropdownMenu.Item
                className={ITEM}
                onSelect={() => ask({ kind: "folder", dir: path })}
              >
                New folder here
              </DropdownMenu.Item>
            </>
          )}
          <DropdownMenu.Item className={ITEM} onSelect={() => ask({ kind: "rename", path, dir })}>
            Rename
          </DropdownMenu.Item>
          <DropdownMenu.Item
            className={cn(ITEM, "text-destructive")}
            onSelect={() => props.remove(path)}
          >
            Delete
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

function Entry(props: TreeProps & { entry: CodeEntry }) {
  const { entry, dir, depth, active, onOpen, marks } = props;
  const [open, setOpen] = useState(false);
  const path = joinPath(dir, entry.name);
  const pad = { paddingLeft: 8 + depth * 12 };
  if (!entry.dir) {
    const current = active === path;
    const mark = marks.get(path);
    return (
      <li className={cn("group flex items-center hover:bg-accent", current && "bg-accent")}>
        <button
          type="button"
          style={pad}
          aria-current={current ? "true" : undefined}
          title={path}
          onClick={() => onOpen(path)}
          className={cn(ROW, current && "font-medium text-accent-foreground")}
        >
          {/* As wide as a folder's arrow, so names line up. */}
          <span className="size-3.5 shrink-0" />
          <File aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
          <span className={cn("truncate", mark && MARK[mark].tone)}>{entry.name}</span>
          {mark && (
            <>
              <span className="sr-only">, {MARK[mark].word}</span>
              <span
                aria-hidden
                className={cn("ml-auto pl-1 font-mono text-xs font-semibold", MARK[mark].tone)}
              >
                {MARK[mark].letter}
              </span>
            </>
          )}
        </button>
        <Actions {...props} path={path} name={entry.name} dir={false} />
      </li>
    );
  }
  const Arrow = open ? ChevronDown : ChevronRight;
  const Icon = open ? FolderOpen : Folder;
  // A folder shows that something in it changed.
  let inside = false;
  for (const changed of marks.keys()) {
    if (changed.startsWith(`${path}/`)) {
      inside = true;
      break;
    }
  }
  return (
    <li>
      <div className="group flex items-center hover:bg-accent">
        <button
          type="button"
          style={pad}
          aria-expanded={open}
          title={path}
          onClick={() => setOpen((o) => !o)}
          className={ROW}
        >
          <Arrow aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
          <Icon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
          <span className="truncate">{entry.name}</span>
          {inside && (
            <>
              <span className="sr-only">, has changes</span>
              <span aria-hidden className="ml-auto size-1.5 shrink-0 rounded-full bg-needs" />
            </>
          )}
        </button>
        <Actions {...props} path={path} name={entry.name} dir />
      </div>
      {open && <FolderEntries {...props} dir={path} depth={depth + 1} />}
    </li>
  );
}
