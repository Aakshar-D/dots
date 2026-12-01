import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { LibraryEntry } from "@/api/types";
import { backend, later } from "@/test/backend";
import { sample } from "@/test/fixtures";
import { renderApp } from "@/test/render";

import { nameFromFolder, validName } from "./ContextTab";

const [github, owned, skill, plugin, company] = sample.library as [
  LibraryEntry,
  LibraryEntry,
  LibraryEntry,
  LibraryEntry,
  LibraryEntry,
];
const cancelled = { kind: "cancelled", message: "declined: nothing was run or saved" };

const tool = (name: string, extra: Record<string, unknown> = {}) => ({
  name,
  description: `${name} tool`,
  inputSchema: { type: "object" },
  ...extra,
});

/// A server whose list changed: `seen` has one tool more, one less and one changed.
function changedServer(): LibraryEntry {
  const catalog = {
    ...github.catalog!,
    status: "changed" as const,
    accepted_tools: [tool("keep"), tool("gone"), tool("edit")],
    seen_fingerprint: "fp-seen",
    seen_tools: [
      tool("keep"),
      tool("edit", { description: "other words" }),
      tool("fresh", { annotations: { readOnlyHint: true } }),
    ],
  };
  return { ...github, catalog };
}

function listing(entries: LibraryEntry[]) {
  backend.on("library_list", () => entries);
}

describe("the Library screen", () => {
  it("has a place in the rail between Apps and Teams", async () => {
    renderApp("/library");
    const nav = await screen.findByRole("navigation", { name: "Main" });
    const labels = within(nav)
      .getAllByRole("link")
      .map((l) => l.getAttribute("aria-label"));
    expect(labels).toEqual([
      "Code",
      "Home",
      "Inbox",
      "Intents",
      "Apps",
      "Library",
      "Teams",
      "Connectors",
      "Usage",
      "Settings",
    ]);
    expect(await screen.findByRole("heading", { name: "Library" })).toBeVisible();
  });

  it("lists the servers with their status, their sols and the variables they miss", async () => {
    listing([github, owned, plugin]);
    renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    expect(within(row).getByText("Tools changed")).toBeVisible();
    expect(within(row).getByText("stdio")).toBeVisible();
    expect(within(row).getByText("Not in Personal: GITHUB_TOKEN")).toBeVisible();
    expect(within(row).getByText("Used by nightly-tests")).toBeVisible();
    const fromPlugin = screen.getByRole("listitem", { name: "plugin-pdf-tools-render" });
    expect(within(fromPlugin).getByText("Accepted")).toBeVisible();
    expect(within(fromPlugin).getByText("http")).toBeVisible();
    expect(within(fromPlugin).getByText("Comes with plugin pdf-tools")).toBeVisible();
    // A plugin's server changes with its plugin only.
    expect(within(fromPlugin).queryByRole("button", { name: "Edit" })).toBeNull();
    expect(within(fromPlugin).queryByRole("button", { name: "Remove" })).toBeNull();
  });

  it("shows an unreachable server's error and an unchecked server", async () => {
    const down = {
      ...github,
      missing_variables: [],
      catalog: {
        ...github.catalog!,
        status: "unreachable" as const,
        error: "could not start: nope",
      },
    };
    const fresh = { ...github, id: "x", name: "fresh", missing_variables: [], catalog: null };
    listing([down, fresh]);
    renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    expect(within(row).getByText("Unreachable")).toBeVisible();
    expect(within(row).getByText("could not start: nope")).toBeVisible();
    expect(
      within(screen.getByRole("listitem", { name: "fresh" })).getByText("Unchecked"),
    ).toBeVisible();
  });

  it("checks a server now", async () => {
    listing([github]);
    backend.on("library_check", () => github.catalog);
    const { user } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Check now" }));
    await waitFor(() => expect(backend.callsTo("library_check")).toEqual([{ id: github.id }]));
  });

  it("reloads the list when the core says the Library changed", async () => {
    listing([]);
    renderApp("/library");
    expect(await screen.findByText("No MCP servers yet.")).toBeVisible();
    listing([github]);
    act(() => backend.emit("runtime", { type: "library_updated", item_id: github.id }));
    expect(await screen.findByRole("listitem", { name: "github" })).toBeVisible();
  });

  it("shows a failed load", async () => {
    backend.on("library_list", () => {
      throw { kind: "internal", message: "no database" };
    });
    renderApp("/library");
    expect(await screen.findByRole("alert")).toHaveTextContent("no database");
  });
});

describe("adding a server", () => {
  async function open() {
    const view = renderApp("/library");
    await view.user.click(await screen.findByRole("button", { name: "Add server" }));
    return { ...view, dialog: await screen.findByRole("dialog", { name: "Add MCP server" }) };
  }

  it("tests the connection, shows the tools, and saves accepting what was shown", async () => {
    backend.on("library_probe", () => ({
      fingerprint: "fp-1",
      tools: [tool("read_it", { annotations: { readOnlyHint: true } }), tool("write_it")],
    }));
    backend.on("library_add", () => sample.libraryItems[0]);
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Name"), "files");
    await user.type(within(dialog).getByLabelText("Command"), "npx");
    await user.type(within(dialog).getByLabelText("Arguments"), "-y{Enter}some-server");
    await user.type(within(dialog).getByLabelText("Environment"), "MODE=readonly");
    await user.click(within(dialog).getByRole("button", { name: "Test connection" }));

    const config = {
      kind: "mcp_server",
      config: {
        transport: "stdio",
        command: "npx",
        args: ["-y", "some-server"],
        cwd: null,
        env: { MODE: "readonly" },
      },
    };
    expect(await within(dialog).findByText("read_it")).toBeVisible();
    expect(within(dialog).getByText("write_it tool")).toBeVisible();
    expect(within(dialog).getAllByText("read-only")).toHaveLength(1);
    expect(backend.callsTo("library_probe")).toEqual([{ config: config.config }]);

    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(backend.callsTo("library_add")).toEqual([{ name: "files", config, accept: "fp-1" }]),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("forgets the test when the config changes, so a save accepts nothing it did not show", async () => {
    backend.on("library_probe", () => ({ fingerprint: "fp-1", tools: [tool("a")] }));
    backend.on("library_add", () => sample.libraryItems[0]);
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Name"), "files");
    await user.type(within(dialog).getByLabelText("Command"), "npx");
    await user.click(within(dialog).getByRole("button", { name: "Test connection" }));
    expect(await within(dialog).findByText("a tool")).toBeVisible();
    await user.type(within(dialog).getByLabelText("Command"), "x");
    expect(within(dialog).queryByText("a tool")).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(backend.callsTo("library_add")[0]).toMatchObject({ accept: null }));
  });

  it("saves a server that could not be reached, unchecked", async () => {
    backend.on("library_probe", () => {
      throw { kind: "internal", message: "could not start: SF_TOKEN is not set" };
    });
    backend.on("library_add", () => sample.libraryItems[0]);
    const { user, dialog } = await open();
    await user.selectOptions(within(dialog).getByLabelText("Transport"), "http");
    await user.type(within(dialog).getByLabelText("Name"), "sf");
    await user.type(within(dialog).getByLabelText("URL"), "https://example.com/mcp");
    await user.type(within(dialog).getByLabelText("Headers"), "Authorization: Bearer ${{T}");
    await user.click(within(dialog).getByRole("button", { name: "Test connection" }));
    expect(await within(dialog).findByText("could not start: SF_TOKEN is not set")).toBeVisible();
    expect(within(dialog).getByText(/saved without its tools/i)).toBeVisible();
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(backend.callsTo("library_add")).toEqual([
        {
          name: "sf",
          config: {
            kind: "mcp_server",
            config: {
              transport: "http",
              url: "https://example.com/mcp",
              headers: { Authorization: "Bearer ${T}" },
            },
          },
          accept: null,
        },
      ]),
    );
  });

  it("names the variables that Personal does not have, and says a pasted secret moves there", async () => {
    backend.on("environment_variables", (args) =>
      (args.names as string[]).map((name) => ({ name, set: name !== "NOT_SET" })),
    );
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Command"), "run");
    await user.type(
      within(dialog).getByLabelText("Environment"),
      "A=${{NOT_SET}{Enter}B=${{IS_SET}{Enter}API_TOKEN=abc123",
    );
    expect(
      await within(dialog).findByText("Not in Personal: NOT_SET. Add it in the Env tab."),
    ).toBeVisible();
    expect(within(dialog).getByText(/API_TOKEN looks like a secret.*moves its value to Personal/)).toBeVisible();
    expect(within(dialog).getByText(/reads the variable from Personal/)).toBeVisible();
  });

  it("checks the form before it asks the core", async () => {
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Name"), "Bad Name");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(
      within(dialog).getByText(
        'Use 1 to 40 of a-z, 0-9, _ and -, with no "__" and no "_" at the start or end. "dots" is reserved.',
      ),
    ).toBeVisible();
    expect(within(dialog).getByText("Enter the command to run.")).toBeVisible();
    await user.type(within(dialog).getByLabelText("Environment"), "no-equals");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByText("Line 1 needs the form KEY=VALUE.")).toBeVisible();
    expect(backend.callsTo("library_add")).toEqual([]);
  });

  it("takes a refusal in the native dialog calmly, and a core error where it happened", async () => {
    backend.on("library_probe", () => {
      throw cancelled;
    });
    backend.on("library_add", () => {
      throw { kind: "conflict", message: 'the mcp server "files" already exists' };
    });
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Name"), "files");
    await user.type(within(dialog).getByLabelText("Command"), "npx");
    await user.click(within(dialog).getByRole("button", { name: "Test connection" }));
    expect(await within(dialog).findByText(/You declined. Nothing was tested./)).toBeVisible();
    expect(screen.queryByText(/declined: nothing/)).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("already exists");
    expect(screen.getByRole("dialog", { name: "Add MCP server" })).toBeVisible();
  });

  it("edits a server: the name stays, the config goes to the core, a refusal keeps the form", async () => {
    listing([github]);
    backend.on("library_update", () => {
      throw cancelled;
    });
    const { user } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Edit" }));
    const dialog = await screen.findByRole("dialog", { name: "Edit github" });
    expect(within(dialog).getByLabelText("Name")).toBeDisabled();
    expect(within(dialog).getByLabelText("Command")).toHaveValue("npx");
    expect(within(dialog).getByLabelText("Arguments")).toHaveValue(
      "-y\n@modelcontextprotocol/server-github",
    );
    expect(within(dialog).getByLabelText("Environment")).toHaveValue(
      "GITHUB_TOKEN=${GITHUB_TOKEN}",
    );
    await user.type(within(dialog).getByLabelText("Working folder"), "C:\\work");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(backend.callsTo("library_update")).toEqual([
        {
          id: github.id,
          config: {
            kind: "mcp_server",
            config: { ...github.config, cwd: "C:\\work" },
          },
        },
      ]),
    );
    expect(await within(dialog).findByText(/You declined. Nothing was saved./)).toBeVisible();
    expect(screen.getByRole("dialog", { name: "Edit github" })).toBeVisible();
  });
});

describe("the review of a changed tool list", () => {
  it("shows what was added, removed and changed, and accepts the list that was shown", async () => {
    listing([changedServer()]);
    backend.on("library_accept", () => ({ ...github.catalog!, status: "accepted" }));
    const { user } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Review" }));
    const dialog = await screen.findByRole("dialog", { name: "Tools changed: github" });
    expect(within(dialog).getByText("Added")).toBeVisible();
    expect(within(dialog).getByText("fresh")).toBeVisible();
    expect(within(dialog).getByText("read-only")).toBeVisible();
    expect(within(dialog).getByText("Removed")).toBeVisible();
    expect(within(dialog).getByText("gone")).toBeVisible();
    expect(within(dialog).getByText("Changed")).toBeVisible();
    expect(within(dialog).getByText("edit")).toBeVisible();
    expect(within(dialog).getByText("description changed")).toBeVisible();
    expect(within(dialog).queryByText("keep")).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Accept" }));
    await waitFor(() =>
      expect(backend.callsTo("library_accept")).toEqual([
        { id: github.id, fingerprint: "fp-seen" },
      ]),
    );
  });

  it("says so when the list moved since it was shown", async () => {
    listing([changedServer()]);
    backend.on("library_accept", () => {
      throw { kind: "conflict", message: "the tool list changed again" };
    });
    const { user } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Review" }));
    const dialog = await screen.findByRole("dialog", { name: "Tools changed: github" });
    await user.click(within(dialog).getByRole("button", { name: "Accept" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("changed again");
  });

  it("opens from the Inbox's link and for a server that was never accepted", async () => {
    const changed = changedServer();
    listing([{ ...changed, catalog: { ...changed.catalog!, accepted_tools: null } }]);
    renderApp(`/library?review=${github.id}`);
    const dialog = await screen.findByRole("dialog", { name: "Tools changed: github" });
    expect(within(dialog).getByText("fresh")).toBeVisible();
    expect(within(dialog).getByText("keep")).toBeVisible();
  });
});

describe("removing an item", () => {
  it("asks first and names the sols, then removes it from them", async () => {
    listing([github]);
    backend.on("library_remove", () => null);
    const { user } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("nightly-tests");
    expect(backend.callsTo("library_remove")).toEqual([]);
    await user.click(within(dialog).getByRole("button", { name: "Remove server" }));
    await waitFor(() =>
      expect(backend.callsTo("library_remove")).toEqual([{ id: github.id, confirm: true }]),
    );
  });

  it("does not claim sols use an item no sol uses", async () => {
    listing([{ ...github, used_by: [] }]);
    backend.on("library_remove", () => null);
    const { user } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("No sol uses it.");
    await user.click(within(dialog).getByRole("button", { name: "Remove server" }));
    await waitFor(() =>
      expect(backend.callsTo("library_remove")).toEqual([{ id: github.id, confirm: false }]),
    );
  });
});

describe("skills", () => {
  it("lists them with their description, folder, users and problem", async () => {
    listing([github, skill]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Skills" }));
    const row = await screen.findByRole("listitem", { name: "pdf" });
    expect(within(row).getByText("Fill and read PDF forms.")).toBeVisible();
    expect(within(row).getByText("C:/skills/pdf")).toBeVisible();
    expect(within(row).getByText("SKILL.md not found")).toBeVisible();
    expect(screen.queryByRole("listitem", { name: "github" })).toBeNull();
  });

  it("scans a folder and adds the skills that were ticked", async () => {
    backend.on("dialog_open", () => "C:/skills");
    backend.on("library_scan_skills", () => sample.scannedSkills);
    backend.on("library_add", () => sample.libraryItems[1]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Skills" }));
    await user.click(screen.getByRole("button", { name: "Add skill" }));
    const dialog = await screen.findByRole("dialog", { name: "Add skills" });
    expect(await within(dialog).findByLabelText("pdf")).toBeChecked();
    // A name the Library cannot take is shown with the reason and cannot be ticked.
    expect(within(dialog).getByLabelText("bad name")).toBeDisabled();
    expect(within(dialog).getByText(/use A-Z, a-z, 0-9/)).toBeVisible();
    expect(backend.callsTo("dialog_open")[0]).toMatchObject({ directory: true });
    expect(backend.callsTo("library_scan_skills")).toEqual([{ path: "C:/skills" }]);
    await user.click(within(dialog).getByRole("button", { name: "Add 1 skill" }));
    await waitFor(() =>
      expect(backend.callsTo("library_add")).toEqual([
        { name: "pdf", config: { kind: "skill", config: { path: "C:/skills/pdf" } }, accept: null },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("says when a folder holds no skill, and keeps the dialog when an add fails", async () => {
    backend.on("dialog_open", () => "C:/empty");
    backend.on("library_scan_skills", () => []);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Skills" }));
    await user.click(screen.getByRole("button", { name: "Add skill" }));
    const dialog = await screen.findByRole("dialog", { name: "Add skills" });
    expect(await within(dialog).findByText("No SKILL.md found in that folder.")).toBeVisible();

    backend.on("library_scan_skills", () => sample.scannedSkills);
    backend.on("library_add", () => {
      throw { kind: "conflict", message: 'the skill "pdf" already exists' };
    });
    await user.click(within(dialog).getByRole("button", { name: "Choose another folder" }));
    await user.click(await within(dialog).findByRole("button", { name: "Add 1 skill" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("already exists");
  });
});

describe("creating a skill", () => {
  const DRAFT = "---\nname: pr-tests\ndescription: Checks a PR for missing tests.\n---\nList them.\n";
  const summary = { name: "pr-tests", description: "Checks a PR for missing tests." };

  /// Opens the dialog and describes `idea`.
  async function describeIdea(idea = "Check a PR for missing tests") {
    const view = renderApp("/library");
    await view.user.click(await screen.findByRole("tab", { name: "Skills" }));
    await view.user.click(screen.getByRole("button", { name: "Create skill" }));
    const dialog = await screen.findByRole("dialog", { name: "Create skill" });
    expect(within(dialog).getByRole("button", { name: "Write it" })).toBeDisabled();
    await view.user.type(within(dialog).getByLabelText("What should the skill do?"), idea);
    return { ...view, dialog };
  }

  it("writes a draft from an idea, shows what the Library will show, and saves it", async () => {
    backend.on("skill_draft", () => DRAFT);
    backend.on("skill_check", () => summary);
    backend.on("skill_create", () => sample.libraryItems[1]);
    const { user, dialog } = await describeIdea();
    // The picker starts on the default model of Settings and lists the Claude models.
    expect(within(dialog).getByLabelText("Model")).toHaveValue("sonnet");
    await user.selectOptions(
      within(dialog).getByLabelText("Model"),
      await within(dialog).findByRole("option", { name: "Haiku" }),
    );
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    expect(await within(dialog).findByLabelText("SKILL.md")).toHaveValue(DRAFT);
    expect(backend.callsTo("skill_draft")).toEqual([
      {
        dialog: expect.stringMatching(/^create-skill-/),
        request: { idea: "Check a PR for missing tests", model: "haiku", current: null, change: null },
      },
    ]);
    expect(
      await within(dialog).findByText("The Library will show pr-tests: Checks a PR for missing tests."),
    ).toBeVisible();
    await user.click(within(dialog).getByRole("button", { name: "Save to Library" }));
    await waitFor(() => expect(backend.callsTo("skill_create")).toEqual([{ text: DRAFT }]));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("asks for changes with the text as edited, and keeps it when the request fails", async () => {
    backend.on("skill_draft", () => DRAFT);
    backend.on("skill_check", () => summary);
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    const text = await within(dialog).findByLabelText("SKILL.md");
    await user.type(text, "Mine.");
    expect(within(dialog).getByRole("button", { name: "Ask for changes" })).toBeDisabled();
    await user.type(within(dialog).getByLabelText("What should change?"), "Name the tests");
    backend.on("skill_draft", () => {
      throw { kind: "internal", message: "Claude could not write the skill: not logged in" };
    });
    await user.click(within(dialog).getByRole("button", { name: "Ask for changes" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("not logged in");
    expect(within(dialog).getByLabelText("SKILL.md")).toHaveValue(`${DRAFT}Mine.`);
    expect(backend.callsTo("skill_draft")[1]).toMatchObject({
      request: {
        idea: "Check a PR for missing tests",
        model: "sonnet",
        current: `${DRAFT}Mine.`,
        change: "Name the tests",
      },
    });
  });

  it("says why a draft cannot be saved and keeps Save off", async () => {
    backend.on("skill_draft", () => "Just some text\n");
    backend.on("skill_check", () => {
      throw { kind: "invalid", message: "The skill must start with a --- line." };
    });
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    expect(
      await within(dialog).findByText("The skill must start with a --- line."),
    ).toBeVisible();
    expect(within(dialog).getByRole("button", { name: "Save to Library" })).toBeDisabled();
    expect(backend.callsTo("skill_create")).toEqual([]);
  });

  it("cancels a draft being written, goes back with the idea kept, and drops its answer", async () => {
    const pending = later<string>();
    backend.on("skill_draft", () => pending.answer);
    backend.on("skill_draft_cancel", () => null);
    const { user, dialog } = await describeIdea("Sort my notes");
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    expect(await within(dialog).findByRole("status")).toHaveTextContent(
      "Claude is writing the skill…",
    );
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    const [{ dialog: id }] = backend.callsTo("skill_draft") as [{ dialog: string }];
    expect(backend.callsTo("skill_draft_cancel")).toEqual([{ dialog: id }]);
    expect(within(dialog).getByLabelText("What should the skill do?")).toHaveValue("Sort my notes");
    await act(async () => pending.give(DRAFT));
    expect(within(dialog).queryByLabelText("SKILL.md")).toBeNull();
  });

  it("shows a failed draft where it happened", async () => {
    backend.on("skill_draft", () => {
      throw { kind: "internal", message: "claude CLI not found: install Claude Code" };
    });
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("claude CLI not found");
    expect(within(dialog).getByRole("button", { name: "Write it" })).toBeEnabled();
  });

  it("asks before it discards an unsaved draft, and shows a refused save", async () => {
    backend.on("skill_draft", () => DRAFT);
    backend.on("skill_check", () => summary);
    backend.on("skill_create", () => {
      throw { kind: "conflict", message: "A skill named pr-tests is already in the Library." };
    });
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    await within(dialog).findByLabelText("SKILL.md");
    await within(dialog).findByText(/The Library will show/);
    await user.click(within(dialog).getByRole("button", { name: "Save to Library" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("already in the Library");
    await user.keyboard("{Escape}");
    const ask = await screen.findByRole("alertdialog", { name: "Discard this draft?" });
    await user.click(within(ask).getByRole("button", { name: "Keep editing" }));
    expect(screen.getByRole("dialog", { name: "Create skill" })).toBeVisible();
    await user.keyboard("{Escape}");
    const again = await screen.findByRole("alertdialog", { name: "Discard this draft?" });
    await user.click(within(again).getByRole("button", { name: "Discard" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("closes while Claude writes and ends the draft", async () => {
    const pending = later<string>();
    backend.on("skill_draft", () => pending.answer);
    backend.on("skill_draft_cancel", () => null);
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    expect(await within(dialog).findByRole("status")).toHaveTextContent(
      "Claude is writing the skill…",
    );
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).toBeNull();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const [{ dialog: id }] = backend.callsTo("skill_draft") as [{ dialog: string }];
    expect(backend.callsTo("skill_draft_cancel")).toContainEqual({ dialog: id });
  });

  it("does not close while the save is on its way", async () => {
    const pending = later<unknown>();
    backend.on("skill_draft", () => DRAFT);
    backend.on("skill_check", () => summary);
    backend.on("skill_create", () => pending.answer);
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    await within(dialog).findByText(/The Library will show/);
    await user.click(within(dialog).getByRole("button", { name: "Save to Library" }));
    await waitFor(() => expect(backend.callsTo("skill_create")).toHaveLength(1));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByRole("dialog", { name: "Create skill" })).toBeVisible();
    await act(async () => pending.give(sample.libraryItems[1]));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(backend.callsTo("skill_create")).toHaveLength(1);
  });

  it("replaces the text with Claude's change and empties the change box", async () => {
    backend.on("skill_draft", () => DRAFT);
    backend.on("skill_check", () => summary);
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    await within(dialog).findByLabelText("SKILL.md");
    await user.type(within(dialog).getByLabelText("What should change?"), "Name the tests");
    const changed = DRAFT.replace("List them.", "Name them.");
    backend.on("skill_draft", () => changed);
    await user.click(within(dialog).getByRole("button", { name: "Ask for changes" }));
    await waitFor(() => expect(within(dialog).getByLabelText("SKILL.md")).toHaveValue(changed));
    expect(within(dialog).getByLabelText("What should change?")).toHaveValue("");
  });

  it("goes back from Start over with the idea kept and the draft dropped", async () => {
    backend.on("skill_draft", () => DRAFT);
    backend.on("skill_check", () => summary);
    const { user, dialog } = await describeIdea();
    await user.click(within(dialog).getByRole("button", { name: "Write it" }));
    await within(dialog).findByLabelText("SKILL.md");
    await user.click(within(dialog).getByRole("button", { name: "Start over" }));
    expect(within(dialog).getByLabelText("What should the skill do?")).toHaveValue(
      "Check a PR for missing tests",
    );
    expect(within(dialog).queryByLabelText("SKILL.md")).toBeNull();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).toBeNull();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("says that removing a skill Sage made deletes its folder", async () => {
    listing([{ ...skill, dots_folder: true }]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Skills" }));
    const row = await screen.findByRole("listitem", { name: "pdf" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    expect(await screen.findByRole("alertdialog")).toHaveTextContent(
      "Its folder in Sage's skills folder is deleted too.",
    );
  });
});

describe("plugins", () => {
  it("lists a plugin with its parts, folder and users", async () => {
    listing([plugin, owned]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Plugins" }));
    const row = await screen.findByRole("listitem", { name: "pdf-tools" });
    expect(within(row).getByText("C:/plugins/pdf-tools")).toBeVisible();
    expect(within(row).getByText("1 skill")).toBeVisible();
    expect(within(row).getByText("1 command")).toBeVisible();
    expect(within(row).getByText("1 agent")).toBeVisible();
    expect(within(row).getByText("1 MCP server")).toBeVisible();
    expect(within(row).getByText("hooks")).toBeVisible();
    expect(within(row).getByText("Used by nightly-tests")).toBeVisible();
    expect(within(row).getByText("agents/broken.md: could not be read")).toBeVisible();
    expect(within(row).getByLabelText("Run this plugin's hooks")).not.toBeChecked();
  });

  it("switches the hooks on through the core, which asks, without a second question here", async () => {
    listing([plugin]);
    backend.on("library_update", () => sample.libraryItems[1]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Plugins" }));
    const row = await screen.findByRole("listitem", { name: "pdf-tools" });
    await user.click(within(row).getByLabelText("Run this plugin's hooks"));
    await waitFor(() =>
      expect(backend.callsTo("library_update")).toEqual([
        {
          id: plugin.id,
          config: { kind: "plugin", config: { ...plugin.config, run_hooks: true } },
        },
      ]),
    );
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("keeps the hooks off and says so calmly when the person declines", async () => {
    listing([plugin]);
    backend.on("library_update", () => {
      throw cancelled;
    });
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Plugins" }));
    const row = await screen.findByRole("listitem", { name: "pdf-tools" });
    await user.click(within(row).getByLabelText("Run this plugin's hooks"));
    expect(await within(row).findByText(/You declined: the hooks stay off/)).toBeVisible();
    expect(within(row).getByLabelText("Run this plugin's hooks")).not.toBeChecked();
    expect(screen.queryByText(/declined: nothing/)).toBeNull();
  });

  it("adds an installed Claude Code plugin", async () => {
    listing([]);
    backend.on("installed_claude_plugins", () => [
      ...sample.installedPlugins,
      { ...sample.installedPlugins[0]!, id: "gone@market", name: "gone", exists: false },
    ]);
    backend.on("library_add", () => sample.libraryItems[1]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Plugins" }));
    await user.click(screen.getByRole("button", { name: "Add plugin" }));
    const dialog = await screen.findByRole("dialog", { name: "Add plugin" });
    const installed = await within(dialog).findByRole("listitem", { name: "pdf-tools@market" });
    const gone = within(dialog).getByRole("listitem", { name: "gone@market" });
    expect(gone).toHaveTextContent("folder not found");
    expect(within(gone).getByRole("button", { name: "Add" })).toBeDisabled();
    await user.click(within(installed).getByRole("button", { name: "Add" }));
    await waitFor(() =>
      expect(backend.callsTo("library_add")).toEqual([
        {
          name: "pdf-tools",
          config: {
            kind: "plugin",
            config: {
              path: sample.installedPlugins[0]!.install_path,
              installed_id: "pdf-tools@market",
              run_hooks: false,
            },
          },
          accept: null,
        },
      ]),
    );
  });

  it("adds a plugin from a folder under the folder's name, which can be changed", async () => {
    listing([]);
    backend.on("dialog_open", () => "C:\\plugins\\pdf-tools");
    backend.on("library_add", () => {
      throw cancelled;
    });
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Plugins" }));
    await user.click(screen.getByRole("button", { name: "Add plugin" }));
    const dialog = await screen.findByRole("dialog", { name: "Add plugin" });
    await user.click(within(dialog).getByRole("button", { name: "Choose a folder" }));
    const name = await within(dialog).findByLabelText("Name");
    expect(name).toHaveValue("pdf-tools");
    await user.clear(name);
    await user.type(name, "pdfs");
    await user.click(within(dialog).getByRole("button", { name: "Add from folder" }));
    await waitFor(() =>
      expect(backend.callsTo("library_add")).toEqual([
        {
          name: "pdfs",
          config: {
            kind: "plugin",
            config: { path: "C:\\plugins\\pdf-tools", installed_id: null, run_hooks: false },
          },
          accept: null,
        },
      ]),
    );
    // The core asks about the servers the plugin starts; a refusal is not an error.
    expect(await within(dialog).findByText(/You declined: the plugin was not added/)).toBeVisible();
  });
});

describe("the server form's checks", () => {
  async function open() {
    const view = renderApp("/library");
    await view.user.click(await screen.findByRole("button", { name: "Add server" }));
    return { ...view, dialog: await screen.findByRole("dialog", { name: "Add MCP server" }) };
  }
  const NAME =
    'Use 1 to 40 of a-z, 0-9, _ and -, with no "__" and no "_" at the start or end. "dots" is reserved.';

  it.each(["_x", "x_", "a__b"])("refuses the name %s", async (name) => {
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Name"), name);
    await user.type(within(dialog).getByLabelText("Command"), "run");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByText(NAME)).toBeVisible();
    expect(backend.callsTo("library_add")).toEqual([]);
  });

  it.each(["http://host\\path", "http:///x", "http://host/\u202ex", "http://ho\u0001st/"])(
    "refuses the url %j",
    async (url) => {
      const { user, dialog } = await open();
      await user.selectOptions(within(dialog).getByLabelText("Transport"), "http");
      await user.type(within(dialog).getByLabelText("Name"), "web");
      await user.click(within(dialog).getByLabelText("URL"));
      await user.paste(url);
      await user.click(within(dialog).getByRole("button", { name: "Save" }));
      const message = within(dialog).getByText(/Enter a URL that starts with/);
      expect(message).toBeVisible();
      expect(message.textContent).not.toContain("\\");
      expect(backend.callsTo("library_add")).toEqual([]);
    },
  );

  it.each([
    ["Command", "ru\u0007n"],
    ["Arguments", "-a\u200e"],
    ["Working folder", "C:\\w\u0085"],
    ["Environment", "K\u202eY=1"],
  ])("refuses control or direction characters in %s", async (label, text) => {
    const { user, dialog } = await open();
    await user.type(within(dialog).getByLabelText("Name"), "files");
    if (label !== "Command") await user.type(within(dialog).getByLabelText("Command"), "run");
    await user.click(within(dialog).getByLabelText(label));
    await user.paste(text);
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByText("Remove the control or direction characters.")).toBeVisible();
    expect(backend.callsTo("library_add")).toEqual([]);
  });

  it("says what an http server's variables do, and what a stdio server's do", async () => {
    const { user, dialog } = await open();
    expect(within(dialog).getByText(/when the server starts/)).toBeVisible();
    await user.selectOptions(within(dialog).getByLabelText("Transport"), "http");
    expect(within(dialog).getByText(/sends its value to the server.*asks first/)).toBeVisible();
    expect(within(dialog).queryByText(/when the server starts/)).toBeNull();
  });

  it("keeps an open form when a refetch of the list fails", async () => {
    listing([github]);
    const { user, queryClient } = renderApp("/library");
    const row = await screen.findByRole("listitem", { name: "github" });
    await user.click(within(row).getByRole("button", { name: "Edit" }));
    const dialog = await screen.findByRole("dialog", { name: "Edit github" });
    await user.type(within(dialog).getByLabelText("Working folder"), "C:\\work");
    backend.on("library_list", () => {
      throw { kind: "internal", message: "no database" };
    });
    await act(() => queryClient.invalidateQueries());
    expect(await screen.findByText("no database")).toBeVisible();
    expect(screen.getByRole("dialog", { name: "Edit github" })).toBeVisible();
    expect(within(dialog).getByLabelText("Working folder")).toHaveValue("C:\\work");
  });
});

describe("the Library's Context tab", () => {
  it("lists a collection with its description, documents, folder and every-dot badge", async () => {
    listing([company]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Context" }));
    const row = await screen.findByRole("listitem", { name: "company" });
    expect(within(row).getByText("How we work: style, people, runbooks")).toBeVisible();
    expect(within(row).getByText("42 documents")).toBeVisible();
    expect(within(row).getByText("every sol")).toBeVisible();
    expect(within(row).getByText("Every sol reads it")).toBeVisible();
    expect(within(row).getByText("C:/notes/company")).toBeVisible();
  });

  it("adds a collection from a folder under a name made from it", async () => {
    listing([]);
    backend.on("dialog_open", () => "C:\\Notes\\Company Wiki");
    backend.on("library_add", () => sample.libraryItems[0]);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Context" }));
    await user.click(screen.getByRole("button", { name: "Add collection" }));
    const dialog = await screen.findByRole("dialog", { name: "Add context collection" });
    expect(within(dialog).getByText(/Only add folders whose writers you trust/)).toBeVisible();
    expect(within(dialog).getByLabelText("Name")).toHaveValue("company-wiki");
    await user.type(within(dialog).getByLabelText("Description"), "How we work");
    await user.click(within(dialog).getByLabelText("Every sol reads it"));
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(backend.callsTo("library_add")).toEqual([
        {
          name: "company-wiki",
          config: {
            kind: "context",
            config: { path: "C:\\Notes\\Company Wiki", description: "How we work", every_dot: true },
          },
          accept: null,
        },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("checks the name and the description before it asks the core", async () => {
    listing([]);
    backend.on("dialog_open", () => "C:/kb");
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Context" }));
    await user.click(screen.getByRole("button", { name: "Add collection" }));
    const dialog = await screen.findByRole("dialog", { name: "Add context collection" });
    const name = within(dialog).getByLabelText("Name");
    await user.clear(name);
    await user.type(name, "Bad Name");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(
      within(dialog).getByText("Use 1 to 40 of a-z, 0-9, _ and -, starting with a letter or digit."),
    ).toBeVisible();
    expect(backend.callsTo("library_add")).toEqual([]);
  });

  it("edits a collection: the name stays, the config goes to the core", async () => {
    listing([company]);
    backend.on("library_update", () => company);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Context" }));
    const row = await screen.findByRole("listitem", { name: "company" });
    await user.click(within(row).getByRole("button", { name: "Edit" }));
    const dialog = await screen.findByRole("dialog", { name: "Edit company" });
    expect(within(dialog).getByLabelText("Name")).toBeDisabled();
    await user.click(within(dialog).getByLabelText("Every sol reads it"));
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(backend.callsTo("library_update")).toEqual([
        {
          id: company.id,
          config: {
            kind: "context",
            config: {
              path: "C:/notes/company",
              description: "How we work: style, people, runbooks",
              every_dot: false,
            },
          },
        },
      ]),
    );
  });

  it("shows a collection's first documents and says how many there are", async () => {
    listing([company]);
    backend.on("context_documents", () => sample.contextDocuments);
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Context" }));
    const row = await screen.findByRole("listitem", { name: "company" });
    await user.click(within(row).getByRole("button", { name: "Documents" }));
    const dialog = await screen.findByRole("dialog", { name: "Documents of company" });
    expect(await within(dialog).findByText("Ana Lima")).toBeVisible();
    expect(within(dialog).getByText("Owns billing")).toBeVisible();
    expect(within(dialog).getByText("The first 1 of 42 documents.")).toBeVisible();
    expect(backend.callsTo("context_documents")).toEqual([{ id: company.id }]);
  });
});

describe("the Context tab's other paths", () => {
  const context = async (entries: LibraryEntry[]) => {
    listing(entries);
    const view = renderApp("/library");
    await view.user.click(await screen.findByRole("tab", { name: "Context" }));
    return view;
  };

  it("does nothing when the folder dialog is cancelled", async () => {
    backend.on("dialog_open", () => null);
    const { user } = await context([]);
    await user.click(screen.getByRole("button", { name: "Add collection" }));
    await waitFor(() => expect(backend.callsTo("dialog_open")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(backend.callsTo("library_add")).toEqual([]);
  });

  it("shows a refused add in the dialog and lets Save be pressed again", async () => {
    backend.on("dialog_open", () => "C:/kb");
    backend.on("library_add", () => {
      throw { kind: "conflict", message: 'the context collection "kb" already exists' };
    });
    const { user } = await context([]);
    await user.click(screen.getByRole("button", { name: "Add collection" }));
    const dialog = await screen.findByRole("dialog", { name: "Add context collection" });
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("already exists");
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeEnabled();
  });

  it("refuses a description over 300 characters before it asks the core", async () => {
    backend.on("dialog_open", () => "C:/kb");
    const { user } = await context([]);
    await user.click(screen.getByRole("button", { name: "Add collection" }));
    const dialog = await screen.findByRole("dialog", { name: "Add context collection" });
    await user.click(within(dialog).getByLabelText("Description"));
    await user.paste("x".repeat(301));
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByText("At most 300 characters.")).toBeVisible();
    expect(backend.callsTo("library_add")).toEqual([]);
  });

  it("counts a description as it is saved, without its edge spaces", async () => {
    backend.on("dialog_open", () => "C:/kb");
    backend.on("library_add", () => sample.libraryItems[0]);
    const { user } = await context([]);
    await user.click(screen.getByRole("button", { name: "Add collection" }));
    const dialog = await screen.findByRole("dialog", { name: "Add context collection" });
    await user.click(within(dialog).getByLabelText("Description"));
    await user.paste(`${"x".repeat(300)}   `);
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(backend.callsTo("library_add")).toHaveLength(1));
  });

  it("says why the documents cannot be read, and when there are none", async () => {
    backend.on("context_documents", () => {
      throw { kind: "internal", message: "the folder is gone" };
    });
    const { user } = await context([company]);
    const row = await screen.findByRole("listitem", { name: "company" });
    await user.click(within(row).getByRole("button", { name: "Documents" }));
    const dialog = await screen.findByRole("dialog", { name: "Documents of company" });
    expect(await within(dialog).findByText(/the folder is gone/)).toBeVisible();
    await user.keyboard("{Escape}");
    backend.on("context_documents", () => ({ documents: [], total: 0, truncated: false, complete: true }));
    await user.click(within(row).getByRole("button", { name: "Documents" }));
    const again = await screen.findByRole("dialog", { name: "Documents of company" });
    expect(await within(again).findByText("No documents in that folder.")).toBeVisible();
  });

  it("shows why a collection cannot be read", async () => {
    await context([{ ...company, problem: "the folder C:/notes/company is missing" }]);
    const row = await screen.findByRole("listitem", { name: "company" });
    expect(within(row).getByText("the folder C:/notes/company is missing")).toBeVisible();
  });

  it("removes a collection", async () => {
    backend.on("library_remove", () => null);
    const { user } = await context([{ ...company, used_by: [] }]);
    const row = await screen.findByRole("listitem", { name: "company" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Remove collection" }));
    await waitFor(() =>
      expect(backend.callsTo("library_remove")).toEqual([{ id: company.id, confirm: false }]),
    );
  });

  it("says every sol reads an every-dot collection, never that no sol uses it", async () => {
    const everyDot = { ...company, used_by: [] };
    expect(everyDot.kind === "context" && everyDot.config.every_dot).toBe(true);
    const { user } = await context([everyDot]);
    const row = await screen.findByRole("listitem", { name: "company" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("Every sol reads it.");
    expect(dialog).not.toHaveTextContent("No sol uses it.");
  });

  it("names the sols that tick an every-dot collection too", async () => {
    const dot = github.used_by[0]!;
    const { user } = await context([{ ...company, used_by: [dot] }]);
    const row = await screen.findByRole("listitem", { name: "company" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("Every sol reads it.");
    expect(dialog).toHaveTextContent(dot.name);
    expect(dialog).not.toHaveTextContent("No sol uses it.");
  });
});

describe("a document count that is only a lower bound", () => {
  it("says at least in the row and in the Documents dialog", async () => {
    const bounded = { ...company, context: { documents: 100000, complete: false } };
    listing([bounded]);
    backend.on("context_documents", () => ({
      ...sample.contextDocuments,
      total: 100000,
      truncated: true,
      complete: false,
    }));
    const { user } = renderApp("/library");
    await user.click(await screen.findByRole("tab", { name: "Context" }));
    const row = await screen.findByRole("listitem", { name: "company" });
    expect(within(row).getByText("at least 100000 documents")).toBeVisible();
    await user.click(within(row).getByRole("button", { name: "Documents" }));
    const dialog = await screen.findByRole("dialog", { name: "Documents of company" });
    expect(
      await within(dialog).findByText("The first 1 of at least 100000 documents."),
    ).toBeVisible();
  });
});

describe("nameFromFolder", () => {
  it.each([
    ["C:\\Users\\me\\Notes", "notes"],
    ["C:\\Users\\me\\My Notes\\", "my-notes"],
    ["\\srv\\share", "share"],
    ["C:\\", "c"],
    ["Notes (old)", "notes-old"],
    ["文档", ""],
  ])("makes %j into %j", (folder, name) => {
    expect(nameFromFolder(folder)).toBe(name);
  });

  it("cuts a long folder name to a valid name of at most 40 characters", () => {
    const name = nameFromFolder(`C:/${"ab-".repeat(20)}`);
    expect(name.length).toBeLessThanOrEqual(40);
    expect(validName(name)).toBe(true);
    expect(name).not.toMatch(/[-_]$/);
  });
});

describe("the Library's Env tab", () => {
  const secret = {
    name: "GITHUB_TOKEN",
    kind: "secret" as const,
    value: null,
    created_at: "2026-10-21T12:00:00.000Z",
    updated_at: "2026-10-21T12:00:00.000Z",
    used_by: [],
    value_missing: false,
  };
  const plain = { ...secret, name: "LOG_LEVEL", kind: "plain" as const, value: "debug" };

  async function openTab(entries: unknown[] = [secret, plain]) {
    backend.on("env_list", () => entries);
    const rendered = renderApp("/library");
    await rendered.user.click(await screen.findByRole("tab", { name: "Env" }));
    return rendered;
  }

  it("lists the personal variables and never a secret's value", async () => {
    await openTab();
    const row = await screen.findByRole("listitem", { name: "GITHUB_TOKEN" });
    expect(within(row).getByText("secret")).toBeVisible();
    expect(within(row).getByText("Kept in Credential Manager")).toBeVisible();
    expect(within(row).getByRole("button", { name: "Replace value" })).toBeVisible();
    const config = screen.getByRole("listitem", { name: "LOG_LEVEL" });
    expect(within(config).getByText("debug")).toBeVisible();
    expect(within(config).getByRole("button", { name: "Edit" })).toBeVisible();
  });

  it("adds a secret through a password field, and checks the name first", async () => {
    backend.on("env_add", () => secret);
    const { user } = await openTab([]);
    expect(await screen.findByText("No variables yet.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Add variable" }));
    const dialog = await screen.findByRole("dialog", { name: "Add variable" });
    expect(within(dialog).getByLabelText("Value")).toHaveAttribute("type", "password");
    // Neither kind is chosen for the person: Save waits for one.
    expect(within(dialog).getByLabelText("Plain")).not.toBeChecked();
    expect(within(dialog).getByLabelText("Secret")).not.toBeChecked();
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    await user.click(within(dialog).getByLabelText("Secret"));
    await user.type(within(dialog).getByLabelText("Name"), "1BAD");
    await user.type(within(dialog).getByLabelText("Value"), "ghp_x");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(within(dialog).getByText(/Use a letter or _/)).toBeVisible();
    expect(backend.callsTo("env_add")).toEqual([]);
    await user.clear(within(dialog).getByLabelText("Name"));
    await user.type(within(dialog).getByLabelText("Name"), "GITHUB_TOKEN");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(backend.callsTo("env_add")).toEqual([
      { name: "GITHUB_TOKEN", kind: "secret", value: "ghp_x" },
    ]);
  });

  it("adds plain config as text, and shows a refusal in the dialog", async () => {
    backend.on("env_add", () => {
      throw { kind: "conflict", message: "A variable named log_level is already in Personal." };
    });
    const { user } = await openTab();
    await user.click(await screen.findByRole("button", { name: "Add variable" }));
    const dialog = await screen.findByRole("dialog", { name: "Add variable" });
    await user.click(within(dialog).getByLabelText("Plain"));
    expect(within(dialog).getByLabelText("Value")).toHaveAttribute("type", "text");
    await user.type(within(dialog).getByLabelText("Name"), "log_level");
    await user.type(within(dialog).getByLabelText("Value"), "info");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(dialog).findByText(/already in Personal/)).toBeVisible();
    expect(backend.callsTo("env_add")).toEqual([{ name: "log_level", kind: "plain", value: "info" }]);
  });

  it("replaces a secret's value without showing either, and edits plain config", async () => {
    backend.on("env_set", () => secret);
    const { user } = await openTab();
    const row = await screen.findByRole("listitem", { name: "GITHUB_TOKEN" });
    await user.click(within(row).getByRole("button", { name: "Replace value" }));
    const dialog = await screen.findByRole("dialog", { name: "Replace GITHUB_TOKEN" });
    expect(within(dialog).getByLabelText("Value")).toHaveValue("");
    expect(within(dialog).getByLabelText("Value")).toHaveAttribute("type", "password");
    await user.type(within(dialog).getByLabelText("Value"), "ghp_new");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const config = screen.getByRole("listitem", { name: "LOG_LEVEL" });
    await user.click(within(config).getByRole("button", { name: "Edit" }));
    const edit = await screen.findByRole("dialog", { name: "Edit LOG_LEVEL" });
    expect(within(edit).getByLabelText("Value")).toHaveValue("debug");
    await user.clear(within(edit).getByLabelText("Value"));
    await user.type(within(edit).getByLabelText("Value"), "warn");
    await user.click(within(edit).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(backend.callsTo("env_set")).toEqual([
      { name: "GITHUB_TOKEN", value: "ghp_new" },
      { name: "LOG_LEVEL", value: "warn" },
    ]);
  });

  it("removes a variable after asking", async () => {
    backend.on("env_remove", () => null);
    const { user } = await openTab();
    const row = await screen.findByRole("listitem", { name: "GITHUB_TOKEN" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    await user.click(await screen.findByRole("button", { name: "Remove variable" }));
    await waitFor(() => expect(backend.callsTo("env_remove")).toEqual([{ name: "GITHUB_TOKEN" }]));
  });

  it("offers once to import what Windows sets, and to delete old backups", async () => {
    let offered = ["GITHUB_TOKEN"];
    backend.on("env_import_candidates", () => offered);
    backend.on("env_import", () => {
      offered = [];
      return ["GITHUB_TOKEN"];
    });
    let files = ["dots-0.1.0-2026-10-20-091700.db"];
    backend.on("env_old_backups", () => files);
    backend.on("env_old_backups_answer", () => {
      files = [];
      return [];
    });
    const { user } = await openTab([]);
    const offer = await screen.findByRole("region", { name: "Import" });
    expect(within(offer).getByText("GITHUB_TOKEN")).toBeVisible();
    await user.click(within(offer).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Import" })).toBeNull());
    expect(backend.callsTo("env_import")).toEqual([{ names: ["GITHUB_TOKEN"] }]);
    const backups = screen.getByRole("region", { name: "Old backups" });
    expect(within(backups).getByText("dots-0.1.0-2026-10-20-091700.db")).toBeVisible();
    await user.click(within(backups).getByRole("button", { name: "Keep them" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Old backups" })).toBeNull());
    expect(backend.callsTo("env_old_backups_answer")).toEqual([{ delete: false }]);
  });

  it("deletes the old backups only after asking", async () => {
    let files = ["dots-0.1.0-2026-10-20-091700.db"];
    backend.on("env_old_backups", () => files);
    backend.on("env_old_backups_answer", () => {
      files = [];
      return [];
    });
    const { user } = await openTab([]);
    const offer = await screen.findByRole("region", { name: "Old backups" });
    await user.click(within(offer).getByRole("button", { name: "Delete backups" }));
    expect(backend.callsTo("env_old_backups_answer")).toEqual([]);
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(backend.callsTo("env_old_backups_answer")).toEqual([]);
    expect(screen.getByRole("region", { name: "Old backups" })).toBeVisible();
    await user.click(within(offer).getByRole("button", { name: "Delete backups" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Delete backups" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Old backups" })).toBeNull());
    expect(backend.callsTo("env_old_backups_answer")).toEqual([{ delete: true }]);
  });

  it("names the old backups it could not delete, and keeps the offer", async () => {
    let files = ["dots-0.0.9-stuck.db", "dots-0.1.0-2026-10-20-091700.db"];
    backend.on("env_old_backups", () => files);
    backend.on("env_old_backups_answer", () => {
      files = ["dots-0.0.9-stuck.db"];
      return ["dots-0.0.9-stuck.db"];
    });
    const { user } = await openTab([]);
    const offer = await screen.findByRole("region", { name: "Old backups" });
    await user.click(within(offer).getByRole("button", { name: "Delete backups" }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Delete backups" }));
    const alert = await within(offer).findByRole("alert");
    expect(alert).toHaveTextContent(/could not delete dots-0\.0\.9-stuck\.db/i);
    expect(screen.getByRole("region", { name: "Old backups" })).toBeVisible();
    expect(backend.callsTo("env_old_backups_answer")).toEqual([{ delete: true }]);
  });

  it("keeps a variable when the removal is cancelled", async () => {
    backend.on("env_remove", () => null);
    const { user } = await openTab();
    const row = await screen.findByRole("listitem", { name: "GITHUB_TOKEN" });
    await user.click(within(row).getByRole("button", { name: "Remove" }));
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(backend.callsTo("env_remove")).toEqual([]);
    expect(screen.getByRole("listitem", { name: "GITHUB_TOKEN" })).toBeVisible();
  });

  it("names what an import could not take", async () => {
    let offered = ["GITHUB_TOKEN", "HUGE_TOKEN"];
    backend.on("env_import_candidates", () => offered);
    backend.on("env_import", () => {
      offered = [];
      return ["GITHUB_TOKEN"];
    });
    const { user } = await openTab([]);
    const offer = await screen.findByRole("region", { name: "Import" });
    await user.click(within(offer).getByRole("button", { name: "Import" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Import" })).toBeNull());
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Not imported: HUGE_TOKEN. Their values could not be imported (too long for a secret, " +
        "refused, or no longer set); add them by hand.",
    );
  });

  it("dismisses the import offer for good", async () => {
    let offered = ["SF_TOKEN"];
    backend.on("env_import_candidates", () => offered);
    backend.on("env_import_dismiss", () => {
      offered = [];
      return null;
    });
    const { user } = await openTab([]);
    const offer = await screen.findByRole("region", { name: "Import" });
    await user.click(within(offer).getByRole("button", { name: "Don't import" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Import" })).toBeNull());
    expect(backend.callsTo("env_import_dismiss")).toEqual([{}]);
  });
});
