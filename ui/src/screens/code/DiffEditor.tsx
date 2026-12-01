// A changed file as it was and as it is, read only: the two side by side, or one column with
// the removed lines shown in place. Unchanged stretches are folded away.
import { MergeView, unifiedMergeView } from "@codemirror/merge";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { basicSetup } from "codemirror";
import { useEffect, useRef } from "react";

import { look } from "./CodeEditor";
import { languageOf, loadLanguage } from "./languages";

export type DiffLayout = "side" | "inline";

/// How much unchanged text stays around a change, and the least that is worth folding.
const COLLAPSE = { margin: 3, minSize: 6 };

export function DiffEditor(props: {
  /// The file's name, for its language and the editors' labels.
  name: string;
  before: string;
  after: string;
  layout: DiffLayout;
}) {
  const { name, before, after, layout } = props;
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const language = new Compartment();
    /// Read only, yet reachable with the keyboard, so it can be scrolled and read.
    const side = (label: string): Extension[] => [
      basicSetup,
      look,
      language.of([]),
      EditorState.readOnly.of(true),
      EditorView.editable.of(false),
      EditorView.contentAttributes.of({ "aria-label": `${label}, ${name}`, tabindex: "0" }),
    ];
    let views: EditorView[];
    let destroy: () => void;
    if (layout === "side") {
      const merge = new MergeView({
        a: { doc: before, extensions: side("Before the run") },
        b: { doc: after, extensions: side("After the run") },
        parent: host.current!,
        collapseUnchanged: COLLAPSE,
        gutter: true,
      });
      views = [merge.a, merge.b];
      destroy = () => merge.destroy();
    } else {
      const view = new EditorView({
        doc: after,
        extensions: [
          ...side("Changes of the run"),
          unifiedMergeView({
            original: before,
            mergeControls: false,
            collapseUnchanged: COLLAPSE,
          }),
        ],
        parent: host.current!,
      });
      views = [view];
      destroy = () => view.destroy();
    }
    let alive = true;
    const id = languageOf(name);
    if (id) {
      loadLanguage(id).then(
        (support) => {
          if (!alive) return;
          for (const view of views) view.dispatch({ effects: language.reconfigure(support) });
        },
        // Without its language the diff is still shown, as plain text.
        () => {},
      );
    }
    return () => {
      alive = false;
      destroy();
    };
  }, [name, before, after, layout]);

  return <div ref={host} data-slot="diff-editor" data-layout={layout} />;
}
