import { act, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { CodeListing, Dot, ServerInfo } from "@/api/types";
import { backend } from "@/test/backend";
import { sample } from "@/test/fixtures";
import { renderApp } from "@/test/render";

import type { HelpSession } from "./lsp";

// The real editor draws with layout jsdom does not have. This one says whether it was given
// language help.
vi.mock("./CodeEditor", () => ({
  look: [],
  CodeEditor: (props: { name: string; text: string; help?: unknown }) => (
    <textarea
      aria-label={`Editor, ${props.name}`}
      defaultValue={props.text}
      data-help={props.help ? "on" : "off"}
    />
  ),
}));

/// The sessions the screen started, newest last, and how each start was asked for.
const started: { args: unknown[]; session: HelpSession; exit: () => void }[] = [];
/// What the next start does instead of starting, when set.
let refuse: unknown = null;

vi.mock("./lsp", async (original) => ({
  ...(await original<typeof import("./lsp")>()),
  startHelp: async (dotId: string, server: ServerInfo, root: string, onExit: () => void) => {
    if (refuse) throw refuse;
    const session: HelpSession = {
      server,
      extensionFor: (path) => (path.endsWith(".rs") ? [] : null),
      stop: vi.fn(),
    };
    started.push({ args: [dotId, server.id, root], session, exit: onExit });
    return session;
  },
}));

beforeEach(() => {
  started.length = 0;
  refuse = null;
});

const dot: Dot = { ...sample.dot, id: "d1", name: "nightly-tests", workdir: "C:/work/app" };
const FILES: CodeListing = {
  entries: [
    { name: "main.rs", dir: false, size: 13 },
    { name: "app.ts", dir: false, size: 13 },
    { name: "README.md", dir: false, size: 8 },
  ],
  truncated: false,
};
const SERVERS: ServerInfo[] = [
  { id: "rust", name: "rust-analyzer", languages: ["rust"], found: true },
  {
    id: "typescript",
    name: "TypeScript language server",
    languages: ["javascript", "typescript", "tsx"],
    found: false,
  },
];

/// The Code screen with the file `name` open.
async function open(name: string) {
  backend.on("list_dots", () => [dot]);
  backend.on("code_list", () => FILES);
  backend.on("code_read", () => ({ state: "text", text: "text\n", stamp: "s1" }));
  backend.on("code_status", () => ({ git: false, files: [], truncated: false }));
  backend.on("lsp_servers", () => SERVERS);
  const view = renderApp("/code/d1");
  await view.user.click(await screen.findByRole("button", { name }));
  const editor = await screen.findByRole("textbox", { name: `Editor, ${name}` });
  return { ...view, editor };
}

const helpButton = () => screen.findByRole("button", { name: "Language help" });

describe("language help on the Code screen", () => {
  it("is off until asked for, then starts the file's server in the sol's folder", async () => {
    const { user, editor } = await open("main.rs");
    const button = await helpButton();
    expect(button).toHaveAttribute("aria-pressed", "false");
    expect(button).toHaveAttribute("title", "Completions and problems from rust-analyzer.");
    expect(editor).toHaveAttribute("data-help", "off");
    expect(started).toHaveLength(0);
    await user.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "true"));
    expect(started.map((s) => s.args)).toEqual([["d1", "rust", "C:/work/app"]]);
    expect(screen.getByRole("textbox", { name: "Editor, main.rs" })).toHaveAttribute(
      "data-help",
      "on",
    );
    expect(button).toHaveAttribute("title", "rust-analyzer is running. Press to stop it.");
  });

  it("stops the server when pressed again", async () => {
    const { user } = await open("main.rs");
    const button = await helpButton();
    await user.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "true"));
    await user.click(button);
    expect(button).toHaveAttribute("aria-pressed", "false");
    expect(started[0]!.session.stop).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("textbox", { name: "Editor, main.rs" })).toHaveAttribute(
      "data-help",
      "off",
    );
  });

  it("cannot be asked for when the server is not installed, and says which one", async () => {
    await open("app.ts");
    const button = await helpButton();
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute(
      "title",
      "TypeScript language server is not installed on this PC.",
    );
  });

  it("is not offered for a file no server reads", async () => {
    await open("README.md");
    expect(screen.getByRole("button", { name: "Save" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "Language help" })).toBeNull();
  });

  it("stays off without a word when the person says no, and says why another start failed", async () => {
    const { user } = await open("main.rs");
    const button = await helpButton();
    refuse = { kind: "cancelled", message: "no language server was started" };
    await user.click(button);
    await waitFor(() => expect(button).toBeEnabled());
    expect(button).toHaveAttribute("aria-pressed", "false");
    expect(screen.queryByText("no language server was started")).toBeNull();

    refuse = { kind: "not_found", message: "rust-analyzer is not installed on this PC" };
    await user.click(button);
    expect(await screen.findByText("rust-analyzer is not installed on this PC")).toBeVisible();
    expect(button).toHaveAttribute("aria-pressed", "false");
  });

  it("goes off and says so when the server ended by itself", async () => {
    const { user } = await open("main.rs");
    const button = await helpButton();
    await user.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "true"));
    act(() => started[0]!.exit());
    expect(await screen.findByText("rust-analyzer ended.")).toBeVisible();
    expect(button).toHaveAttribute("aria-pressed", "false");
    // It can be started again.
    await user.click(button);
    await waitFor(() => expect(started).toHaveLength(2));
  });

  it("stops its servers when the screen is left", async () => {
    const { user, router } = await open("main.rs");
    const button = await helpButton();
    await user.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "true"));
    await act(() => router.navigate("/usage"));
    await waitFor(() => expect(started[0]!.session.stop).toHaveBeenCalledTimes(1));
  });
});
