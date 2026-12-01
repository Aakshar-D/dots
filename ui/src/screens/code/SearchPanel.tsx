import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { useState } from "react";

import { commands } from "@/api/commands";
import type { SearchMatch } from "@/api/types";
import { ErrorNote } from "@/components/ErrorNote";
import { Input } from "@/components/ui/input";
import { useDebounced } from "@/lib/use-debounced";

/// The fewest characters worth a search.
const MIN_QUERY = 2;

/// The matches of each file, in the order they came.
function byFile(matches: SearchMatch[]): [string, SearchMatch[]][] {
  const files = new Map<string, SearchMatch[]>();
  for (const match of matches) {
    const list = files.get(match.path) ?? [];
    list.push(match);
    files.set(match.path, list);
  }
  return [...files];
}

/// Search across the files of the sol's folder. A match opens its file at that line.
export function SearchPanel(props: {
  dotId: string;
  onOpen: (path: string, line: number, column: number) => void;
}) {
  const [text, setText] = useState("");
  const [matchCase, setMatchCase] = useState(false);
  // Not on every key: once the typing has paused.
  const query = useDebounced(text.trim(), 300);
  const enough = query.length >= MIN_QUERY;
  const results = useQuery({
    queryKey: ["code", props.dotId, "search", query, matchCase],
    queryFn: () => commands.codeSearch(props.dotId, query, matchCase),
    enabled: enough,
  });
  const files = results.data ? byFile(results.data.matches) : [];
  const count = results.data?.matches.length ?? 0;

  return (
    <div className="flex min-h-0 flex-1 flex-col text-[13px]">
      <div className="flex shrink-0 items-center gap-1 border-b p-2">
        <Input
          type="search"
          aria-label="Search in files"
          placeholder="Search in files"
          value={text}
          onChange={(e) => setText(e.target.value)}
          className="h-7 min-w-0 flex-1 text-[13px]"
        />
        <button
          type="button"
          aria-pressed={matchCase}
          aria-label="Match case"
          title="Match case"
          onClick={() => setMatchCase((on) => !on)}
          className={cn(
            "flex size-7 shrink-0 items-center justify-center rounded-md text-xs font-semibold focus-visible:outline-2 focus-visible:outline-ring",
            matchCase
              ? "bg-accent text-accent-foreground"
              : "text-muted-foreground hover:bg-accent",
          )}
        >
          Aa
        </button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {!enough ? (
          <p className="p-3 text-muted-foreground">
            Type at least {MIN_QUERY} characters. Files git ignores are not searched.
          </p>
        ) : results.isPending ? (
          <p className="p-3 text-muted-foreground">Searching…</p>
        ) : results.isError ? (
          <div className="p-2">
            <ErrorNote error={results.error} />
          </div>
        ) : count === 0 ? (
          <p role="status" className="p-3 text-muted-foreground">
            Nothing found.
          </p>
        ) : (
          <>
            <p role="status" className="px-3 py-1.5 text-xs text-muted-foreground">
              {count === 1 ? "1 line" : `${count} lines`} in{" "}
              {files.length === 1 ? "1 file" : `${files.length} files`}
              {results.data.truncated && ". There are more: search for something longer."}
            </p>
            {files.map(([path, matches]) => {
              const name = path.slice(path.lastIndexOf("/") + 1);
              const folder = path.slice(0, path.length - name.length);
              return (
                <section key={path} aria-label={path} className="pb-1">
                  <h3 className="flex items-baseline gap-2 px-3 py-0.5" title={path}>
                    <span className="truncate font-medium">{name}</span>
                    {folder && (
                      <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">
                        {folder}
                      </span>
                    )}
                  </h3>
                  <ul>
                    {matches.map((match) => (
                      <li key={match.line}>
                        <button
                          type="button"
                          aria-label={`${path}, line ${match.line}: ${match.text}`}
                          onClick={() => props.onOpen(path, match.line, match.column)}
                          className="flex w-full items-baseline gap-2 py-0.5 pr-2 pl-5 text-left hover:bg-accent focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
                        >
                          <span className="w-7 shrink-0 text-right font-mono text-xs text-muted-foreground">
                            {match.line}
                          </span>
                          <span className="truncate font-mono text-xs">{match.text}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              );
            })}
          </>
        )}
      </div>
    </div>
  );
}
