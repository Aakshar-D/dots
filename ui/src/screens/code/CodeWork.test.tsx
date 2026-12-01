import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { CodeListing, CodeStatus, Dot, SearchResults } from "@/api/types";
import { backend } from "@/test/backend";
import { sample } from "@/test/fixtures";
import { renderApp } from "@/test/render";

// The real editor draws with layout jsdom does not have (its own test covers it). This one
// shows the file's text, says where it was asked to put the cursor, and is dirty once typed in.
vi.mock("./CodeEditor", () => ({
  look: [],
  CodeEditor: (props: {
    docKey: string;
    name: string;
    text: string;
    onDirty: (key: string, dirty: boolean) => void;
    reveal?: { key: string; line: number; column: number } | null;
  }) => (
    <textarea
      key={props.docKey}
      aria-label={`Editor, ${props.name}`}
      defaultValue={props.text}
      data-reveal={
        props.reveal?.key === props.docKey ? `${props.reveal.line}:${props.reveal.column}` : ""
      }
      onChange={() => props.onDirty(props.docKey, true)}
    />
  ),
}));

const dot: Dot = { ...sample.dot, id: "d1", name: "nightly-tests", workdir: "C:/work/app" };

const FOLDERS: Record<string, CodeListing> = {
  "": {
    entries: [
      { name: "src", dir: true, size: 0 },
      { name: "README.md", dir: false, size: 8 },
    ],
    truncated: false,
  },
  src: { entries: [{ name: "main.rs", dir: false, size: 13 }], truncated: false },
};

const STATUS: CodeStatus = {
  git: true,
  files: [
    { path: "README.md", mark: "modified" },
    { path: "src/main.rs", mark: "untracked" },
  ],
  truncated: false,
};

const FOUND: SearchResults = {
  matches: [
    { path: "README.md", line: 1, column: 3, text: "# Hello" },
    { path: "src/main.rs", line: 2, column: 5, text: "hello();" },
    { path: "src/main.rs", line: 9, column: 1, text: "hello_again();" },
  ],
  truncated: false,
};

/// The Code screen of the sol, with a folder git has two changes in.
async function open(status: CodeStatus = STATUS) {
  backend.on("list_dots", () => [dot]);
  backend.on("code_list", (args) => FOLDERS[args.dir as string] ?? { entries: [], truncated: false });
  backend.on("code_read", (args) => ({ state: "text", text: `text of ${String(args.path)}\n`, stamp: "s1" }));
  backend.on("code_status", () => status);
  backend.on("code_search", () => FOUND);
  backend.on("code_create", () => null);
  backend.on("code_rename", () => null);
  backend.on("code_delete", () => null);
  const view = renderApp("/code/d1");
  expect(await screen.findByRole("heading", { name: "Code" })).toBeVisible();
  return view;
}

const tree = () => screen.findByRole("navigation", { name: "Files" });
const row = async (name: string | RegExp) => within(await tree()).findByRole("button", { name });

/// Opens the menu of the entry `name` and picks `item`.
async function act(user: Awaited<ReturnType<typeof open>>["user"], name: string, item: string) {
  await user.click(await row(`Actions for ${name}`));
  await user.click(await screen.findByRole("menuitem", { name: item }));
}

describe("the Code screen's tree", () => {
  it("marks the files git says changed, and the folders they are in", async () => {
    const { user } = await open();
    expect(await row("README.md, changed")).toHaveTextContent("M");
    const src = await row("src, has changes");
    await user.click(src);
    expect(await row("main.rs, new")).toHaveTextContent("U");
    expect(backend.callsTo("code_status")).toEqual([{ dotId: "d1" }]);
  });

  it("shows no marks in a folder that is no repository", async () => {
    await open({ git: false, files: [], truncated: false });
    expect(await row("README.md")).toBeVisible();
    expect(await row("src")).toBeVisible();
  });

  it("makes a file from the button on top and opens it", async () => {
    const { user } = await open();
    await row("src, has changes");
    const listed = backend.callsTo("code_list").length;
    await user.click(screen.getByRole("button", { name: "New file" }));
    const dialog = await screen.findByRole("dialog", { name: "New file" });
    const create = within(dialog).getByRole("button", { name: "Create" });
    expect(create).toBeDisabled();
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "notes.md");
    await user.click(create);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(backend.callsTo("code_create")).toEqual([{ dotId: "d1", path: "notes.md", dir: false }]);
    expect(await screen.findByRole("tab", { name: "notes.md" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    // The folder is listed again, so the new file shows.
    await waitFor(() => expect(backend.callsTo("code_list").length).toBeGreaterThan(listed));
  });

  it("makes a folder inside a folder from that folder's menu", async () => {
    const { user } = await open();
    await act(user, "src", "New folder here");
    const dialog = await screen.findByRole("dialog", { name: "New folder in src" });
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "lib{Enter}");
    await waitFor(() =>
      expect(backend.callsTo("code_create")).toEqual([{ dotId: "d1", path: "src/lib", dir: true }]),
    );
    // A folder is not opened in a tab.
    expect(screen.queryByRole("tablist")).toBeNull();
  });

  it("shows the core's refusal of a name under the box and keeps the box open", async () => {
    const { user } = await open();
    backend.on("code_create", () => {
      throw { kind: "conflict", message: "README.md is there already" };
    });
    await user.click(screen.getByRole("button", { name: "New file" }));
    const dialog = await screen.findByRole("dialog", { name: "New file" });
    const name = within(dialog).getByRole("textbox", { name: "Name" });
    await user.type(name, "README.md{Enter}");
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("README.md is there already");
    expect(name).toBeInvalid();
    // Typing again clears it.
    await user.type(name, "x");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("renames a file from its menu and closes the tab of its old path", async () => {
    const { user } = await open();
    await user.click(await row("README.md, changed"));
    await screen.findByRole("tab", { name: "README.md" });
    await act(user, "README.md", "Rename");
    const dialog = await screen.findByRole("dialog", { name: "Rename README.md" });
    const name = within(dialog).getByRole("textbox", { name: "Name" });
    expect(name).toHaveValue("README.md");
    // The same name is no rename.
    expect(within(dialog).getByRole("button", { name: "Rename" })).toBeDisabled();
    await user.clear(name);
    await user.type(name, "docs/GUIDE.md{Enter}");
    await waitFor(() =>
      expect(backend.callsTo("code_rename")).toEqual([
        { dotId: "d1", from: "README.md", to: "docs/GUIDE.md" },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("tab", { name: "README.md" })).toBeNull());
  });

  it("deletes a folder from its menu and closes the tabs of the files in it", async () => {
    const { user } = await open();
    await user.click(await row("src, has changes"));
    await user.click(await row("main.rs, new"));
    await screen.findByRole("tab", { name: "main.rs" });
    await user.click(await row("README.md, changed"));
    await act(user, "src", "Delete");
    await waitFor(() => expect(backend.callsTo("code_delete")).toEqual([{ dotId: "d1", path: "src" }]));
    await waitFor(() => expect(screen.queryByRole("tab", { name: "main.rs" })).toBeNull());
    // The other file's tab stays.
    expect(screen.getByRole("tab", { name: "README.md" })).toBeVisible();
  });

  it("does nothing when the person says no to a delete, and says why another one failed", async () => {
    const { user } = await open();
    backend.on("code_delete", () => {
      throw { kind: "cancelled", message: "nothing was deleted" };
    });
    await user.click(await row("README.md, changed"));
    await act(user, "README.md", "Delete");
    await waitFor(() => expect(backend.callsTo("code_delete")).toHaveLength(1));
    expect(screen.getByRole("tab", { name: "README.md" })).toBeVisible();
    expect(screen.queryByText("nothing was deleted")).toBeNull();

    backend.on("code_delete", () => {
      throw { kind: "internal", message: "the file is in use" };
    });
    await act(user, "README.md", "Delete");
    expect(await screen.findByText("the file is in use")).toBeVisible();
  });

  it("does not rename or delete a file whose tab has changes that are not saved", async () => {
    const { user } = await open();
    await user.click(await row("README.md, changed"));
    await user.type(await screen.findByRole("textbox", { name: "Editor, README.md" }), "x");
    await screen.findByRole("tab", { name: "README.md, not saved" });
    await act(user, "README.md", "Delete");
    expect(await screen.findByText("Save or close README.md first.")).toBeVisible();
    await act(user, "README.md", "Rename");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(backend.callsTo("code_delete")).toHaveLength(0);
    expect(backend.callsTo("code_rename")).toHaveLength(0);
  });
});

describe("the Code screen's search", () => {
  const box = () => screen.findByRole("searchbox", { name: "Search in files" });

  it("searches once the typing pauses and lists the lines by file", async () => {
    const { user } = await open();
    await user.click(screen.getByRole("button", { name: "Search" }));
    expect(await screen.findByText(/Type at least 2 characters/)).toBeVisible();
    await user.type(await box(), "h");
    await new Promise((r) => setTimeout(r, 400));
    expect(backend.callsTo("code_search")).toHaveLength(0);
    await user.type(await box(), "ello");
    expect(await screen.findByText("3 lines in 2 files")).toBeVisible();
    expect(backend.callsTo("code_search")).toEqual([
      { dotId: "d1", query: "hello", caseSensitive: false },
    ]);
    const file = screen.getByRole("region", { name: "src/main.rs" });
    expect(within(file).getAllByRole("button").map((b) => b.textContent)).toEqual([
      "2hello();",
      "9hello_again();",
    ]);
  });

  it("opens the file of a match with the cursor at its line", async () => {
    const { user } = await open();
    await user.click(screen.getByRole("button", { name: "Search" }));
    await user.type(await box(), "hello");
    await user.click(await screen.findByRole("button", { name: "src/main.rs, line 2: hello();" }));
    const editor = await screen.findByRole("textbox", { name: "Editor, main.rs" });
    await waitFor(() => expect(editor).toHaveAttribute("data-reveal", "2:5"));
    expect(screen.getByRole("tab", { name: "main.rs" })).toHaveAttribute("aria-selected", "true");
    // Another match in the same file moves the cursor in the tab that is open.
    await user.click(screen.getByRole("button", { name: "src/main.rs, line 9: hello_again();" }));
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Editor, main.rs" })).toHaveAttribute(
        "data-reveal",
        "9:1",
      ),
    );
    expect(screen.getAllByRole("tab")).toHaveLength(1);
  });

  it("searches again with case when Match case is pressed", async () => {
    const { user } = await open();
    await user.click(screen.getByRole("button", { name: "Search" }));
    await user.type(await box(), "hello");
    await screen.findByText("3 lines in 2 files");
    const toggle = screen.getByRole("button", { name: "Match case" });
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    await user.click(toggle);
    await waitFor(() =>
      expect(backend.callsTo("code_search").at(-1)).toEqual({
        dotId: "d1",
        query: "hello",
        caseSensitive: true,
      }),
    );
    expect(toggle).toHaveAttribute("aria-pressed", "true");
  });

  it("says when nothing is found and when there is more than it shows", async () => {
    const { user } = await open();
    backend.on("code_search", (args) =>
      args.query === "zzz"
        ? { matches: [], truncated: false }
        : { matches: FOUND.matches.slice(0, 1), truncated: true },
    );
    await user.click(screen.getByRole("button", { name: "Search" }));
    await user.type(await box(), "zzz");
    expect(await screen.findByText("Nothing found.")).toBeVisible();
    await user.clear(await box());
    await user.type(await box(), "hello");
    expect(
      await screen.findByText("1 line in 1 file. There are more: search for something longer."),
    ).toBeVisible();
  });
});
