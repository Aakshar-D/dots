import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { Dot, FileSides, ReviewRun, WorktreeDiff } from "@/api/types";
import { backend } from "@/test/backend";
import { sample } from "@/test/fixtures";
import { renderApp } from "@/test/render";

// The real editors draw with layout jsdom does not have; each has a test of its own.
vi.mock("./CodeEditor", () => ({
  look: [],
  CodeEditor: (props: { name: string; text: string }) => (
    <textarea aria-label={`Editor, ${props.name}`} defaultValue={props.text} />
  ),
}));
vi.mock("./DiffEditor", () => ({
  DiffEditor: (props: { name: string; before: string; after: string; layout: string }) => (
    <div role="group" aria-label={`Diff, ${props.name}`} data-layout={props.layout}>
      <pre data-side="before">{props.before}</pre>
      <pre data-side="after">{props.after}</pre>
    </div>
  ),
}));

const dot: Dot = { ...sample.dot, id: "d1", name: "nightly-tests", workdir: "C:/work/app" };
const other: Dot = { ...sample.dot, id: "d2", name: "writer", workdir: "C:/work/blog" };

const run = (id: string, more: Partial<ReviewRun>): ReviewRun => ({
  ...sample.run,
  id,
  root_run_id: id,
  dot_id: "d1",
  dot_name: "nightly-tests",
  status: "succeeded",
  worktree_exists: true,
  ...more,
});
/// A worktree run and a folder run of the sol, and a run of another sol.
const WORKTREE = run("r1", { summary: "Fixed the flaky test\nmore", branch: "dots/r1" });
const FOLDER = run("r2", { summary: null, branch: null, worktree_exists: false });
const ELSEWHERE = run("r3", { dot_id: "d2", summary: "Wrote a post", branch: "dots/r3" });

const DIFF: WorktreeDiff = {
  files: [
    { path: "README.md", status: "modified", patch: "", binary: false },
    { path: "src/new.rs", status: "added", patch: "", binary: false },
    { path: "old.txt", status: "deleted", patch: "", binary: false },
  ],
  truncated: false,
  exists: true,
};

const SIDES: Record<string, FileSides> = {
  "README.md": {
    before: { state: "text", text: "hello\n" },
    after: { state: "text", text: "hello, changed\n" },
  },
  "src/new.rs": { before: { state: "absent" }, after: { state: "text", text: "fn new() {}\n" } },
  "old.txt": { before: { state: "text", text: "old\n" }, after: { state: "absent" } },
  "logo.png": { before: { state: "binary" }, after: { state: "binary" } },
};

async function open(reviews: ReviewRun[] = [WORKTREE, FOLDER, ELSEWHERE]) {
  let waiting = reviews;
  backend.on("list_dots", () => [dot, other]);
  backend.on("code_list", () => ({
    entries: [{ name: "README.md", dir: false, size: 6 }],
    truncated: false,
  }));
  backend.on("code_read", () => ({ state: "text", text: "hello, changed\n", stamp: "s1" }));
  backend.on("inbox", () => ({ ...sample.inbox, approvals: [], review_runs: waiting }));
  backend.on("worktree_diff", () => DIFF);
  backend.on("run_changes_preview", (args) => ({
    run_id: args.runId,
    redo: false,
    files: [],
    diff: { ...DIFF, files: [{ path: "logo.png", status: "modified", patch: "", binary: true }] },
    later_runs: [],
  }));
  backend.on("run_file_sides", (args) => SIDES[args.path as string]);
  backend.on("mark_reviewed", (args) => {
    waiting = waiting.filter((r) => r.id !== args.runId);
    return { ...sample.run, id: args.runId };
  });
  const view = renderApp("/code/d1");
  expect(await screen.findByRole("heading", { name: "Code" })).toBeVisible();
  return view;
}

const changes = () => screen.findByRole("button", { name: /^Changes/ });
const runSection = (title: string) =>
  screen.findByRole("region", { name: `Changes of the run ${title}` });

describe("the Code screen's changes", () => {
  it("counts the sol's runs that wait for review, and lists each with its files", async () => {
    const { user } = await open();
    // Two runs of this sol; the third is another sol's.
    expect(await screen.findByRole("button", { name: "Changes, 2 runs to review" })).toBeVisible();
    expect(backend.callsTo("worktree_diff")).toHaveLength(0);
    await user.click(await changes());
    const first = await runSection("Fixed the flaky test");
    expect(within(first).getByRole("link", { name: "Fixed the flaky test" })).toHaveAttribute(
      "href",
      "/runs/r1",
    );
    expect(within(first).getByText(/dots\/r1/)).toBeVisible();
    const files = await within(first).findAllByRole("button", {
      name: /, (changed|added|deleted)$/,
    });
    expect(files.map((f) => f.getAttribute("aria-label"))).toEqual([
      "README.md, changed",
      "src/new.rs, added",
      "old.txt, deleted",
    ]);
    // A worktree run is compared with its base commit; a folder run has a checkpoint.
    expect(backend.callsTo("worktree_diff")).toEqual([{ runId: "r1" }]);
    const second = await runSection("Run");
    expect(await within(second).findByRole("button", { name: "logo.png, changed" })).toBeVisible();
    expect(backend.callsTo("run_changes_preview")).toEqual([{ runId: "r2" }]);
    // Only a worktree that exists can be discarded.
    expect(within(first).getByRole("button", { name: "Discard worktree" })).toBeVisible();
    expect(within(second).queryByRole("button", { name: "Discard worktree" })).toBeNull();
    expect(screen.queryByText("Wrote a post")).toBeNull();
  });

  it("opens a changed file as a diff of before and after, in a tab of its own", async () => {
    const { user } = await open();
    await user.click(await changes());
    const first = await runSection("Fixed the flaky test");
    await user.click(await within(first).findByRole("button", { name: "README.md, changed" }));
    const diff = await screen.findByRole("group", { name: "Diff, README.md" });
    expect(diff.querySelector("[data-side=before]")).toHaveTextContent("hello");
    expect(diff.querySelector("[data-side=after]")).toHaveTextContent("hello, changed");
    expect(backend.callsTo("run_file_sides")).toEqual([{ runId: "r1", path: "README.md" }]);
    expect(screen.getByRole("tab", { name: "README.md (changes)" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(screen.getByText("Before the run, and after it.")).toBeVisible();
    expect(within(first).getByRole("button", { name: "README.md, changed" })).toHaveAttribute(
      "aria-current",
      "true",
    );
    // A diff is read only: nothing to save.
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "One column" }));
    expect(screen.getByRole("group", { name: "Diff, README.md" })).toHaveAttribute(
      "data-layout",
      "inline",
    );
    expect(screen.getByRole("button", { name: "Side by side" })).toBeVisible();
  });

  it("says when the run added or deleted the file, with the other side empty", async () => {
    const { user } = await open();
    await user.click(await changes());
    const first = await runSection("Fixed the flaky test");
    await user.click(await within(first).findByRole("button", { name: "src/new.rs, added" }));
    let diff = await screen.findByRole("group", { name: "Diff, new.rs" });
    expect(screen.getByText("The run added this file.")).toBeVisible();
    expect(diff.querySelector("[data-side=before]")).toBeEmptyDOMElement();
    expect(diff.querySelector("[data-side=after]")).toHaveTextContent("fn new() {}");

    await user.click(within(first).getByRole("button", { name: "old.txt, deleted" }));
    diff = await screen.findByRole("group", { name: "Diff, old.txt" });
    expect(screen.getByText("The run deleted this file.")).toBeVisible();
    expect(diff.querySelector("[data-side=after]")).toBeEmptyDOMElement();
    expect(screen.getAllByRole("tab").map((t) => t.getAttribute("aria-label"))).toEqual([
      "new.rs (changes)",
      "old.txt (changes)",
    ]);
  });

  it("names a file that is not text and does not draw a diff of it", async () => {
    const { user } = await open();
    await user.click(await changes());
    const second = await runSection("Run");
    await user.click(await within(second).findByRole("button", { name: "logo.png, changed" }));
    expect(
      await screen.findByText("logo.png is not a text file, so its changes are not shown here."),
    ).toBeVisible();
    expect(screen.queryByRole("group", { name: /^Diff/ })).toBeNull();
  });

  it("keeps a file's tab and its diff apart, and the file open beside the diff", async () => {
    const { user } = await open();
    await user.click(await screen.findByRole("button", { name: "README.md" }));
    expect(await screen.findByRole("textbox", { name: "Editor, README.md" })).toBeVisible();
    await user.click(await changes());
    const first = await runSection("Fixed the flaky test");
    await user.click(await within(first).findByRole("button", { name: "README.md, changed" }));
    await screen.findByRole("group", { name: "Diff, README.md" });
    expect(screen.getAllByRole("tab").map((t) => t.getAttribute("aria-label"))).toEqual([
      "README.md",
      "README.md (changes)",
    ]);
    await user.click(screen.getByRole("tab", { name: "README.md" }));
    expect(screen.queryByRole("group", { name: "Diff, README.md" })).toBeNull();
    expect(screen.getByRole("button", { name: "Save" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Close README.md (changes)" }));
    expect(screen.getAllByRole("tab")).toHaveLength(1);
  });

  it("marks a run reviewed from here, and the run leaves the list", async () => {
    const { user } = await open();
    await user.click(await changes());
    const first = await runSection("Fixed the flaky test");
    await user.click(within(first).getByRole("button", { name: "Mark reviewed" }));
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: /Fixed the flaky test/ })).toBeNull(),
    );
    expect(backend.callsTo("mark_reviewed")).toEqual([{ runId: "r1" }]);
    expect(await screen.findByRole("button", { name: "Changes, 1 run to review" })).toBeVisible();
  });

  it("says so when no run of the sol waits", async () => {
    const { user } = await open([ELSEWHERE]);
    const button = await changes();
    expect(button).toHaveAccessibleName("Changes");
    await user.click(button);
    expect(await screen.findByText("No run of this sol waits for review.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Files" }));
    expect(await screen.findByRole("navigation", { name: "Files" })).toBeVisible();
  });
});
