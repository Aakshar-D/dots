import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { ChevronDown, ChevronRight, File, Folder, FolderOpen } from "lucide-react";
import { useState } from "react";

import { commands } from "@/api/commands";
import type { CodeEntry } from "@/api/types";
import { ErrorNote } from "@/components/ErrorNote";
import { keys } from "@/lib/query";

/// `dir` and `name` joined as the core expects a path: `/` between the parts, none in front.
export function joinPath(dir: string, name: string): string {
  return dir ? `${dir}/${name}` : name;
}

/// The files of a sol's folder as a tree. A folder's entries are read when it is first opened.
export function FileTree(props: {
  dotId: string;
  /// The open tab's path, marked in the tree.
  active: string | null;
  onOpen: (path: string) => void;
}) {
  return (
    <nav aria-label="Files" className="min-h-0 flex-1 overflow-auto py-1 text-[13px]">
      <FolderEntries {...props} dir="" depth={0} />
    </nav>
  );
}

type TreeProps = {
  dotId: string;
  active: string | null;
  onOpen: (path: string) => void;
  dir: string;
  depth: number;
};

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
  "flex w-full items-center gap-1 rounded-sm py-0.5 pr-2 text-left hover:bg-accent focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring";

function Entry(props: TreeProps & { entry: CodeEntry }) {
  const { entry, dir, depth, active, onOpen } = props;
  const [open, setOpen] = useState(false);
  const path = joinPath(dir, entry.name);
  const pad = { paddingLeft: 8 + depth * 12 };
  if (!entry.dir) {
    const current = active === path;
    return (
      <li>
        <button
          type="button"
          style={pad}
          aria-current={current ? "true" : undefined}
          title={path}
          onClick={() => onOpen(path)}
          className={cn(ROW, current && "bg-accent font-medium text-accent-foreground")}
        >
          {/* As wide as a folder's arrow, so names line up. */}
          <span className="size-3.5 shrink-0" />
          <File aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
          <span className="truncate">{entry.name}</span>
        </button>
      </li>
    );
  }
  const Arrow = open ? ChevronDown : ChevronRight;
  const Icon = open ? FolderOpen : Folder;
  return (
    <li>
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
      </button>
      {open && <FolderEntries {...props} dir={path} depth={depth + 1} />}
    </li>
  );
}
