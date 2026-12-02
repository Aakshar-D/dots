# Account kit: an admin's skills, plugins, apps, context and sols for everyone in the account

- Date: 2026-12-02
- Status: approved in outline by the owner on 2026-12-02; builder's calls marked
- Builds on: accounts and members (`2026-10-28`, whose §13 names this as phase 6), the Library (`2026-10-15`), sols as files (`2026-11-04` §9), the env vault (`2026-10-21`).

## 1. Intent

The owner's words (2026-12-02): "we have our claude or codex plugins, skills, context settings, apps used and env for those, we want our smart stuff shared to people on sage. Everything controlled by admin, for new people installing sage." And then: "whatever we build should have security, my device important details should not get leaked as an admin, there are 2 admins me and aakshar to this app."

Success: an admin picks skills, plugins, apps, context, variable names and sols in their own Sage and publishes them to the account. A new person installs Sage, joins with an invite, and is offered all of it in one step. Nothing of the admin's PC, and no secret, is in what was published.

## 2. Goals and non-goals

**Goals**

- One signed **kit** per account, kept in the account's source beside the member list.
- Only an Owner or an Admin can publish one. With two admins, either publishes alone, and the other sees what changed and who signed.
- A kit that cannot hold a secret or a detail of the PC it was made on (§5).
- A member's Sage installs the kit after one yes, follows later changes, and tells required items from offered ones.

**Non-goals (my call)**

- Syncing runs, memories, chats or the sols people make themselves.
- A value of any variable in the kit. Values come from the account's source (the vault) or from the member.
- A sign-in of an app. Each member connects with their own account.
- Plugins as files in the kit, for now. A plugin is a pinned commit of a repository, or a plugin of a marketplace, that the member's Sage fetches.
- A hosted Sage service. The kit travels as the member list does.

## 3. The kit

Stored as `DOTS_KIT` beside `DOTS_ROSTER`. Signed text, minisign, like the member list:

`{"v":1,"kit":"<kit JSON text>","signature":"<the whole .minisig text>"}`

```json
{
  "v": 1,
  "org_id": "acme-eng",
  "issued_at": "2026-12-02T09:00:00Z",
  "seq": 3,
  "skills":  [{ "name": "release-notes", "required": true,
                "files": { "SKILL.md": "…", "reference/tone.md": "…" } }],
  "plugins": [{ "name": "house-tools", "hooks": true,
                "from": { "kind": "repo", "source": "https://github.com/acme/house-tools",
                          "commit": "<40 hex digits>" } },
              { "name": "code-review",
                "from": { "kind": "marketplace", "plugin": "code-review",
                          "marketplace": "claude-plugins-official",
                          "version": "1.4.0" } }],
  "apps":    [{ "name": "github", "server": { "transport": "http",
                "url": "https://api.githubcopilot.com/mcp",
                "headers": { "Authorization": "Bearer ${GITHUB_TOKEN}" } } }],
  "context": [{ "name": "house-rules", "required": true, "text": "Ask before a deploy." }],
  "env":     [{ "name": "GITHUB_TOKEN", "note": "A token of your own GitHub account." }],
  "sols":    [{ "name": "reviewer", "sol": { …a sol file's `sol`… } }]
}
```

`required` (false when left out): a member's Sage keeps the item; one that is not required is offered and may be removed.

## 4. Rules every Sage checks (fails closed)

A kit that breaks one is refused whole, whoever signed it.

- Signed by the root key or a key in the policy's `admins`, over the exact text. `org_id` matches the join code. `seq` is greater than the last accepted kit's.
- No unknown field anywhere. There is no field a value of a variable could be put in.
- At most 256 KiB of kit text, 50 items of a kind, 24 files of 64 KiB in a skill.
- Names follow the Library's rules, are not names Windows keeps for devices, and no two of a kind are the same without case.
- **Skill**: has `SKILL.md`; each path stays inside the skill's folder (`/` between parts, no `.` or `..`, no drive, no backslash).
- **Plugin, from a repository**: `source` is an `https` address with no sign-in, `?` or `#`; `commit` is 40 hex digits, so what was signed cannot move.
- **Plugin, from a marketplace**: the plugin's name there, the marketplace's name, and maybe its `https` address and a version. It is not pinned as a commit is: what a version holds is the marketplace's to say. Its hooks still need the member's yes (§7).
- A plugin's own files and a folder of a PC have no place in a kit. Plugins kept only as folders on an admin's PC come later, as files that are checked like a skill's (owner's answer, 2026-12-02: "mix of these").
- **App, stdio**: `command` is a program's bare name (`npx`), never a path. No argument is a path of one PC (a drive, a share, `~`, a path from the root). There is no `cwd`. An `env` value is a `${NAME}` reference or one short plain word.
- **App, http**: `url` is `https` with no sign-in, `?` or `#`. Each header value is a `${NAME}` reference, with at most one word such as `Bearer` before it.
- **Variable**: a variable name and a one-line note.
- **Sol**: read as a sol file is: it starts switched off, in a folder of its own, with no variables, no right to make sols and without the person's own Claude settings, whatever the kit says.
- **Secrets**: no text of the kit reads as a secret: keys of Anthropic, OpenAI-style, GitHub, AWS, Slack and Google, private keys, age and signing keys, vault tokens, sign-in tokens, an address with a sign-in, or a password or key written with its value. The reason names the place and the kind, never the text.

## 5. What never leaves the admin's PC

Before a kit is signed, the admin's Sage looks through every text of it (`Kit::leaks`) for:

| Found | Publish |
|---|---|
| What reads as a secret (§4) | stopped |
| A home folder of any PC (`C:\Users\<name>`, `/Users/<name>`, `/home/<name>`), or this PC's own | stopped |
| This PC's install id | stopped |
| This PC's user name, its computer name, the admin's email, as whole words | the admin lets each through, or takes it out |

A name may be let through because it can mean something else (a GitHub account of the same name). Nothing else may. The publish screen shows the whole kit as it will be sent.

Nothing is gathered by itself: a kit holds only the items the admin picked. A Library item's folder, an MCP server's `cwd`, a sol's folder, its granted variables, run history, memories and chats have no place in the format.

## 6. Two admins

- Either admin publishes alone; no second signature is needed (my call: the owner asked for control by admins, not for a second pair of eyes on every change).
- Each Sage keeps who signed the kit it accepted. When a kit signed by another key arrives, an admin's Sage says "The kit was changed by <name>" with what was added, changed and removed.
- A publish starts from a `seq`. If the source holds a newer kit by then, the publish is refused and the admin starts again from the new one, as for the member list.
- A stolen admin PC can publish a kit. It cannot add an admin (accounts spec §6.1), cannot put a secret in a kit, and cannot make a plugin's hooks or a stdio app run on a member's PC without that member's yes (§7).

## 7. On a member's PC

- After joining, and on every refresh, the kit is fetched, checked and compared with the one accepted before.
- First time: "Acme gives you 6 skills, 2 plugins, 3 apps, 4 sols", with each item, and who signed. One yes installs the skills, the context, the apps and the sols.
- Code that would run on the member's PC asks once more, by name: a plugin's hooks, and a stdio app's command. Until the yes, the plugin is installed with hooks off and the app is listed but not started.
- Items of the kit are marked as the account's in the Library. A required one cannot be removed or edited; an offered one can be removed and is not put back.
- A sol of the kit is made once. Later kits do not change a sol the member has (my call: the member may have edited it); the member is told a newer one is there.
- A person removed from the account keeps what was installed, switched off for the account's sols, as the rest of the account is.

## 8. Threat model

Protected against: a member or anyone else changing the kit (signature); an old kit put back (rollback check); a secret or a path of the admin's PC going out by mistake (§4, §5); a kit pointing a plugin at code that changes later (pinned commit); a kit starting a program or a hook on a member's PC unasked (§7); a kit raising a sol's rights (§4, sol).

Not protected against: an admin who writes harmful instructions into a skill, a context or a sol on purpose (the member sees who signed and reads what is offered); a person patching their own Sage; what a plugin's own code does once the member allowed its hooks.

## 9. Build phases

1. **The kit** (this part): the format, `parse_kit`, `verify_kit`, the rollback check, `Kit::leaks` and its tests.
2. **Sources and publishing**: `DOTS_KIT` read by OpenBao, Infisical and SOPS, `publish_kit`; then the kit file of §12 and the two kinds of plugin.
3. **Making a kit in Sage**: picking Library items, context and sols, the leak screen, sign and publish; permission `ManageKit` for Owner and Admin.
4. **Installing on a member's PC**: the offer after joining, required and offered items, the second yes for hooks and stdio apps, items marked as the account's.
5. **Changes**: what changed and who signed, updates on refresh, the admin guide.

## 12. A kit as a file, for an account with no source

The owner's answer on 2026-12-02 to "which service holds your account's shared secrets": "Not set up yet". A kit must reach people who have no OpenBao, Infisical or SOPS file.

`<org id>.sage-kit.json`:

`{"sage_kit":1,"signer":{"key":"<Sage ID>","name":"Asha Rao"},"signed":"<the signed kit of §3>"}`

- An admin saves it from Sage and gives it to people any way they like: a shared drive, a chat, a repository.
- The file proves only that `signer.key` signed the kit inside. The first time, the member's Sage shows the key's fingerprint and the name the signer gives, and asks whether this is their admin; the admin reads the fingerprint to them from their own Sage (Settings, Profile). The name proves nothing and is shown as "calls themselves".
- The keys a person said yes to are kept for that org id. A later kit for it must be signed by one of them, and must not be older (`seq`). Another admin's key is said yes to in the same way, once: with two admins, each member trusts two fingerprints.
- Every rule of §4 holds for a kit from a file. Without an account, `required` has nothing behind it but the member's own Sage, as roles do (accounts spec §11).
- When the account later gets a source, the same signed kit is published there (§3) and the admins are the policy's.

## 13. Making a kit (phase 3, core)

`Runtime::kit_draft(picks)` and `Runtime::kit_save(picks, path)`.

- Picks name things, they hold none: Library items by name, sols by id, context and variable notes as the admin typed them, and the leaks the admin let through.
- A skill gives the text files of its folder under its Library name: at most 24 files of 64 KiB, six folders deep, no link followed, `.git` left out. The folder's own path is never read into the kit.
- An app gives its command, arguments, `${NAME}` references and headers. Its working folder is left out and the draft says so. An app that comes with a plugin is shared with the plugin.
- A plugin picked from the installed Claude Code plugins is named by its marketplace; any other needs the repository and commit the admin gives. A plugin that is only a folder on the PC is refused with that reason.
- A sol goes as a sol file does: no folder, no variables, switched off.
- The draft lists every leak of §5 with whether it blocks. `kit_save` makes the draft again from the picks, so what a screen showed is never what gets signed, and refuses while a problem or an unanswered leak is left. The reason quotes nothing of the kit.
- The saved file carries the admin's Sage ID and profile name, and the draft says so. It is read back as a member's Sage reads it before it is written.
- For an account this PC joined, the role must have `ManageKit` (Owner, Admin). For an org id with no account behind it, anyone may make a file: who signed it is what a member trusts (§12).
- `seq` is one more than the last kit this PC saved for the org id. Two admins who each save a kit must tell each other the number; the install part refuses an older one (known gap until kits live in a source).

## 14. Opening a kit file on a member's PC (phase 4, core)

`Runtime::kit_open(path)` and `Runtime::kit_install(path, answer)`, into Personal.

- `kit_open` shows and installs nothing: the kit, the signer's fingerprint and the name they give, whether this person trusts that signer for the org id, the other signers they trust for it, how the kit stands to the installed one (new, same, newer, older), and the code it would run.
- `kit_install` is refused unless the answer names the hash and the signer of the file as it is now (what was looked at is what is installed), the signer is trusted or the person says so now, and the kit is not older than the installed one. A kit that is refused leaves no trusted signer behind.
- A skill and a context are written as text files into folders of Sage's own, through a hidden folder renamed into place; every path is checked again where it is written. A context becomes a Library collection every sol uses.
- A stdio app is added only when the answer allows `app:<name>`. An http app is added as it is; its variables are the member's own.
- Sage fetches no plugin. A marketplace plugin that Claude Code has installed on this PC is added with its hooks off unless the answer allows `plugin:<name>`; otherwise the report says to install it there. A plugin from a repository waits: fetching one commit of a repository is not built yet.
- A sol is made once, switched off, in a folder of its own.
- Nothing of the person's own is overwritten: an item whose name they use is left out and reported. What a kit put here is kept by id, so a later kit replaces only that.
- The report lists what is installed, what waits and why, what was left out and why, and the variables this PC has no value for.
- Known gaps: an item a later kit no longer has stays; `required` is not enforced yet.

## 10. Testing

Phase 1, `tests/accounts_kit_test.rs`: a valid kit; who may sign; a changed text; another org; rollback; every rule of §4 with the paths, addresses and headers that must be refused; each kind of secret, in a skill, a context, a sol and a note, with the reason never quoting it; plain words about secrets that are not secrets; each device detail of §5, with stand-ins (`C:\Users\<you>`) and addresses (`api.github.com/users/x`) that are none.

## 11. Known gaps

- The secret check reads patterns. A secret of a shape it does not know is not found; the format's rules (§4) are what keep values out of apps and variables, and the publish screen shows the whole kit.
- A source's largest value is confirmed per service in phase 2; the 256 KiB limit may come down.

## 15. After the security review (2026-12-02)

A review of §3 to §14 as built found nine gaps. Each is closed as follows.

1. **A joined account's admin list decides.** A kit file whose org id is an account this PC
   joined opens only when the account's Owner or one of the Admins in its policy signed it.
   A member's yes to a fingerprint cannot make someone else an admin. For an org id with no
   account behind it the fingerprint is still all there is.
2. **A sol with more than a new sol's rights waits for a yes by name.** A kit's sol whose
   permissions are `trusted` or `custom`, or that runs on a local endpoint, is listed with
   the code to allow (`sol:<name>`) and is not made until it is allowed.
3. **A stdio app's variables are shown and limited.** The question a member is asked gives
   the variables the program is started with. A kit sets no variable that changes what a
   program loads, where it looks for programs, or where its traffic goes (`PATH`,
   `NODE_OPTIONS`, `PYTHON*`, `LD_*`, `DYLD_*`, the proxy and certificate variables, and the
   like).
4. **Lines a member reads are plain and short.** An argument, a variable's note and a
   signer's name hold no control, zero-width or direction character. An app has at most 24
   arguments of 1000 characters together.
5. **Device names with an ending.** `NUL.txt` and `com1.tar.gz` are refused as `NUL` is, in a
   kit's rules and again where files are written.
6. **The leak scan reads more shapes.** A home folder is found when written as `file://`,
   percent-encoded, or as a WSL share. Two kinds are new and need the admin's yes each: a
   folder of one PC that is no home folder (a drive path, a share, a mounted volume), and a
   machine of one network (a private IPv4 address, a `.local`, `.lan`, `.internal`, `.corp`
   or `.home.arpa` name). A hidden file or folder of a skill (`.env`, `.claude`) never goes
   into a kit.
7. **Every variable an app reads is listed.** A `${NAME}` in an app's variables or headers
   must be in the kit's `env`. An address holds no `${NAME}`.
8. **The install is always asked about natively.** Even a kit of a signer trusted before,
   with no code, is installed only after a yes in a native dialog, which also says that the
   kit's rules are given to every sol on this PC.

Not closed: a signer a member trusted can sign a kit with a very high `seq`, after which no
lower kit for that org id installs on that PC. Undoing it needs a "forget this team" action,
which is not built.
