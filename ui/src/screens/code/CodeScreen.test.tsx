import { screen, waitFor, within } from "@testing-library/react";
import { type Ref, useEffect, useImperativeHandle, useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";

import type { CodeFile, CodeListing, Dot } from "@/api/types";
import { backend } from "@/test/backend";
import { sample } from "@/test/fixtures";
import { renderApp } from "@/test/render";

import type { EditorHandle } from "./CodeEditor";

// The real editor draws with layout jsdom does not have (its own test covers it). This one
// keeps the same promise with a plain text box: a document per key, started from `text` once,
// dirty while it differs from what was saved.
vi.mock("./CodeEditor", () => ({
  CodeEditor(props: {
    ref?: Ref<EditorHandle>;
    docKey: string;
    name: string;
    text: string;
    keep: string[];
    onDirty: (key: string, dirty: boolean) => void;
    onSave: () => void;
  }) {
    const docs = useRef(new Map<string, { now: string; saved: string; saving: string | null }>());
    const [, redraw] = useState(0);
    if (!docs.current.has(props.docKey)) {
      docs.current.set(props.docKey, { now: props.text, saved: props.text, saving: null });
    }
    const doc = docs.current.get(props.docKey)!;
    useImperativeHandle(props.ref, () => ({
      text(key) {
        const d = docs.current.get(key);
        if (!d) return null;
        d.saving = d.now;
        return d.now;
      },
      markSaved(key) {
        const d = docs.current.get(key);
        if (!d || d.saving === null) return;
        d.saved = d.saving;
        d.saving = null;
        props.onDirty(key, d.now !== d.saved);
      },
    }));
    const keep = props.keep.join("\n");
    useEffect(() => {
      const open = new Set(keep.split("\n"));
      for (const key of docs.current.keys()) if (!open.has(key)) docs.current.delete(key);
    }, [keep]);
    return (
      <textarea
        aria-label={`Editor, ${props.name}`}
        value={doc.now}
        onChange={(e) => {
          doc.now = e.target.value;
          props.onDirty(props.docKey, doc.now !== doc.saved);
          redraw((n) => n + 1);
        }}
        onKeyDown={(e) => {
          if (e.ctrlKey && e.key === "s") {
            e.preventDefault();
            props.onSave();
          }
        }}
      />
    );
  },
}));

// The terminal draws with xterm (its own test covers it); here it is only shown or not.
vi.mock("./TerminalPanel", () => ({
  TerminalPanel: (props: { dotId: string; onClose: () => void }) => (
    <section aria-label="Terminal">
      terminal of {props.dotId}
      <button onClick={props.onClose}>Close terminal</button>
    </section>
  ),
}));

const dot: Dot = { ...sample.dot, id: "d1", name: "nightly-tests", workdir: "C:/work/app" };
const other: Dot = { ...sample.dot, id: "d2", name: "writer", workdir: "C:/work/blog" };

const FOLDERS: Record<string, CodeListing> = {
  "": {
    entries: [
      { name: "src", dir: true, size: 0 },
      { name: "logo.png", dir: false, size: 20480 },
      { name: "README.md", dir: false, size: 8 },
    ],
    truncated: false,
  },
  src: { entries: [{ name: "main.rs", dir: false, size: 13 }], truncated: false },
};

const FILES: Record<string, CodeFile> = {
  "README.md": { state: "text", text: "# Hello\n", stamp: "s1" },
  "src/main.rs": { state: "text", text: "fn main() {}\n", stamp: "m1" },
  "logo.png": { state: "binary", size: 20480 },
};

/// The Code screen of `nightly-tests`, the core answering from `FOLDERS` and `files`.
async function open(files: Record<string, CodeFile> = FILES, path = "/code/d1") {
  backend.on("list_dots", () => [dot, other]);
  backend.on("code_list", (args) => FOLDERS[args.dir as string] ?? { entries: [], truncated: false });
  backend.on("code_read", (args) => {
    const file = files[args.path as string];
    if (!file) throw { kind: "not_found", message: `no ${String(args.path)} here` };
    return file;
  });
  const view = renderApp(path);
  expect(await screen.findByRole("heading", { name: "Code" })).toBeVisible();
  return view;
}

const tree = () => screen.findByRole("navigation", { name: "Files" });
const fileButton = async (name: string) => within(await tree()).findByRole("button", { name });
const status = () => screen.getByRole("status");

describe("the Code screen", () => {
  it("is opened from the top of the rail and shows the first sol's folder", async () => {
    backend.on("list_dots", () => [dot, other]);
    backend.on("code_list", (args) => FOLDERS[args.dir as string]!);
    const { user, router } = renderApp("/home");
    const nav = await screen.findByRole("navigation", { name: "Main" });
    const link = within(nav).getByRole("link", { name: "Code" });
    expect(link.closest("[data-rail='top']")).not.toBeNull();
    await user.click(link);
    expect(await screen.findByRole("heading", { name: "Code" })).toBeVisible();
    await waitFor(() => expect(router.state.location.pathname).toBe("/code/d1"));
    expect(screen.getByRole("combobox", { name: "Sol" })).toHaveValue("d1");
    expect(screen.getByText("C:/work/app")).toBeVisible();
    // Folders first, as the core lists them.
    await waitFor(async () =>
      expect(
        within(await tree())
          .getAllByRole("button")
          .map((b) => b.textContent)
          // Each entry also has a menu button, which has no text.
          .filter(Boolean),
      ).toEqual(["src", "logo.png", "README.md"]),
    );
    expect(backend.callsTo("code_list")[0]).toEqual({ dotId: "d1", dir: "" });
  });

  it("reads a folder's files when it is opened, and not before", async () => {
    const { user } = await open();
    const src = await fileButton("src");
    expect(src).toHaveAttribute("aria-expanded", "false");
    expect(backend.callsTo("code_list").map((a) => a.dir)).toEqual([""]);
    await user.click(src);
    expect(src).toHaveAttribute("aria-expanded", "true");
    expect(await fileButton("main.rs")).toBeVisible();
    expect(backend.callsTo("code_list").at(-1)).toEqual({ dotId: "d1", dir: "src" });
    await user.click(src);
    expect(within(await tree()).queryByRole("button", { name: "main.rs" })).toBeNull();
  });

  it("opens files in tabs and keeps what was typed in each", async () => {
    const { user } = await open();
    await user.click(await fileButton("README.md"));
    const readme = await screen.findByRole("textbox", { name: "Editor, README.md" });
    expect(readme).toHaveValue("# Hello\n");
    expect(backend.callsTo("code_read")).toEqual([{ dotId: "d1", path: "README.md" }]);
    expect(await fileButton("README.md")).toHaveAttribute("aria-current", "true");
    expect(status()).toHaveTextContent("Saved");
    await user.type(readme, "more");
    expect(status()).toHaveTextContent("Not saved");
    expect(screen.getByRole("tab", { name: "README.md, not saved" })).toHaveAttribute(
      "aria-selected",
      "true",
    );

    await user.click(await fileButton("src"));
    await user.click(await fileButton("main.rs"));
    expect(await screen.findByRole("textbox", { name: "Editor, main.rs" })).toHaveValue(
      "fn main() {}\n",
    );
    expect(screen.getByText("src/main.rs")).toBeVisible();
    expect(screen.getByText("Rust")).toBeVisible();
    expect(status()).toHaveTextContent("Saved");

    await user.click(screen.getByRole("tab", { name: "README.md, not saved" }));
    expect(await screen.findByRole("textbox", { name: "Editor, README.md" })).toHaveValue(
      "# Hello\nmore",
    );
    // The file was read once: the tab kept it.
    expect(backend.callsTo("code_read").filter((a) => a.path === "README.md")).toHaveLength(1);
  });

  it("saves with the stamp of the read, then with the stamp of the last save", async () => {
    const { user } = await open();
    const stamps = ["s2", "s3"];
    backend.on("code_write", () => ({ stamp: stamps.shift() }));
    await user.click(await fileButton("README.md"));
    const editor = await screen.findByRole("textbox", { name: "Editor, README.md" });
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();
    await user.type(editor, "a");
    await user.click(save);
    await waitFor(() => expect(status()).toHaveTextContent("Saved"));
    expect(backend.callsTo("code_write")).toEqual([
      { dotId: "d1", path: "README.md", text: "# Hello\na", stamp: "s1" },
    ]);
    expect(screen.getByRole("tab", { name: "README.md" })).toBeVisible();
    // Ctrl+S in the editor saves too.
    await user.type(editor, "b");
    await user.keyboard("{Control>}s{/Control}");
    await waitFor(() => expect(backend.callsTo("code_write")).toHaveLength(2));
    expect(backend.callsTo("code_write")[1]).toEqual({
      dotId: "d1",
      path: "README.md",
      text: "# Hello\nab",
      stamp: "s2",
    });
  });

  it("does not overwrite a file that changed on disk until the person says so", async () => {
    const { user } = await open();
    backend.on("code_write", (args) => {
      if (args.stamp !== null) {
        throw { kind: "conflict", message: "README.md changed on disk since it was opened" };
      }
      return { stamp: "s9" };
    });
    await user.click(await fileButton("README.md"));
    await user.type(await screen.findByRole("textbox", { name: "Editor, README.md" }), "mine");
    await user.click(screen.getByRole("button", { name: "Save" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(
      "README.md changed on disk since you opened it. Your changes are not saved.",
    );
    expect(status()).toHaveTextContent("Not saved");
    await user.click(within(alert).getByRole("button", { name: "Overwrite" }));
    await waitFor(() => expect(status()).toHaveTextContent("Saved"));
    expect(backend.callsTo("code_write").at(-1)).toEqual({
      dotId: "d1",
      path: "README.md",
      text: "# Hello\nmine",
      stamp: null,
    });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("reloads a changed file from disk, dropping what was typed", async () => {
    const files = { ...FILES };
    const { user } = await open(files);
    backend.on("code_write", () => {
      throw { kind: "conflict", message: "README.md changed on disk since it was opened" };
    });
    await user.click(await fileButton("README.md"));
    await user.type(await screen.findByRole("textbox", { name: "Editor, README.md" }), "mine");
    await user.click(screen.getByRole("button", { name: "Save" }));
    files["README.md"] = { state: "text", text: "from the sol\n", stamp: "s5" };
    await user.click(await screen.findByRole("button", { name: "Reload from disk" }));
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Editor, README.md" })).toHaveValue(
        "from the sol\n",
      ),
    );
    expect(status()).toHaveTextContent("Saved");
    expect(screen.queryByRole("alert")).toBeNull();
    // The next save carries the new read's stamp.
    backend.on("code_write", () => ({ stamp: "s6" }));
    await user.type(screen.getByRole("textbox", { name: "Editor, README.md" }), "x");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(backend.callsTo("code_write").at(-1)!.stamp).toBe("s5"));
  });

  it("says why a save failed for another reason", async () => {
    const { user } = await open();
    backend.on("code_write", () => {
      throw { kind: "invalid", message: "README.md is read-only" };
    });
    await user.click(await fileButton("README.md"));
    await user.type(await screen.findByRole("textbox", { name: "Editor, README.md" }), "x");
    await user.click(screen.getByRole("button", { name: "Save" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Not saved: README.md is read-only");
    expect(within(alert).queryByRole("button")).toBeNull();
  });

  it("does not open a file that is not text, and keeps the other tabs' changes", async () => {
    const { user } = await open({
      ...FILES,
      "README.md": FILES["README.md"]!,
      "big.log": { state: "too_large", size: 5 * 1024 * 1024 },
    });
    await user.click(await fileButton("README.md"));
    await user.type(await screen.findByRole("textbox", { name: "Editor, README.md" }), "kept");
    await user.click(await fileButton("logo.png"));
    expect(
      await screen.findByText("logo.png is not a text file, so it is not opened here."),
    ).toBeVisible();
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
    await user.click(screen.getByRole("tab", { name: "README.md, not saved" }));
    expect(await screen.findByRole("textbox", { name: "Editor, README.md" })).toHaveValue(
      "# Hello\nkept",
    );
  });

  it("asks before closing a tab with changes, and closes a saved one at once", async () => {
    const { user } = await open();
    await user.click(await fileButton("README.md"));
    await user.click(await fileButton("src"));
    await user.click(await fileButton("main.rs"));
    await screen.findByRole("textbox", { name: "Editor, main.rs" });
    await user.click(screen.getByRole("button", { name: "Close main.rs" }));
    expect(screen.queryByRole("tab", { name: "main.rs" })).toBeNull();
    // The tab beside it is shown.
    const readme = await screen.findByRole("textbox", { name: "Editor, README.md" });
    await user.type(readme, "x");
    await user.click(screen.getByRole("button", { name: "Close README.md" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Close without saving?" });
    await user.click(within(dialog).getByRole("button", { name: "Keep open" }));
    expect(screen.getByRole("tab", { name: "README.md, not saved" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Close README.md" }));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Close file" }),
    );
    await waitFor(() => expect(screen.queryByRole("tablist")).toBeNull());
    expect(await screen.findByText("Pick a file on the left to open it.")).toBeVisible();
    // Opened again, it is read from disk again.
    await user.click(await fileButton("README.md"));
    expect(await screen.findByRole("textbox", { name: "Editor, README.md" })).toHaveValue(
      "# Hello\n",
    );
  });

  it("asks before leaving with changes that are not saved", async () => {
    const { user, router } = await open();
    await user.click(await fileButton("README.md"));
    await user.type(await screen.findByRole("textbox", { name: "Editor, README.md" }), "x");
    // Another sol is another place: the same question.
    await user.selectOptions(screen.getByRole("combobox", { name: "Sol" }), "d2");
    let dialog = await screen.findByRole("alertdialog", { name: "Leave without saving?" });
    expect(dialog).toHaveTextContent("One file has changes that are not saved.");
    await user.click(within(dialog).getByRole("button", { name: "Stay" }));
    expect(router.state.location.pathname).toBe("/code/d1");
    expect(screen.getByRole("textbox", { name: "Editor, README.md" })).toHaveValue("# Hello\nx");

    const nav = screen.getByRole("navigation", { name: "Main" });
    await user.click(within(nav).getByRole("link", { name: "Usage" }));
    dialog = await screen.findByRole("alertdialog", { name: "Leave without saving?" });
    await user.click(within(dialog).getByRole("button", { name: "Leave" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/usage"));
  });

  it("switches to another sol's folder with nothing open", async () => {
    const { user, router } = await open();
    await user.click(await fileButton("README.md"));
    await screen.findByRole("textbox", { name: "Editor, README.md" });
    await user.selectOptions(screen.getByRole("combobox", { name: "Sol" }), "d2");
    await waitFor(() => expect(router.state.location.pathname).toBe("/code/d2"));
    expect(await screen.findByText("C:/work/blog")).toBeVisible();
    expect(screen.queryByRole("tablist")).toBeNull();
    expect(backend.callsTo("code_list").at(-1)).toEqual({ dotId: "d2", dir: "" });
  });

  it("shows the terminal under the editor from its button and from Ctrl+`", async () => {
    const { user } = await open();
    const toggle = screen.getByRole("button", { name: "Terminal" });
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
    await user.click(toggle);
    expect(screen.getByRole("region", { name: "Terminal" })).toHaveTextContent("terminal of d1");
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    // Its own close button closes it too.
    await user.click(screen.getByRole("button", { name: "Close terminal" }));
    expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
    await user.keyboard("{Control>}`{/Control}");
    expect(screen.getByRole("region", { name: "Terminal" })).toBeVisible();
    await user.keyboard("{Control>}`{/Control}");
    expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
  });

  it("lists the folder again on Refresh", async () => {
    const { user } = await open();
    await fileButton("README.md");
    const before = backend.callsTo("code_list").length;
    await user.click(screen.getByRole("button", { name: "Refresh files" }));
    await waitFor(() => expect(backend.callsTo("code_list").length).toBeGreaterThan(before));
  });

  it("says so when the sol's folder cannot be read, and when there is no sol", async () => {
    backend.on("list_dots", () => [dot]);
    backend.on("code_list", () => {
      throw { kind: "not_found", message: "folder C:/work/app no longer exists" };
    });
    const first = renderApp("/code/d1");
    expect(await screen.findByText("folder C:/work/app no longer exists")).toBeVisible();
    first.unmount();

    backend.on("list_dots", () => []);
    renderApp("/code");
    expect(
      await screen.findByText("No sols yet. Make a sol on Home, and its folder opens here."),
    ).toBeVisible();
  });
});
