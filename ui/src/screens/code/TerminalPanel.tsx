// The Code screen's terminal: a shell in the sol's folder, drawn by xterm.js. What the shell
// prints arrives as `terminal` events; what is typed goes to it as writes.
import "@xterm/xterm/css/xterm.css";

import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import { X } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { CommandError, commands, toCommandError } from "@/api/commands";
import { onTerminalEvent } from "@/api/events";
import type { TerminalEvent } from "@/api/types";
import { Button } from "@/components/ui/button";

/// The terminal's colours, from the theme's own variables as they are now.
function colours() {
  const style = getComputedStyle(document.documentElement);
  const read = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    background: read("--card", "#ffffff"),
    foreground: read("--foreground", "#000000"),
    cursor: read("--foreground", "#000000"),
    cursorAccent: read("--card", "#ffffff"),
    selectionBackground: read("--sidebar-accent", "#cccccc"),
  };
}

/// Where the terminal is: starting, running, ended, or not opened and why.
type State =
  | { at: "opening" }
  | { at: "open" }
  | { at: "ended"; code: number | null }
  | { at: "refused"; message: string };

/// One terminal in the folder of the sol `dotId`. Closing the panel ends its shell.
export function TerminalPanel({ dotId, onClose }: { dotId: string; onClose: () => void }) {
  const host = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<State>({ at: "opening" });
  /// Grows to start a new shell after one ended or was refused.
  const [round, setRound] = useState(0);

  useEffect(() => {
    let alive = true;
    let id: string | null = null;
    // What arrives before the shell's id is known: it may be this terminal's first lines.
    let early: TerminalEvent[] = [];
    const term = new Terminal({
      cursorBlink: true,
      fontFamily: "ui-monospace, 'Cascadia Code', Consolas, Menlo, monospace",
      fontSize: 13,
      theme: colours(),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host.current!);
    fit.fit();

    const take = (event: TerminalEvent) => {
      if (event.id !== id) return;
      if (event.kind === "output") term.write(event.data);
      else setState({ at: "ended", code: event.code });
    };
    const listening = onTerminalEvent((event) => {
      if (id === null) early.push(event);
      else take(event);
    });
    const typed = term.onData((data) => {
      if (id !== null) commands.terminalWrite(id, data).catch(() => {});
    });

    // Later than this effect, so that the effect run twice in development asks once.
    const starting = setTimeout(async () => {
      try {
        await listening;
        const opened = await commands.terminalOpen(dotId, term.cols, term.rows);
        if (!alive) {
          commands.terminalClose(opened).catch(() => {});
          return;
        }
        id = opened;
        setState({ at: "open" });
        early.forEach(take);
        early = [];
        term.focus();
      } catch (e) {
        if (!alive) return;
        const error = e instanceof CommandError ? e : toCommandError(e);
        setState({
          at: "refused",
          message: error.kind === "cancelled" ? "No terminal was opened." : error.message,
        });
      }
    }, 0);

    // The shell is told the size the panel shows it at.
    const sized = new ResizeObserver(() => {
      const before = `${term.cols}x${term.rows}`;
      fit.fit();
      if (id !== null && before !== `${term.cols}x${term.rows}`) {
        commands.terminalResize(id, term.cols, term.rows).catch(() => {});
      }
    });
    sized.observe(host.current!);
    // Light or dark changed: the theme's class on the page.
    const themed = new MutationObserver(() => {
      term.options.theme = colours();
    });
    themed.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });

    return () => {
      alive = false;
      clearTimeout(starting);
      sized.disconnect();
      themed.disconnect();
      typed.dispose();
      void listening.then((unlisten) => unlisten());
      if (id !== null) commands.terminalClose(id).catch(() => {});
      term.dispose();
    };
  }, [dotId, round]);

  const again = () => {
    setState({ at: "opening" });
    setRound((n) => n + 1);
  };

  return (
    <section
      aria-label="Terminal"
      className="flex h-56 shrink-0 flex-col border-t bg-card"
    >
      <header className="flex shrink-0 items-center gap-2 border-b px-3 py-0.5 text-xs text-muted-foreground">
        <span className="font-medium text-foreground">Terminal</span>
        <span role="status" className="min-w-0 flex-1 truncate">
          {state.at === "opening"
            ? "Starting…"
            : state.at === "ended"
              ? state.code === null || state.code === 0
                ? "The shell ended."
                : `The shell ended with code ${state.code}.`
              : state.at === "refused"
                ? state.message
                : ""}
        </span>
        {(state.at === "ended" || state.at === "refused") && (
          <Button variant="outline" size="xs" onClick={again}>
            New terminal
          </Button>
        )}
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label="Close terminal"
          title="Close terminal"
          onClick={onClose}
        >
          <X aria-hidden />
        </Button>
      </header>
      {/* A new shell gets a new screen. */}
      <div key={round} ref={host} data-slot="terminal" className="min-h-0 flex-1 overflow-hidden px-2 py-1" />
    </section>
  );
}
