import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { backend } from "@/test/backend";

import { TerminalPanel } from "./TerminalPanel";

/// The screens xterm drew, newest last: what was written to each and what the test types.
const screens: FakeTerminal[] = [];

class FakeTerminal {
  cols = 80;
  rows = 12;
  options: Record<string, unknown>;
  written: string[] = [];
  disposed = false;
  focused = false;
  private listeners: ((data: string) => void)[] = [];
  constructor(options: Record<string, unknown>) {
    this.options = options;
    screens.push(this);
  }
  loadAddon() {}
  open(parent: HTMLElement) {
    parent.dataset.drawn = "yes";
  }
  write(data: string) {
    this.written.push(data);
  }
  onData(listener: (data: string) => void) {
    this.listeners.push(listener);
    return { dispose: () => (this.listeners = []) };
  }
  focus() {
    this.focused = true;
  }
  dispose() {
    this.disposed = true;
  }
  /// The person types `data`.
  type(data: string) {
    for (const listener of this.listeners) listener(data);
  }
}

// xterm draws with layout jsdom does not have.
// Read when a terminal is made, by which time the class above exists.
vi.mock("@xterm/xterm", () => ({
  get Terminal() {
    return FakeTerminal;
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    // Fits the newest screen to the size the test says the panel has now.
    fit() {
      Object.assign(screens.at(-1)!, panel);
    }
  },
}));

/// The size a terminal drawn in the panel gets.
let panel = { cols: 80, rows: 12 };
/// What the panel's size watcher was given, to call when the panel's size changes.
let resized: (() => void) | null = null;

beforeEach(() => {
  screens.length = 0;
  resized = null;
  panel = { cols: 80, rows: 12 };
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resized = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
});

/// The panel for the sol `d1`, the core opening terminals `t1`, `t2`, … in turn.
function mount() {
  let n = 0;
  backend.on("terminal_open", () => `t${++n}`);
  backend.on("terminal_write", () => null);
  backend.on("terminal_resize", () => null);
  backend.on("terminal_close", () => null);
  const onClose = vi.fn();
  const view = render(<TerminalPanel dotId="d1" onClose={onClose} />);
  return { ...view, onClose, user: userEvent.setup() };
}

const opened = () => waitFor(() => expect(screens.at(-1)!.focused).toBe(true));
const status = () => screen.getByRole("status");

describe("the terminal panel", () => {
  it("opens a shell in the sol's folder at the size it is drawn at", async () => {
    mount();
    expect(status()).toHaveTextContent("Starting…");
    await opened();
    expect(backend.callsTo("terminal_open")).toEqual([{ dotId: "d1", cols: 80, rows: 12 }]);
    expect(status()).toBeEmptyDOMElement();
    expect(screen.getByRole("region", { name: "Terminal" })).toBeVisible();
  });

  it("shows what its own shell prints and nothing of another terminal's", async () => {
    mount();
    await opened();
    act(() => {
      backend.emit("terminal", { kind: "output", id: "t1", data: "PS C:/work/app> " });
      backend.emit("terminal", { kind: "output", id: "other", data: "not mine" });
      backend.emit("terminal", { kind: "output", id: "t1", data: "dir\r\n" });
    });
    expect(screens[0]!.written).toEqual(["PS C:/work/app> ", "dir\r\n"]);
  });

  it("sends what is typed to the shell", async () => {
    mount();
    await opened();
    screens[0]!.type("l");
    screens[0]!.type("s\r");
    await waitFor(() =>
      expect(backend.callsTo("terminal_write")).toEqual([
        { id: "t1", data: "l" },
        { id: "t1", data: "s\r" },
      ]),
    );
  });

  it("tells the shell its new size when the panel's size changes", async () => {
    mount();
    await opened();
    // Nothing changed: nothing is sent.
    act(() => resized!());
    expect(backend.callsTo("terminal_resize")).toHaveLength(0);
    panel = { cols: 120, rows: 30 };
    act(() => resized!());
    await waitFor(() =>
      expect(backend.callsTo("terminal_resize")).toEqual([{ id: "t1", cols: 120, rows: 30 }]),
    );
  });

  it("says when the shell ended, and starts a new one when asked", async () => {
    const { user } = mount();
    await opened();
    act(() => backend.emit("terminal", { kind: "exit", id: "t1", code: 3 }));
    expect(status()).toHaveTextContent("The shell ended with code 3.");
    await user.click(screen.getByRole("button", { name: "New terminal" }));
    await waitFor(() => expect(backend.callsTo("terminal_open")).toHaveLength(2));
    await opened();
    expect(screens).toHaveLength(2);
    expect(screens[0]!.disposed).toBe(true);
    // The old shell is told to go, though it has ended: closing twice is not an error.
    expect(backend.callsTo("terminal_close")).toEqual([{ id: "t1" }]);
    act(() => backend.emit("terminal", { kind: "exit", id: "t2", code: 0 }));
    expect(status()).toHaveTextContent("The shell ended.");
  });

  it("says so when the person said no to the terminal, and asks again on New terminal", async () => {
    let asked = 0;
    const { user } = mount();
    backend.on("terminal_open", () => {
      asked += 1;
      if (asked === 1) throw { kind: "cancelled", message: "no terminal was opened" };
      return "t1";
    });
    expect(await screen.findByText("No terminal was opened.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "New terminal" }));
    await opened();
    expect(asked).toBe(2);
    expect(screen.queryByRole("button", { name: "New terminal" })).toBeNull();
  });

  it("says why a terminal could not be opened", async () => {
    mount();
    backend.on("terminal_open", () => {
      throw { kind: "conflict", message: "4 terminals are open already. Close one first." };
    });
    expect(
      await screen.findByText("4 terminals are open already. Close one first."),
    ).toBeVisible();
  });

  it("ends the shell when the panel goes, and closes from its button", async () => {
    const { user, onClose, unmount } = mount();
    await opened();
    await user.click(screen.getByRole("button", { name: "Close terminal" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    unmount();
    await waitFor(() => expect(backend.callsTo("terminal_close")).toEqual([{ id: "t1" }]));
    expect(screens[0]!.disposed).toBe(true);
  });

  it("ends a shell that opened only after the panel was gone", async () => {
    let open!: (id: string) => void;
    const { unmount } = mount();
    backend.on("terminal_open", () => new Promise<string>((resolve) => (open = resolve)));
    await waitFor(() => expect(backend.callsTo("terminal_open")).toHaveLength(1));
    unmount();
    open("late");
    await waitFor(() => expect(backend.callsTo("terminal_close")).toEqual([{ id: "late" }]));
  });
});
