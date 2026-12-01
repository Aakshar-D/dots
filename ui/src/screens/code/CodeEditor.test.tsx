import { EditorView } from "@codemirror/view";
import { act, render } from "@testing-library/react";
import { createRef } from "react";
import { describe, expect, it, vi } from "vitest";

import { CodeEditor, type EditorHandle } from "./CodeEditor";

/// The real editor with a document `a.md@0`, and what it tells the screen.
function mount(text: string) {
  const ref = createRef<EditorHandle>();
  const onDirty = vi.fn();
  const onSave = vi.fn();
  const props = { ref, onDirty, onSave, name: "a.md", text };
  const view = render(<CodeEditor {...props} docKey="a.md@0" keep={["a.md@0"]} />);
  const editor = () => EditorView.findFromDOM(view.container.querySelector(".cm-editor")!)!;
  /// Types `insert` at the end of the shown document.
  const type = (insert: string) =>
    act(() => editor().dispatch({ changes: { from: editor().state.doc.length, insert } }));
  return { ...view, ref, onDirty, onSave, props, editor, type };
}

describe("the editor", () => {
  it("shows the file's text and names itself after the file", () => {
    const { editor } = mount("one\ntwo\n");
    expect(editor().state.doc.toString()).toBe("one\ntwo\n");
    expect(editor().contentDOM).toHaveAttribute("aria-label", "Editor, a.md");
  });

  it("gives the text back with the line ends the file had", () => {
    const crlf = mount("one\r\ntwo\r\n");
    crlf.type("three");
    expect(crlf.ref.current!.text("a.md@0")).toBe("one\r\ntwo\r\nthree");
    const lf = mount("one\ntwo\n");
    lf.type("three\n");
    expect(lf.ref.current!.text("a.md@0")).toBe("one\ntwo\nthree\n");
    expect(lf.ref.current!.text("other@0")).toBeNull();
  });

  it("is dirty while the text differs from the saved text, and only says so on a change", () => {
    const { onDirty, type, editor } = mount("one");
    type("!");
    type("!");
    expect(onDirty.mock.calls).toEqual([["a.md@0", true]]);
    // Typed back to what is saved: clean again.
    act(() => editor().dispatch({ changes: { from: 3, to: 5 } }));
    expect(onDirty.mock.calls.at(-1)).toEqual(["a.md@0", false]);
  });

  it("counts what was typed during a save as still unsaved", () => {
    const { ref, onDirty, type } = mount("one");
    type(" two");
    expect(ref.current!.text("a.md@0")).toBe("one two");
    type(" three");
    act(() => ref.current!.markSaved("a.md@0"));
    expect(onDirty.mock.calls.at(-1)).toEqual(["a.md@0", true]);
    // The next save takes the rest.
    ref.current!.text("a.md@0");
    act(() => ref.current!.markSaved("a.md@0"));
    expect(onDirty.mock.calls.at(-1)).toEqual(["a.md@0", false]);
  });

  it("keeps each tab's document while another is shown, and forgets a closed tab's", () => {
    const { rerender, props, type, editor, ref } = mount("first");
    type(" edited");
    rerender(
      <CodeEditor {...props} docKey="b.md@1" name="b.md" text="second" keep={["a.md@0", "b.md@1"]} />,
    );
    expect(editor().state.doc.toString()).toBe("second");
    // The hidden tab's text can still be saved.
    expect(ref.current!.text("a.md@0")).toBe("first edited");
    rerender(<CodeEditor {...props} docKey="a.md@0" keep={["a.md@0", "b.md@1"]} />);
    expect(editor().state.doc.toString()).toBe("first edited");
    rerender(<CodeEditor {...props} docKey="a.md@0" keep={["a.md@0"]} />);
    expect(ref.current!.text("b.md@1")).toBeNull();
  });

  it("saves on Ctrl+S", () => {
    const { editor, onSave } = mount("one");
    act(() => {
      editor().contentDOM.dispatchEvent(
        new KeyboardEvent("keydown", { key: "s", ctrlKey: true, bubbles: true, cancelable: true }),
      );
    });
    expect(onSave).toHaveBeenCalledTimes(1);
  });
});
