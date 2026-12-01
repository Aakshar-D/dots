// The editor of the Code screen: one CodeMirror view that shows the open tab's document and
// keeps every other tab's, with its undo history, cursor and scroll, until its tab is closed.
import { indentWithTab } from "@codemirror/commands";
import { syntaxHighlighting } from "@codemirror/language";
import { Compartment, EditorState, type Extension, type Text } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { classHighlighter } from "@lezer/highlight";
import { basicSetup } from "codemirror";
import { type Ref, useEffect, useImperativeHandle, useRef } from "react";

import { languageOf, loadLanguage } from "./languages";

/// What the screen asks of the editor. A document is named by its tab's key.
export type EditorHandle = {
  /// The document's text with the line ends the file had, or null for a key it does not hold.
  /// The document as it is now is remembered as what a save in progress is saving.
  text: (key: string) => string | null;
  /// The save that `text` started went through: that document is the saved one now.
  markSaved: (key: string) => void;
};

type Doc = {
  state: EditorState;
  /// The document as it is on disk, as far as the editor knows.
  saved: Text;
  /// The document a save in progress is writing.
  saving: Text | null;
  /// The file's line end, put back when its text is read for a save.
  eol: string;
  dirty: boolean;
  /// The language's support has been asked for.
  language: boolean;
  /// The language help the document has now.
  help: Extension | null;
};

/// Holds the language of each document; every document configures it for itself.
const language = new Compartment();
/// Holds the language help of each document (screens/code/lsp.ts), when it has any.
const help = new Compartment();

/// Sage's colours, from the theme's own variables, so the editor follows light and dark. The
/// colours of the code itself are in index.css (`.tok-…`).
const theme = EditorView.theme({
  "&": {
    fontSize: "13px",
    color: "var(--foreground)",
    backgroundColor: "var(--card)",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "ui-monospace, 'Cascadia Code', Consolas, Menlo, monospace",
    lineHeight: "1.5",
  },
  ".cm-content": { caretColor: "var(--foreground)" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--foreground)" },
  ".cm-gutters": {
    backgroundColor: "var(--card)",
    color: "var(--muted-foreground)",
    borderRight: "1px solid var(--border)",
  },
  ".cm-activeLine": { backgroundColor: "color-mix(in srgb, var(--muted) 55%, transparent)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--muted)", color: "var(--foreground)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground":
    { backgroundColor: "var(--sidebar-accent)" },
  ".cm-selectionMatch": { backgroundColor: "var(--accent)" },
  ".cm-searchMatch": {
    backgroundColor: "var(--needs-surface)",
    outline: "1px solid var(--needs-border)",
  },
  ".cm-searchMatch.cm-searchMatch-selected": { outline: "2px solid var(--needs)" },
  "&.cm-focused .cm-matchingBracket": {
    backgroundColor: "var(--accent)",
    outline: "1px solid var(--border)",
  },
  ".cm-foldPlaceholder": {
    backgroundColor: "var(--muted)",
    border: "1px solid var(--border)",
    color: "var(--muted-foreground)",
  },
  ".cm-panels": {
    backgroundColor: "var(--popover)",
    color: "var(--popover-foreground)",
  },
  ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--border)" },
  ".cm-panels.cm-panels-bottom": { borderTop: "1px solid var(--border)" },
  ".cm-tooltip": {
    backgroundColor: "var(--popover)",
    color: "var(--popover-foreground)",
    border: "1px solid var(--border)",
  },
  ".cm-tooltip-autocomplete ul li[aria-selected]": {
    backgroundColor: "var(--accent)",
    color: "var(--accent-foreground)",
  },
  ".cm-textfield": {
    backgroundColor: "var(--card)",
    color: "var(--foreground)",
    border: "1px solid var(--border)",
  },
  ".cm-button": {
    backgroundImage: "none",
    backgroundColor: "var(--muted)",
    color: "var(--foreground)",
    border: "1px solid var(--border)",
  },
});

/// How every editor of the Code screen looks: the theme and the colours of the code.
export const look: Extension = [theme, syntaxHighlighting(classHighlighter)];
/// The editor fills its place and scrolls inside it.
const fill = EditorView.theme({ "&": { height: "100%" } });

/// `docKey` names the document to show; a key not seen before starts from `text`, and `text`
/// is not read again for it. `name` is the file's name, for its language and the editor's
/// label. `keep` lists the keys of the open tabs: a document of no tab is forgotten.
export function CodeEditor(props: {
  ref?: Ref<EditorHandle>;
  docKey: string;
  name: string;
  text: string;
  keep: string[];
  onDirty: (key: string, dirty: boolean) => void;
  onSave: () => void;
  /// A place to put the cursor at and bring into view, in the document `key`: a search match
  /// that was picked. `n` is new for each pick, so the same place can be picked again.
  reveal?: { key: string; line: number; column: number; n: number } | null;
  /// The language help for the shown document (a language server's completions and
  /// problems), or null. It can come and go while the document is open.
  help?: Extension | null;
}) {
  const { docKey, name, text } = props;
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const docs = useRef(new Map<string, Doc>());
  const shown = useRef<string | null>(null);
  // The extensions are made once per document; they call what the screen passes now.
  const latest = useRef(props);
  latest.current = props;

  /// Tells the screen when the shown document starts or stops differing from the saved one.
  function report(key: string, doc: Doc, now: Text) {
    const dirty = !now.eq(doc.saved);
    if (dirty === doc.dirty) return;
    doc.dirty = dirty;
    latest.current.onDirty(key, dirty);
  }

  useImperativeHandle(props.ref, () => ({
    text(key) {
      const doc = docs.current.get(key);
      if (!doc) return null;
      const now = shown.current === key && view.current ? view.current.state.doc : doc.state.doc;
      doc.saving = now;
      return now.sliceString(0, now.length, doc.eol);
    },
    markSaved(key) {
      const doc = docs.current.get(key);
      if (!doc?.saving) return;
      doc.saved = doc.saving;
      doc.saving = null;
      const now = shown.current === key && view.current ? view.current.state.doc : doc.state.doc;
      // What was typed while the save was on its way is still unsaved.
      doc.dirty = !now.eq(doc.saved);
      latest.current.onDirty(key, doc.dirty);
    },
  }));

  // The view lives as long as the editor does.
  useEffect(
    () => () => {
      // The shown document as it was left: in development React makes the view twice, and
      // the second one starts from what is kept here.
      const mine = shown.current ? docs.current.get(shown.current) : undefined;
      if (mine && view.current) mine.state = view.current.state;
      view.current?.destroy();
      view.current = null;
      shown.current = null;
    },
    [],
  );

  useEffect(() => {
    let doc = docs.current.get(docKey);
    if (!doc) {
      const state = EditorState.create({
        doc: text,
        extensions: [
          keymap.of([
            {
              key: "Mod-s",
              preventDefault: true,
              run: () => {
                latest.current.onSave();
                return true;
              },
            },
            indentWithTab,
          ]),
          basicSetup,
          language.of([]),
          help.of([]),
          look,
          fill,
          EditorView.contentAttributes.of({ "aria-label": `Editor, ${name}` }),
          EditorView.updateListener.of((update) => {
            const mine = docs.current.get(docKey);
            if (update.docChanged && mine) report(docKey, mine, update.state.doc);
          }),
        ],
      });
      doc = {
        state,
        saved: state.doc,
        saving: null,
        // A file keeps the line end it came with; CodeMirror itself works with `\n`.
        eol: text.includes("\r\n") ? "\r\n" : "\n",
        dirty: false,
        language: false,
        help: null,
      };
      docs.current.set(docKey, doc);
    }
    if (!view.current) {
      view.current = new EditorView({ state: doc.state, parent: host.current! });
    } else {
      view.current.setState(doc.state);
    }
    shown.current = docKey;

    const id = languageOf(name);
    if (id && !doc.language) {
      doc.language = true;
      const mine = doc;
      loadLanguage(id).then(
        (support) => {
          const effects = language.reconfigure(support);
          if (shown.current === docKey && view.current) view.current.dispatch({ effects });
          else mine.state = mine.state.update({ effects }).state;
        },
        // Without its language the file is still shown, as plain text.
        () => {},
      );
    }
    return () => {
      // The document as it was left, for when its tab is shown again.
      const mine = docs.current.get(docKey);
      if (mine && view.current && shown.current === docKey) mine.state = view.current.state;
    };
    // `text` and `name` belong to the key: a key's document is made once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [docKey]);

  const helpNow = props.help ?? null;
  useEffect(() => {
    const mine = docs.current.get(docKey);
    const shownView = view.current;
    if (!mine || !shownView || shown.current !== docKey || mine.help === helpNow) return;
    mine.help = helpNow;
    shownView.dispatch({ effects: help.reconfigure(helpNow ?? []) });
  }, [helpNow, docKey]);

  const revealed = useRef(0);
  const reveal = props.reveal;
  useEffect(() => {
    const shownView = view.current;
    if (!reveal || !shownView || reveal.key !== docKey || reveal.n === revealed.current) return;
    revealed.current = reveal.n;
    const doc = shownView.state.doc;
    const line = doc.line(Math.min(Math.max(reveal.line, 1), doc.lines));
    const at = Math.min(line.from + Math.max(reveal.column - 1, 0), line.to);
    shownView.dispatch({
      selection: { anchor: at },
      effects: EditorView.scrollIntoView(at, { y: "center" }),
    });
    shownView.focus();
    // Kept with the document too: in development React runs every effect twice, and the view
    // made the second time starts from the kept state.
    const mine = docs.current.get(docKey);
    if (mine) mine.state = shownView.state;
  }, [reveal, docKey]);

  const keep = props.keep.join("\n");
  useEffect(() => {
    const open = new Set(keep.split("\n"));
    for (const key of docs.current.keys()) if (!open.has(key)) docs.current.delete(key);
  }, [keep]);

  return <div ref={host} data-slot="code-editor" className="h-full min-h-0 overflow-hidden" />;
}
