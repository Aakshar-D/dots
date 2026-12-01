# The Code screen

Date: 2026-12-01. Status: being built, one pull request per slice.

## 1. What it is

A screen in Sage for looking at and changing the files a sol works on, without leaving Sage.
It is opened from an icon at the top of the rail. It shows one sol's folder as a file tree,
opens its files in tabs, and edits them in a code editor.

It is Sage's own screen, built from CodeMirror 6 (the editor) and, in a later slice, xterm.js
(the terminal). It is not an embedded copy of another IDE: no extensions, no debugger. For
heavy work the person still opens the folder in the editor they already have.

### Why not a full IDE inside Sage

Looked at on 2026-12-01 and turned down:

- The VS Code server projects publish no Windows build (code-server) or document Linux only
  (OpenVSCode Server). Sage would have to build VS Code's server itself for Windows x64,
  Windows ARM64 and Mac, each month. Microsoft's extension marketplace may not be used.
- Eclipse Theia works on Windows and Mac, but its back end is a Node.js process. Sage is a
  Tauri app with no Node.js: it would have to ship or download Node.js and Theia, run them
  beside itself and keep them updated on three targets.
- Zed (GPL) and Lapce are apps with their own windows, not parts another app can show.

CodeMirror is MIT, a few hundred kilobytes, plain browser code with no background workers,
and so runs the same in WebView2 (Windows) and WebKit (Mac).

## 2. The folder

The screen opens the folder of a sol (`DotSpec.workdir`). The person picks the sol at the top
of the screen. A sol in worktree mode runs in worktrees of its own; the screen shows the
folder itself, not a run's worktree.

**The screen never sends a folder, only a sol's id and a path inside its folder.** The core
looks the folder up in the sol's record and checks every path (`code_files::resolve`):

- no `..`, no drive, no absolute path, no colon (a drive, or another stream of a file on
  Windows);
- where the path leads once links are followed must still be inside the folder, so a link in
  the folder that leads out of it is refused;
- what it names must exist.

This keeps the rule in `commands.rs`: the webview cannot make the back end read or write an
arbitrary path.

## 3. Slices

Each slice is its own pull request, each on top of the one before.

1. **Files** (this slice): the rail icon, the screen, the tree, tabs, the editor, save.
2. **Changes**: what a sol's run changed, as a side-by-side diff in the editor; approve from
   there.
3. **Terminal**: a terminal in the sol's folder (xterm.js and a pty in Rust).
4. **Search and git**: search across the folder's files; git status marks in the tree; new
   file, rename and delete.
5. **Language help**: completion and problems from language servers.

## 4. Slice 1: files

### 4.1 Commands

| Command | Takes | Answers |
|---|---|---|
| `code_list` | `dot_id`, `dir` | `CodeListing`: the folder's entries, one level, folders first, then by name without case. `.git` is left out. At most 2000 entries; `truncated` says more exist. |
| `code_read` | `dot_id`, `path` | `CodeFile`: `text` with the text and a `stamp`; `binary` (a NUL byte in the first 8000 bytes, or not UTF-8); `too_large` (over 2 MB). |
| `code_write` | `dot_id`, `path`, `text`, `stamp` | `CodeSaved` with the new `stamp`. |

A **stamp** is the file's change time and length. A save sends the stamp of the read (or of
the last save). If the file's stamp is another one now, a sol or another program changed it
since: the save answers `conflict` and writes nothing. A save with no stamp overwrites.

A save writes the file in place, so the file keeps its permissions and what links to it. It
makes no new file (slice 4 adds that), refuses a read-only file, and refuses text over 2 MB.

### 4.2 The screen

- Route `/code/:dotId`; `/code` goes to the first sol. With no sols it says so.
- Top: the sol picker, the folder's path, **Refresh files**.
- Left: the tree. A folder's entries are read when it is first opened.
- Right: the tabs, the editor, and a line with the path, the language, **Saved** or **Not
  saved**, and **Save** (also Ctrl+S, Cmd+S on a Mac).
- One editor view shows the open tab; every other tab's document is kept with its undo
  history, cursor and scroll until its tab is closed.
- A file keeps its line ends: a file with CRLF is saved with CRLF. A file with both kinds is
  saved with CRLF throughout.
- A conflict shows a strip: **Reload from disk** (what was typed is dropped) or **Overwrite**.
- Closing a tab with changes asks first. Leaving the screen, or picking another sol, with
  changes in any tab asks first.
- A file that is not text, or is over 2 MB, is named with the reason and not opened.
- The editor's colours are the theme's own variables, so it follows light and dark.
- Each language's code is fetched when a file of that language is first opened.

### 4.3 Not in slice 1

- The tree does not follow changes on disk by itself; **Refresh files** lists again. An open
  tab is not re-read; the stamp stops a blind overwrite.
- No new file, rename or delete. No search across files. No terminal.
- Only UTF-8 text.
- The editor itself is not covered by the screen's tests (jsdom has no layout); it has a
  small test of its own, and was looked at in a browser.
