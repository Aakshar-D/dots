import { EditorView } from "@codemirror/view";
import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { DiffEditor } from "./DiffEditor";

const BEFORE = "one\ntwo\nthree\n";
const AFTER = "one\n2\nthree\nfour\n";

/// The editors a diff drew, in order.
function editors(container: HTMLElement): EditorView[] {
  return [...container.querySelectorAll<HTMLElement>(".cm-editor")].map(
    (el) => EditorView.findFromDOM(el)!,
  );
}

describe("the diff editor", () => {
  it("shows the file before and after side by side, read only", () => {
    const { container } = render(
      <DiffEditor name="a.md" before={BEFORE} after={AFTER} layout="side" />,
    );
    const [a, b] = editors(container);
    expect(a!.state.doc.toString()).toBe(BEFORE);
    expect(b!.state.doc.toString()).toBe(AFTER);
    expect(a!.contentDOM).toHaveAttribute("aria-label", "Before the run, a.md");
    expect(b!.contentDOM).toHaveAttribute("aria-label", "After the run, a.md");
    for (const view of [a!, b!]) {
      expect(view.state.readOnly).toBe(true);
      expect(view.contentDOM).toHaveAttribute("contenteditable", "false");
      // Still reachable with the keyboard, to scroll and read.
      expect(view.contentDOM).toHaveAttribute("tabindex", "0");
    }
    expect(container.querySelector(".cm-mergeView")).not.toBeNull();
  });

  it("shows the two in one column, the removed lines in place", () => {
    const { container } = render(
      <DiffEditor name="a.md" before={BEFORE} after={AFTER} layout="inline" />,
    );
    const all = editors(container);
    expect(all).toHaveLength(1);
    expect(all[0]!.state.doc.toString()).toBe(AFTER);
    expect(all[0]!.contentDOM).toHaveAttribute("aria-label", "Changes of the run, a.md");
    expect(container.querySelector(".cm-deletedChunk")).toHaveTextContent("two");
    expect(container.querySelector(".cm-mergeView")).toBeNull();
  });

  it("draws again when the layout or the file changes, and cleans up after itself", () => {
    const { container, rerender, unmount } = render(
      <DiffEditor name="a.md" before={BEFORE} after={AFTER} layout="side" />,
    );
    rerender(<DiffEditor name="a.md" before={BEFORE} after={AFTER} layout="inline" />);
    expect(editors(container)).toHaveLength(1);
    rerender(<DiffEditor name="b.md" before="" after={"new file\n"} layout="side" />);
    const [a, b] = editors(container);
    expect(a!.state.doc.toString()).toBe("");
    expect(b!.state.doc.toString()).toBe("new file\n");
    unmount();
    expect(container.querySelector(".cm-editor")).toBeNull();
  });
});
