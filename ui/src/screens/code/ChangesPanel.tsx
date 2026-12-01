import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { GitCompare } from "lucide-react";
import { Link } from "react-router";

import { commands } from "@/api/commands";
import type { FileDiff, FileStatus, ReviewRun } from "@/api/types";
import { ErrorNote } from "@/components/ErrorNote";
import { ReviewActions } from "@/components/ReviewActions";
import { relativeTime } from "@/lib/format";

/// What a tab that shows a run's change to one file is called.
export function diffId(runId: string, path: string): string {
  return `diff:${runId}:${path}`;
}

const STATUS: Record<FileStatus, { letter: string; word: string; tone: string }> = {
  added: { letter: "A", word: "added", tone: "text-success" },
  modified: { letter: "M", word: "changed", tone: "text-needs" },
  deleted: { letter: "D", word: "deleted", tone: "text-destructive" },
  renamed: { letter: "R", word: "renamed", tone: "text-needs" },
};

/// The sol's runs that wait for review, each with the files it changed. A file opens as a diff;
/// a run is marked reviewed (or its worktree discarded) from here, as in the Inbox.
export function ChangesPanel(props: {
  runs: ReviewRun[];
  /// The open tab, marked in the list.
  active: string | null;
  onOpen: (runId: string, path: string) => void;
}) {
  if (props.runs.length === 0) {
    return (
      <p className="flex items-start gap-2 p-3 text-[13px] text-muted-foreground">
        <GitCompare aria-hidden className="mt-0.5 size-4 shrink-0" />
        No run of this sol waits for review.
      </p>
    );
  }
  return (
    <div className="min-h-0 flex-1 overflow-auto text-[13px]">
      {props.runs.map((run) => (
        <RunChanges key={run.id} {...props} run={run} />
      ))}
    </div>
  );
}

function RunChanges(props: {
  run: ReviewRun;
  active: string | null;
  onOpen: (runId: string, path: string) => void;
}) {
  const { run } = props;
  // A worktree run is compared with the commit it started from; a folder run has a checkpoint.
  const worktree = run.branch !== null;
  const diff = useQuery({
    queryKey: ["code", "run-files", run.id],
    queryFn: async () =>
      worktree ? commands.worktreeDiff(run.id) : (await commands.runChangesPreview(run.id)).diff,
  });
  const title = run.summary?.split("\n")[0]?.trim() || "Run";
  return (
    <section aria-label={`Changes of the run ${title}`} className="border-b py-2">
      <header className="flex flex-col gap-1 px-3">
        <Link to={`/runs/${run.id}`} title="Open the run" className="truncate font-medium hover:underline">
          {title}
        </Link>
        <span className="text-xs text-muted-foreground">
          {relativeTime(run.ended_at ?? run.started_at)}
          {worktree && run.branch ? ` · ${run.branch}` : ""}
        </span>
        <div className="flex flex-wrap gap-1.5 py-1">
          <ReviewActions
            runId={run.id}
            branch={run.branch}
            canReview
            canDiscard={run.worktree_exists}
          />
        </div>
      </header>
      {diff.isPending ? (
        <p className="px-3 py-1 text-muted-foreground">Loading…</p>
      ) : diff.isError ? (
        <div className="px-3 py-1">
          <ErrorNote error={diff.error} />
        </div>
      ) : diff.data.files.length === 0 ? (
        <p className="px-3 py-1 text-muted-foreground">
          {diff.data.exists ? "This run changed no files." : "The run's worktree was removed."}
        </p>
      ) : (
        <ul aria-label="Changed files">
          {diff.data.files.map((file) => (
            <ChangedFile key={file.path} {...props} file={file} />
          ))}
          {diff.data.truncated && (
            <li className="px-3 py-1 text-muted-foreground">More files changed than are listed.</li>
          )}
        </ul>
      )}
    </section>
  );
}

function ChangedFile(props: {
  run: ReviewRun;
  file: FileDiff;
  active: string | null;
  onOpen: (runId: string, path: string) => void;
}) {
  const { run, file } = props;
  const status = STATUS[file.status];
  const current = props.active === diffId(run.id, file.path);
  const name = file.path.slice(file.path.lastIndexOf("/") + 1);
  const folder = file.path.slice(0, file.path.length - name.length);
  return (
    <li>
      <button
        type="button"
        aria-label={`${file.path}, ${status.word}`}
        aria-current={current ? "true" : undefined}
        title={file.path}
        onClick={() => props.onOpen(run.id, file.path)}
        className={cn(
          "flex w-full items-center gap-2 py-0.5 pr-2 pl-3 text-left hover:bg-accent focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring",
          current && "bg-accent font-medium text-accent-foreground",
        )}
      >
        <span aria-hidden className={cn("w-3 shrink-0 font-mono text-xs font-semibold", status.tone)}>
          {status.letter}
        </span>
        <span className="truncate">{name}</span>
        {folder && <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{folder}</span>}
      </button>
    </li>
  );
}
