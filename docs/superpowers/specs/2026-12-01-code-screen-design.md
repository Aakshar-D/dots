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

## 5. Slice 2: changes

The left pane has two views: **Files** and **Changes**. Changes lists the sol's runs that wait
for review (the Inbox's `review_runs` of this sol), each with the files it changed. The button
carries the count.

### 5.1 Command

`run_file_sides(run_id, path)` answers `FileSides`: the file `before` the run and `after` it.
A side is `text`, `absent` (the run added the file, or deleted it), `binary` or `too_large`.

- A worktree run: before is the file in the run's base commit (`git cat-file`), after is the
  file in the worktree on disk. `path` is checked as in section 2 and may not lead out of the
  worktree.
- A folder run: both sides come from the run's checkpoint (the blobs of its two snapshots),
  not from the disk, which may have changed since. Only a path the run changed has sides.

The list of files comes from the commands the Inbox already uses: `worktree_diff` for a
worktree run, `run_changes_preview` for a folder run.

### 5.2 The screen

- A changed file opens in a tab of its own, named `name (changes)`, beside any tab of the file
  itself.
- The diff is read only. Side by side: before on the left, after on the right. **One column**
  shows both in one editor, the removed lines in place. A pane narrower than 640 px starts in
  one column. Unchanged stretches are folded.
- An added file has an empty left side, a deleted file an empty right side, and the strip
  above the diff says which.
- A file that is not text, or is over 2 MB, is named and no diff is drawn.
- **Mark reviewed** and **Discard worktree** are the Inbox's own buttons, shown per run. A
  reviewed run leaves the list. The run's title opens the run.

### 5.3 Not in slice 2

- A renamed file is compared under its new name, so it shows as all new.
- A change cannot be taken or refused piece by piece; undo of a folder run stays on the run's
  own screen.
- Tool approvals that wait in the Inbox are not shown here.

## 6. Slice 3: terminal

A terminal under the editor, in the folder of the sol: the **Terminal** button at the top of
the screen, or Ctrl+` (Cmd+` on a Mac). It is drawn by xterm.js; the shell runs on a pseudo
terminal in the app (`apps/dots-app/src/terminal.rs`, the `portable-pty` crate: ConPTY on
Windows, a pty on a Mac).

### 6.1 Commands and event

| Command | Takes | Answers |
|---|---|---|
| `terminal_open` | `dot_id`, `cols`, `rows` | the id of the terminal |
| `terminal_write` | `id`, `data` | nothing |
| `terminal_resize` | `id`, `cols`, `rows` | nothing |
| `terminal_close` | `id` | nothing |

The `terminal` event carries a `TerminalEvent`: `output` (text the shell printed, escape
sequences and all) or `exit` (the shell ended, with its exit code when it has one).

The shell is Windows PowerShell on Windows and the login shell of the person elsewhere. The
webview chooses neither the program nor the folder.

### 6.2 Safety

A terminal runs what is typed into it, as the person. It is the one place where the webview
can make this PC run a command of its own choosing. So:

- The first terminal in a folder since the app started is opened only after a yes in a native
  dialog that names the folder, like every other program the app starts for the webview
  (`confirm.rs`). A no answers `cancelled` and starts nothing.
- After that yes, writes to an open terminal are not asked about: asking per key would make a
  terminal useless. What this leaves open is said here on purpose: while a terminal is open,
  code running in the main window could type into it.
- Only the main window may call the commands (the app capability file); an app made by a sol
  runs in a frame of another origin and cannot.
- At most 4 terminals at once; a write takes at most 256 kB.

### 6.3 The screen

- The panel is 224 px high under the editor and holds one terminal. Closing the panel ends
  its shell; so does leaving the screen or picking another sol.
- When the shell ends the panel says so, with its exit code when that is not 0, and **New
  terminal** starts another.
- The terminal follows the light and dark themes, also when the theme changes while it is
  open, and tells the shell its size when the panel is resized.

### 6.4 Not in slice 3

- One terminal at a time on the screen, of a fixed height; no tabs of terminals, no split.
- The shell cannot be chosen. No link from a path a command printed to the file.
- A terminal does not outlive the Code screen.

## 7. Slice 4: search, git marks, and making, renaming and deleting

### 7.1 Commands

| Command | Takes | Answers |
|---|---|---|
| `code_search` | `dot_id`, `query`, `case_sensitive` | `SearchResults`: the lines that hold the text, one match a line, in the order of their paths; at most 500, `truncated` says more exist. |
| `code_status` | `dot_id` | `CodeStatus`: whether the folder is in a git repository, and its files that differ from the last commit, each `modified`, `added`, `deleted`, `untracked` or `conflict`. |
| `code_create` | `dot_id`, `path`, `dir` | nothing. Makes an empty file, or a folder. |
| `code_rename` | `dot_id`, `from`, `to` | nothing. Renames or moves. |
| `code_delete` | `dot_id`, `path` | nothing. Deletes for good, after a native question. |

Search skips what git ignores (also in a folder that is no repository but has a `.gitignore`),
`.git`, files that are not text and files over 2 MB, and reads at most 20,000 files.

The status is `git status --porcelain=v1` run in the folder. A folder inside a larger
repository sees its own files by its own paths. With no repository, or no git, `git` is false.

### 7.2 Safety

- A new name is one plain name: no `/`, `\`, `:`, no control characters, not `.git`, no space
  at either end. The folder it goes in must resolve inside the folder of the sol (section 2).
- Create and rename never write over what is there: a taken name answers `conflict`.
- Rename and delete act on the entry itself. A link is renamed or removed; what it leads to
  is not touched.
- A delete cannot be undone and does not go to the Recycle Bin or the Trash. So the app asks
  first in a native dialog that names the full path and, for a folder, how many files are in
  it. A no answers `cancelled` and deletes nothing. The webview cannot delete without it.
- The folder of the sol itself can be neither renamed nor deleted from here.

### 7.3 The screen

- The left pane has a third view, **Search**, between Files and Changes: a box, **Match
  case**, and the lines found, grouped by file. It searches once the typing pauses, from 2
  characters. A line opens its file with the cursor at the match.
- The tree marks each changed file with a letter (M changed, A added, U new, ! in conflict)
  and its colour, and each folder that holds a change with a dot. The marks are read again
  after a save, a change made from the tree, and **Refresh files**.
- **New file** and **New folder** on top of the tree make one in the folder of the sol. Each
  entry has a menu: **New file here** and **New folder here** (a folder), **Rename**,
  **Delete**. A name is asked for in a small dialog; the refusal of the core shows under the
  box. A new file is opened.
- A file with a tab that has unsaved changes is not renamed or deleted: the screen says to
  save or close it first. Otherwise the tabs of a renamed or deleted file, or of the files in
  such a folder, are closed.

### 7.4 Not in slice 4

- Search is plain text: no regular expressions, no whole-word, no replace.
- A deleted file has no row to mark; a renamed file is marked as git reports it.
- No drag and drop in the tree, no copy, no multi-select.
- The marks do not follow git by themselves between the moments listed above.

## 8. Slice 5: language help

Completions, problems, hover, signature help, go to definition, find references, rename and
format, from a language server the app runs in the folder of the sol. It is off until the
person presses **Language help** in the line under the editor.

### 8.1 How it is built

- CodeMirror has a client for the Language Server Protocol (`@codemirror/lsp-client`, MIT). It
  speaks the protocol; the screen only gives it a transport (`ui/src/screens/code/lsp.ts`).
- The core carries the messages (`crates/dots-core/src/code_lsp.rs`): it starts the server
  with its stdin and stdout piped, puts the `Content-Length` header on what the screen sends,
  and takes it off what the server answers.
- Commands `lsp_servers`, `lsp_start`, `lsp_send`, `lsp_stop`; event `lsp` (`message`, `exit`).

### 8.2 The servers

A fixed list in the core. The screen can start no other program.

| Server | Program looked for | For |
|---|---|---|
| rust-analyzer | `rust-analyzer` | Rust |
| TypeScript language server | `typescript-language-server --stdio` | JavaScript, TypeScript |
| Pyright | `pyright-langserver --stdio` | Python |
| gopls | `gopls` | Go |

Sage does not install them. A program is looked for on `PATH` and in the folders the usual
installers use (`~/.cargo/bin`, `~/go/bin`, `~/.local/bin`, the npm and Bun global folders,
Homebrew on a Mac). A server that is not found shows a disabled button that says which
program is missing.

### 8.3 Safety

- A language server reads the project and may build or run parts of it: rust-analyzer runs
  build scripts and procedural macros, as `cargo check` does. Opening a project with one is
  as much a matter of trust as building it.
- So the first start of a server in a folder since the app started is asked about in a native
  dialog that names the server, the program and the folder. A no answers `cancelled` and
  starts nothing.
- The program is the one found for that server and the folder is the sol record's; the
  webview chooses neither.
- What a server shows in a hover or beside a completion is text from the project and its
  libraries. Its HTML is cleaned before it is shown (`sanitizeHtml`): scripts, frames, styles,
  event handlers and addresses other than `http`, `https` and `file` are taken out.
- At most 4 servers at once; a message is at most 32 MB; a server that sends what is no
  message is ended.

### 8.4 The screen

- **Language help** shows for a file whose language has a server. Pressed, it starts the
  server; pressed again, it stops it. It stays on for the other files of that language.
- Only the shown file is open on the server.
- When the server ends by itself the button goes off and the screen says so.
- Leaving the screen or picking another sol stops its servers.

### 8.5 Not in slice 5

- No debugger and no extensions: this is language help, not all of an IDE.
- Sage does not install or update the servers, and has no setting for another program or for
  a server's own options.
- Problems show in the open file only; there is no list of the problems of the whole project.
- Go to definition in another file is not followed into that file.
- A server does not outlive the Code screen, so a large project is read again each time.
