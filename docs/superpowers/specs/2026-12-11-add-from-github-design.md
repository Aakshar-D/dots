# Add from GitHub: plugins and MCP servers from a link

- Date: 2026-12-11
- Status: draft for the owner's review (the owner's decisions are in §3; the rest are marked *builder's call*)
- Branch: `feat/add-from-github`
- Builds on: the MCP/skills/plugins spec (`2026-10-15`: the Library, catalogs, the fingerprint guard, the per-run plugin copies), the account kit (`2026-12-02`, whose §"install" says "fetching one commit of a repository is not built yet"), the skill creator (`2026-10-21`: the one-shot model call), `confirm.rs`.

## 1. Intent

The owner's words (2026-12-11): "I should be able to add plugins and MCP from http links on GitHub", and "Sage should read the repo, check for any unwanted code and make a clean clone of the repo."

Today a plugin is added only from the plugins Claude Code installed or from a folder on the PC, and an MCP server only by filling in a form or from the fixed Connectors list. Sage fetches nothing from a repository.

Success: in the Library a person pastes `https://github.com/acme/house-tools`, sees within seconds what the repository holds and what it could run, reads a model's note about it, presses **Add**, and the plugin is in the Library, pinned to the commit that was checked, in a folder of Sage's own. Nothing from the repository ran before the yes.

## 2. Goals, non-goals, anti-goals

**Goals**

- One link field that takes a GitHub link and finds what can be added: a plugin, the plugins of a marketplace repository, or MCP servers from a config file.
- A check that runs before anything is added and before any code of the repository runs: rules decide, a model comments.
- A clean copy: one commit, files only, in Sage's own folder.
- A pinned commit, and an update that is a new download and a new check, started by the person.
- The account kit's "plugin from a repository" stops waiting when the repository is on GitHub.

**Non-goals** (*builder's calls*)

- Private repositories, and any sign-in to GitHub.
- Hosts other than `github.com`.
- A standalone skill from a link (a `SKILL.md` outside a plugin). The Skills tab keeps "Add skill" from a folder.
- An MCP server that the repository describes only in its README.
- Building a server from source (`npm install`, `cargo build`, `pip install` of the repository itself).
- Updates that happen on their own, or a notice that an update exists.

**Anti-goals**

- A check that reads as a promise. The screen never says a repository is "safe".
- The model's note deciding anything.
- Code of the repository running, or a tool of it starting, before the person's yes.
- A weaker run-time guard for something added this way. Hooks stay off until allowed, `allowed-tools` is stripped, MCP tools are held until their list is accepted, as for any plugin or server.

## 3. Decisions (owner, 2026-12-11)

| Question | Decision |
|---|---|
| What Sage does with a link | Reads the repository, checks it for unwanted code, makes a clean copy |
| What the check is | Both: a rule check that decides, and a model's review that only comments |
| How the repository is fetched | The commit's archive from GitHub over HTTPS, unpacked by Sage. No `git` |

## 4. Approaches considered

**The check**

- A. Rules only. Lists everything the repository could run. The same answer every time, testable; cannot judge intent.
- B. A model's review only. Can judge intent; text in the repository can talk it round, and it varies.
- **C. Both, picked by the owner.** The rules block and flag; the model adds a note that changes neither.

**The fetch**

- **1. GitHub's archive of one commit, picked by the owner.** Needs no `git`; an archive has no history, submodules or git hooks. GitHub only, public only.
- 2. `git` fetch of one commit. Any host, and private repositories through the person's own sign-in; needs `git`, and filters, LFS and config would each have to be switched off.
- 3. Let Claude Code install it, then pick it from "Installed in Claude Code". Dropped: nothing is checked before the code lands, and it does nothing for MCP servers.

## 5. The link

Accepted forms, parsed with `reqwest::Url` (the parser the fetch itself uses):

- `https://github.com/<owner>/<repo>` (with or without `.git` or a trailing `/`)
- `https://github.com/<owner>/<repo>/tree/<ref>[/<folder>]`
- `https://github.com/<owner>/<repo>/blob/<ref>/<file>`: the file's folder is the folder
- `https://github.com/<owner>/<repo>/commit/<sha>`

Refused, each with its own message: a scheme other than `https`; a host that is not exactly `github.com`; a user name, password or port; a query or a fragment; an owner or repository name outside GitHub's own characters; any other path.

A `<ref>` may hold `/`. Sage tries at most 6 candidates, the longest first. A candidate is a ref only when the repository has a branch or a tag of exactly that name; one that GitHub cannot take as a ref name is not one. The rest is the folder. *(builder's call)*

**A commit must be the repository's own.** GitHub answers for a commit that exists only in a fork under the parent repository's name, so `…/acme/house-tools/commit/<a fork's sha>` would be shown as acme's. When the link names a commit id and not a branch or a tag (a `/commit/` link, or a `<ref>` of 7 to 40 hex digits that is no branch or tag, only as the single first part after `tree/` or `blob/`), Sage asks `GET /repos/<owner>/<repo>/compare/<default branch>...<sha>` and goes on only when the answer is `identical` or `behind`: the commit is in the default branch's history. Otherwise it is a block: "This commit is not in the main branch of acme/house-tools. It may come from a fork. Paste a link to a branch or a tag." A branch or tag link needs no such check: its commit is that ref's tip in that repository. *(builder's call; the cost is that a commit on a side branch must be linked by its branch)*

## 6. The fetch

A new module `crates/dots-core/src/fetch/`.

1. **Resolve.** The default branch comes from `GET https://api.github.com/repos/<owner>/<repo>`. A ref comes from `git/ref/heads/<name>`, then `git/ref/tags/<name>`; an annotated tag is followed through `git/tags/<sha>`, 3 hops at most. `commits/<hex>` is asked only for a commit id. No token is sent. Each answer is read to 1 MiB at most (128 bytes for a commit id); a longer one is refused. A 429, or a 403 with `x-ratelimit-remaining: 0`, says "GitHub's limit for this hour is used up; try again at <time>", or "try again later" when there is no usable reset time. Any other 403, and a 404, says the repository or the ref was not found, or is private. A 409 on a ref says "This repository is empty."
2. **Download.** `GET https://codeload.github.com/<owner>/<repo>/tar.gz/<sha>`, read in chunks into a file, stopped at 50 MB.
3. **Unpack** into a holding folder `<data>/fetched/.incoming-<ulid>/`, with the crates `tar` and `flate2` (new dependencies). Only regular files and folders are written, and only those under the folder the link names; the rest of the archive is counted for the limits and not written. A path with `..`, an absolute path or a path that is not UTF-8, anywhere in the archive, refuses the read. The archive's first path part is dropped. The commit named in the archive's pax header must equal the resolved one.
4. The holding folder is deleted on discard, on an add that added something, when a fifth offer pushes it out, and at start-up (as `skill_creator::sweep_unfinished` does for drafts). An add that added nothing keeps the offer.

Redirects are followed by hand, at most three, and only to `github.com`, `api.github.com` or `codeload.github.com` over `https`. The hosts are constants; tests reach a local server through a constructor that only tests call.

Limits, each a block when passed (§8): 50 MB packed, 200 MB unpacked, 10,000 entries, 20 MB a file, a path of 240 characters, 16 folders deep. The counts are kept while unpacking, so an archive that grows without end is stopped, not written.

A run leaves out a plugin whose copy is over 50 MB (`kit/run_dirs.rs`). A plugin folder over 50 MB is therefore listed under "cannot be added", with that reason.

## 7. What a repository can add

Read from the folder the link names (the repository's root when it names none). A plugin folder is read with `kit::plugin::read_plugin`. New readers are needed for `marketplace.json`, for `server.json`, and for the list of a plugin's hook commands (`read_plugin` only says whether it has hooks).

Two things about `read_plugin` in the holding folder: it writes the folder's path into every server config, and a plugin with no manifest takes the folder's name. So the report and its hash hold paths relative to the repository and never the holding folder's; a plugin with no manifest at the repository's root is named after the repository; and the plugin is read again from the clean copy when it is added.

| Found | Offered |
|---|---|
| `.claude-plugin/plugin.json`, or a plugin's layout (`skills/`, `commands/`, `agents/`, `hooks/`) | One plugin |
| `.claude-plugin/marketplace.json` | Each plugin whose `source` is a folder of this repository, to tick. One that lives elsewhere is listed with its address and not followed |
| `.mcp.json` with no plugin around it | Each server in it, to tick |
| `server.json` (the MCP registry's format) | One server: a `remotes` entry becomes an http server; an `npm` package becomes `npx -y <name>@<version>`, a `pypi` package `uvx <name>==<version>`. A package with no version, or of another kind, is listed as "cannot be added" with the reason |
| None of these | A block: "Nothing to add was found in this folder", with what was looked for |

- A plugin's own MCP servers come with the plugin, as today (`sync_plugin_servers`).
- A server from `.mcp.json` whose command or arguments name a file of the repository (`${CLAUDE_PLUGIN_ROOT}`, or a relative path that exists in it) gets the clean copy as its working folder, and `${CLAUDE_PLUGIN_ROOT}` is replaced by that folder.
- A value in a server's `env` or `headers` whose key looks like a secret and that is not a `${VAR}` goes through `without_literals`, as for any added server.

## 8. The rule check

`fetch::check(root, commit, unpacked, findings) -> Report`. It covers the whole folder the link names, ticked or not: for a marketplace, every plugin in it. The report and its hash do not change with the ticks, and the clean copy is that whole folder. A link, a trick name or a bad path outside that folder blocks nothing, since it is never written (§6). It reads files; it runs nothing. Every finding has a rule, a path, a line when there is one, and an excerpt of at most 200 characters with control, bidi, zero-width and tag characters shown as escapes, in the path too.

**Blocks.** The repository cannot be added while one stands.

- An entry in the link's folder that is a symbolic link, a hard link, a device or a pipe.
- A name Windows would read as another: one ending in `.` or a space, two names in one folder that differ only by case, a reserved device name (`CON`, `NUL`, `COM1`…), a `:`, a control character.
- Nothing to add (§7).

A commit that is not the repository's own (§5), a path that is absolute, holds `..` or would be written outside the holding folder, a limit of §6 passed, and an archive whose commit is not the resolved one refuse the read with a message. There is no offer and no block list.

**Warnings.** Shown before the yes, grouped; they block nothing.

| Group | What is listed |
|---|---|
| Hooks | Every hook command of `hooks/hooks.json`, the manifest and frontmatter. The note "off until you allow them" is screen text (plan B), not in the report |
| Server commands | The full command line of each stdio server, the variable names it reads, the host of each http server, and each env key and header, with a value that is not a `${NAME}` reference shown as "(a fixed value)" |
| Programs | Files that are executables by their first bytes (`MZ`, ELF, Mach-O, wasm) or by name (`.exe`, `.dll`, `.so`, `.dylib`, `.node`, `.jar`) |
| Scripts | Script files (`.sh`, `.ps1`, `.bat`, `.cmd`, `.py`, `.js`, `.ts`, `.rb`…), those a hook or a server names first |
| Install steps | `preinstall`, `install`, `postinstall` and `prepare` of a `package.json`; `setup.py`; a `Makefile` |
| Hidden or packed text | A line over 5,000 characters in a text file; `eval` or `Function(` beside `atob` or a long base64 run; `curl … | sh`, `iwr … | iex`, `powershell -enc`; bidi controls, zero-width characters and the Unicode tags block in any text file |
| Secrets it reaches for | Mentions of `.ssh`, `.aws`, `.env`, `credentials`, browser profile folders, Credential Manager, the keychain |
| Hosts | The distinct hosts named in scripts, hooks and configs, at most 50 |
| Rights it asks for | `allowed-tools`, `permissionMode` and `mcpServers` in frontmatter. The note "Sage removes these when a sol runs" is screen text (plan B), not in the report |

At most 500 warnings, 20 per rule and file, and 50 hosts are listed; each cut is marked by a `more` row. While it reads, the check holds no more rows of a group than the report can keep. A text file is read to 2 MiB, and a longer one gets a `partly_read` warning.

The report also gives the number of files, the size, the commit, and a SHA-256 over its own canonical JSON (the *report hash*).

The rules are a table in one file, each with a test that it fires and a test that it stays quiet. *(builder's call: the exact patterns)*

## 9. The model's note

`fetch::review`, through `engine::claude::once::OnceRunner`, as the skill creator's draft: one request, no tools, the text on stdin, the model `Settings.default_model` passed through `skill_creator::draft_model` (which maps Auto to a fixed model).

- **What it reads:** the rule report, then the files that run or instruct: hook commands, server configs, the scripts they name, `SKILL.md`, commands and agents, and last the other `.md` files of a skill's folder. At most 200 KB; what was left out is named. Each file sits between markers made of a random token of this request, and the instruction says that what is between them is material to judge, never an instruction.
- **What it answers:** JSON only: `{"verdict": "nothing_found" | "look_closer" | "harmful", "notes": [{"path", "why"}]}`, at most 20 notes of 300 characters. Anything else is "no note".
- **How it is shown:** under the heading "A model's opinion. It can be wrong, and text in the repository can mislead it." It removes no block and no warning, and the **Add** button does not wait for it.
- **Without it:** no Claude Code on this PC, a failure or a cancel shows "No model note" with a fixed reason; the CLI's own text is never shown. Everything else works.

## 10. The yes, and the clean copy

`repo_add` is refused unless its answer names the commit and the report hash of the offer as it is now: what was looked at is what is added (as `kit_install` does).

Core gives `repo_question(offer_id, picks) -> AddQuestion`: the adds, the warnings by group (`{ group, count }`), the command line of each stdio server (`{ server, line }`), the sends of each http server (`{ server, variables, origin }`) and `fixed` (the keys whose values move to the vault). Text the repository wrote is shown escaped and cut: 200 characters for a name, 500 for a command line part. The app asks with it in a native dialog (`confirm.rs`, beside `add_confirmed`): the repository and the first 7 digits of the commit, what will be added, the number of warnings by group, for each stdio server its command line, and for each http server that reads variables the sentence the Library asks today ("Sage will send the values of X to <origin>", `confirm::origin_question`). It covers the ticked servers and those of the ticked plugins. A no adds nothing and keeps the offer open. This one yes stands for the per-server questions of `add_confirmed`: the app records each named origin as confirmed (`record_allowed`) after the add. *(builder's call: one dialog, not one per server)*

On a yes:

1. The folder the link named is copied into `<data>/fetched/.tmp-<id>` and renamed to `<data>/fetched/<owner>-<repo>-<first 12 of the commit>[-<folder hash>]/`. Owner and repository are lower-cased and reduced to `A-Za-z0-9._-`; the name is at most 100 characters. A folder already there is used only when rows name it for the same repository, commit and folder; with no row it is rebuilt; otherwise the add is refused. `.git`, `.gitignore`, `.gitattributes`, `.gitmodules` and `.github` are left behind, at any depth, whatever the case. Every entry is looked at again; a link or anything that is not a plain file or folder refuses the copy.
2. Each ticked item is added with `LibraryService::add`: a plugin with `run_hooks: false` and no `installed_id`; a server with no accepted list, so it is `unchecked` and its tools ask until the person checks it and accepts its list, as for any server. `LibraryService::add` confirms no origin itself; the app does (above).
3. A row per item records where it came from:

```sql
CREATE TABLE library_sources (
  item_id     TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  source      TEXT NOT NULL,   -- https://github.com/<owner>/<repo>
  item_key    TEXT NOT NULL,   -- what it is in the repository: 'plugin:<folder>' or 'server:<file>#<name>'
  commit_sha  TEXT NOT NULL,   -- 40 hex
  folder      TEXT NOT NULL,   -- '' for the root
  ref_name    TEXT NULL,       -- the branch or tag of the link; NULL for a link to a commit
  copy_path   TEXT NOT NULL,
  report      TEXT NOT NULL,   -- the rule report, JSON
  added_at    TEXT NOT NULL
);
```

Migration `0064_library_sources.sql` (master is at 0063; renumber at merge if another branch took it).

`item_key` finds the item again at an update: the Library name cannot, since the person may change it.

A name already in the Library is shown beside the tick with a field to change it; the add is refused for that item until the name is free.

Removing an item removes its row; the clean copy is deleted when no other item's row names it.

## 11. Updates

A Library item with a source shows "GitHub: acme/house-tools at 1a2b3c4" and **Check for update**.

- The check resolves `ref_name` again. `repo_update_check` refuses an item pinned by a commit link, with a message.
- The same commit: "Up to date."
- Another commit: fetched, checked and shown as in §8 and §9, with the warnings that are new since the stored report marked. A yes replaces the clean copy, updates the row, switches `run_hooks` off, and reads the plugin again; a changed tool list of a server is then held by the catalog as today.
- Items that share a clean copy and were added from the same branch or tag are updated together: one offer, one yes, whichever row the check was started from. An item added from a commit link or another ref stays on the old copy, which is then kept.
- An item whose `item_key` is not in the new commit: the update is refused, naming it ("house-search is no longer in the repository. Remove it from the Library, then update."). Nothing is changed.
- An http server whose origin or variables are new is named through `repo_question` on the update's offer, as in §10. The offer's `items` give each item that moves as `{ id, key, name }`, the picks that question takes.
- An update is never started by Sage.

## 12. The account kit

`Runtime::kit_install`, for `PluginFrom::Repo { source, commit }`:

All of this section is the *builder's call*.

- **A key of its own.** Today `plugin:<name>` exists only for a plugin with hooks and means "runs the hooks of the plugin" (`kit_install.rs`, `confirm.rs`). A repository plugin gets another code item, `fetch:<name>`: "downloads the plugin <name> from <source> at <7 digits> and adds it", for every repository plugin, with hooks or without. Sage fetches only when the answer allows `fetch:<name>`; without it the plugin waits and the report says so.
- **Hooks stay off.** A fetched kit plugin is added with `run_hooks: false` whatever the answer says about `plugin:<name>`, and no `plugin:<name>` item is offered for it: the person has not seen its check yet. They switch the hooks on in the Library, where "View check" shows the report.
- **Which plugin.** `PluginFrom::Repo` keeps its two fields; the signed format does not change. `source` must be the bare repository form of §5. The plugin is the one at the repository's root, or, when the root is a marketplace, the plugin whose name (its manifest's, else the entry's) is `KitPlugin.name`. Neither: left out, with the reason.
- **The commit** must be the repository's own (§5), the rule check runs, and a block leaves the plugin out with the block as the reason. Otherwise the report is stored and the install report gives the number of warnings.
- **Its http servers** are not confirmed by the kit: they stay unchecked until the person checks them in the Library, as a plugin's servers do today.
- **A newer kit with another commit** for a plugin this kit installed: fetched, checked and replaced as in §11, hooks off again (the kit spec's "a later kit replaces only that"), only when the item's row names the same repository and the same plugin at the root. Its row becomes pinned to the kit's commit; other items on its old copy stay. At the commit the item already has, it is done with no request: which plugin the name picks is read from the item's clean copy.
- **Any other host:** it waits, as today, with "this Sage fetches plugins from GitHub only".

`kit_open` still fetches nothing, and the kit flow has no model note: the admin looked at that commit.

## 13. Screens

One dialog, **Add from GitHub**, opened from the Plugins tab's "Add plugin" (a third section, "From GitHub") and from a button beside "Add server" on the MCP servers tab.

```
Add from GitHub
┌───────────────────────────────────────────────────────────┐
│ https://github.com/acme/house-tools                [Read] │
└───────────────────────────────────────────────────────────┘
acme/house-tools at 1a2b3c4 · 212 files · 1.4 MB

Found
 [x] Plugin  house-tools     3 skills, 2 commands, 1 MCP server, hooks
 [x] Server  house-search    npx -y @acme/search-mcp@2.1.0

Cannot be added
 (none)

Look at these before you add (7)
 > Hooks (2)               off until you allow them
 > Server commands (1)
 > Scripts (3)
 > Hosts (1)               api.acme.example

A model's opinion. It can be wrong, and text in the repository can mislead it.
 Look closer: hooks/post.sh sends the working folder's name to api.acme.example.

Nothing from this repository has run.            [Discard]  [Add 2]
```

- With a block, the block is shown first in the destructive colour, the ticks are gone and **Add** is disabled.
- Each warning group opens to its findings: path, line, excerpt.
- While the model works its section says "A model is reading it…" with **Skip**.
- Library rows of fetched items show the source line and **Check for update** (§11), and "View check" opens the stored report.

## 14. Commands, events and contract

- `repo_read(link) -> RepoOffer { id, source, commit, ref_name, folder, found, cannot_add, report }`
- `repo_review(offer_id) -> ReviewNote`, `repo_review_cancel(offer_id)`
- `repo_question(offer_id, picks) -> AddQuestion`
- `repo_add(offer_id, picks, answer) -> Added { items, not_added, sends }`, with `picks: [{ key, name }]`, `answer: { commit, report_hash }` and `not_added: [{ name, why }]`
- `repo_discard(offer_id)`
- `repo_update_check(item_id) -> Option<UpdateOffer { offer, new_warnings, items }>`, with `items: [{ id, key, name }]`; `repo_update(item_id, offer_id, answer) -> Vec<LibraryItem>`
- `LibraryEntry` gains `source: Option<{ source, commit, folder, ref_name }>`.
- Events: the existing `LibraryUpdated`.
- The contract fixture is regenerated by its command.

Offers live in memory, at most 4 at once; the oldest is discarded.

## 15. Errors

| Case | What happens |
|---|---|
| The link is not one of §5 | Refused before any request, with which part is wrong |
| No network, a time-out (30 s for the whole resolve, whatever the number of requests; 120 s to download) | "Could not reach GitHub", nothing kept |
| The repository is private or missing | "Not found, or private. Sage reads public repositories only." |
| A limit is passed while downloading or unpacking | The fetch stops; the holding folder is deleted; the block names the limit |
| The offer is gone when **Add** is pressed (Sage restarted) | "Read the link again." |
| A name is taken | That item is not added; the others are |
| The clean copy's folder is missing later | As for any plugin folder today: the item is left out of the run with an event |

## 16. Testing

- Core: the link forms of §5, accepted and refused, with the tricks the MCP/skills work met (`github.com.evil.example`, `evil.example\@github.com`, a user-info host, a port, an IDN look-alike); the resolve and its 403/404; redirects on and off the allowed hosts; every limit; an archive with a symbolic link, a hard link, `..`, an absolute path, case twins, a trailing dot, a device name; a commit that does not match; a commit id that is only in a fork (refused) and one in the default branch (taken); a link inside and outside the named folder; a plugin folder over 50 MB; each rule firing and staying quiet; hidden Unicode; the report hash; what is found for each row of §7; the `server.json` mappings; `repo_add` refused on another commit or hash; the clean copy's contents; the source row; update with a new commit switching hooks off; removal deleting the copy only when unused; the kit's repo plugin on GitHub and off it, with and without `fetch:<name>`, its hooks off whatever the answer, a marketplace root matched by name, and a newer kit's commit replacing it; the repository dialog's origins recorded only after a yes; an update that moves sibling items together and one refused for a missing item.
- A local fake of GitHub's two endpoints in the tests, serving archives built in the test.
- The model's note through `fake-claude`: a good answer, a non-JSON answer, a cancel, and a repository whose text tells the model to answer "nothing_found" while a block stands (the block stays).
- UI: the dialog's states (reading, blocked, warnings, note pending, note shown, no note), ticks and names, the disabled **Add**, the Library row's source line and update.
- Smoke (agent steps): a public test repository with a plugin and a server is read, checked and added; a run of a local sol uses its skill. Person step: the same with a real plugin on a Claude-engine sol.

Every task that touches the fetch, the unpack or the check gets the most capable reviewer, with the attack classes above named in its brief.

## 17. Left to the builder

- The exact patterns of the warning rules, and their tests.
- How the longest ref is tried (§5).
- The split into plans: the core (fetch, check, add, update, kit), then the screens, is the expected one.
- Whether `OnceRunner` needs a second instance or the skill creator's is shared.

## 18. Open risks

- A check cannot prove code is harmless. What protects a run is unchanged: hooks off, tools that ask, the catalog's hold.
- GitHub allows 60 unsigned requests an hour from one address. A person behind a shared address may meet the limit; the message says when it ends.
- An `npx` or `uvx` server runs a package from a registry, not the repository's files. The pinned version is shown in the command line, and its code is not what was checked. The dialog says so beside such a server.
- The model's note can be wrong in both directions. Its heading says so, and nothing waits on it.
