# How `zanmarchy apply` decides what goes where

`zanmarchy apply` installs this repository onto a PC as real files. This page
defines the manifest it reads, who owns each file, what it must never touch, and
[how it writes](#apply), and how [`verify` and `rollback`](#verify-and-rollback) check and undo it.
Omarchy facts were read from 4.6.1.

## Manifest

One file per module in `config/apply.d/`, so modules can be built in parallel. A
module's file name uses only `a-z`, `0-9` and `-` (`hypr`, `omarchy`, `private`).
Any other name, such as [`example.sample`](../config/apply.d/example.sample), is not
read as a manifest.

One entry per line, six fields separated by `|`. Spaces around a field are dropped,
spaces inside it are kept. Blank lines and lines starting with `#` are ignored.

| Field | Value |
|---|---|
| class | `own`, `seed` or `never` (below) |
| source | Path from the repository root. Must be a real file tracked by git, not a link, so an ignored private file is never installed. This is checked on disk too: no part of the path in the checkout may be a link, and the file must match what git tracks (`git diff` shows nothing for it). A trailing `/` means every tracked file below it. A source that matches no file is an error |
| destination | Starts with `~/`, without `..`, `.` or an empty part (`//`), so each path has one spelling and the never-manage and private-folder checks can compare it. For `own` and `seed` it ends in `/` exactly when the source does. For `never`, a trailing `/` covers everything below that folder; without it, that one file |
| mode | Exactly four octal digits starting with `0`, such as `0644`; `644` is an error. For a folder it applies to every file in it; a file that differs gets its own entry as well |
| method | `copy`; `render`: replace each `@@name@@` with the value of `name` in `~/.config/zanmarchy/values` (`name=value` lines, never run as code). A missing value skips that file and says so; the rest continues; or `package`: a file that was built on this PC ([below](#rook-the-built-program)) |
| profiles | `all`, or a comma-separated list of `laptop`, `desktop`, `headless` |

A `never` entry has `-` as source, mode and method.

A malformed line, or any error named here, stops the run before anything is written.

**Overlaps.** These rules hold across all modules, for the entries of one profile:

- An `own` or `seed` entry that would write to a `never` path is an error, folders included.
- An entry for a file beats an entry for a folder that contains it. So
  `plugins/x/` at `0644` and `plugins/x/run.sh` at `0755` work together. Between two
  folders, the deeper one wins.
- For the same destination, an `own` or `seed` entry that names a profile beats one
  for `all`. Any other two entries for the same destination are an error.
- A `never` entry is never beaten. `never … all` with `own … laptop` on one path is an
  error. `never … laptop` with `own … desktop` is allowed, because no profile has both.

**Submodules.** `agents/zans-skills` is a submodule, and git lists only its link by
default. A folder source inside one is listed with `git ls-files --recurse-submodules`.
If the submodule isn't checked out at the commit this repository records, that is an
error, never an empty folder.

**Links.** Apply never writes through a link. It checks every part of the path below
`~`, the file itself included. If any part is a link, even one that leads nowhere, apply
skips that file, says so and carries on. A dangling link is not "missing" to `seed`. On a
PC that still runs from the dotfiles, `~/.config/hypr` leads into that checkout, so
only an explicit [link replacement](#links-into-dotfiles) can change it.

## The `zanmarchy` command

`bin/zanmarchy` is bash, with shared functions in `lib/zanmarchy/common.sh`. It runs as
the user and refuses to run as root, so it never uses sudo.

| Subcommand | Does |
|---|---|
| `install [--dry-run] [--profile laptop or desktop]` | [First install](home.md) on Omarchy. Uses the plan and apply engine and refuses legacy dotfiles setups. |
| `doctor` | Reports and changes nothing: the checkout it found, the Omarchy version (from `omarchy-version`), the never-manage list, every manifest checked against the rules above, and [whether each coding agent has the global rules](#the-global-rules-check-agents-global). No manifests yet is not an error. A missing Omarchy version is a warning |
| `plan [--profile P]` | Shows what `apply` would do on this PC, file by file, and changes nothing. The profile is the detected one (see `profile`) unless `--profile` gives `laptop`, `desktop` or `headless`. [Below](#plan) |
| `apply [--profile P] [--replace-links]` | Does what `plan` with the same options shows: backs up, then writes each file whole. [Below](#apply) |
| `verify` | Names each file apply wrote that is now missing, changed or not a real file, and Omarchy layout commands that changed. Changes nothing. [Below](#verify-and-rollback) |
| `rollback` | Undoes the newest run that isn't undone, and keeps every file edited since. [Below](#verify-and-rollback) |
| `plan --only NAME`, `apply --only NAME` | The same for one built program's files and nothing else, such as `--only rook`. [Below](#only-one-program---only) |
| `help` | This list. `--help` after any subcommand shows it too. With `--json`, `data` holds `commands` and the `usage` text. Any other subcommand prints the list on stderr and exits 2 |

Exit codes: `0` ok, `1` something failed, `2` usage.

### The `--json` envelope

With `--json`, a subcommand prints exactly one JSON object on stdout, and nothing else
there. Every subcommand uses this envelope; a later Rust rewrite must keep it.

```json
{
  "schema_version": 1,
  "command": "doctor",
  "ok": true,
  "data": {},
  "errors": [{ "id": "manifest", "message": "config/apply.d/hypr:3: bad mode '644': ..." }]
}
```

- `schema_version` is an integer. Adding a field keeps it. Removing or renaming a field,
  or changing what one means, raises it. Readers ignore fields they don't know.
- `command` is the subcommand, or `""` when none was given.
- `ok` is `false` exactly when the exit code is not `0`, and then `errors` says why.
- `data` belongs to the subcommand, and is `null` when it never ran (a usage error, or
  root). Each subcommand documents its own.
- `errors` is a list of `id` and `message`, empty when `ok` is `true`.

`doctor`'s `data`: `repository` (a path, or `null`), `omarchy_version` (or `null`),
`manifests` and `entries` (counts), and `checks`, a list of `id`, `status` (`ok`,
`warn` or `fail`) and `message`. Each `fail` is also in `errors`.

### First install

`install --dry-run` uses the planner. `install` records new home directories
in the same backup as the file changes. An intentional empty directory gets
a `dir` step with mode `dir` so successful cleanup keeps it. Rollback removes
it only while empty. Existing directories retain their permissions.
Both JSON responses use command `install` and add `dry_run` and `directories`
(the missing folders in parent-first order) to the corresponding plan or
apply data. File counts exclude those folders.

The `dotfiles` doctor check resolves the known links left by the legacy
installer. It warns when they lead into dotfiles, including dangling paths.
It does not inspect target contents or search the whole home directory.

### The global rules check (`agents-global`)

The manifest `config/apply.d/agents` renders `agents/AGENTS.md` to four real files, on
every profile: `~/.config/agents/AGENTS.md`, `~/.claude/CLAUDE.md` (Claude Code),
`~/.codex/AGENTS.md` (Codex) and `~/.qwen/QWEN.md` (Qwen Code). `doctor` prints a line
for the first and for the file each agent reads. It compares hashes with what the journal
says apply wrote to the first, and never prints a file.

- **Which file:** `$CLAUDE_CONFIG_DIR/CLAUDE.md` and `$CODEX_HOME/AGENTS.md` when those
  are set in the shell that runs `doctor`, and a Codex `AGENTS.override.md` beside it.
- **Qwen Code:** only `QWEN.md` is checked. Another name can be set in
  `~/.qwen/settings.json`, which is on the never-manage list, so it is not read, and the
  line says that a custom file name is not checked.
- **`ok`:** a real file with that content.
- **`warn`:** it still leads into `~/dotfiles`; the agent's command is not on the `PATH`;
  apply has not installed any of the four and it is missing; or apply never wrote the
  first one, so there is nothing to compare with.
- **`fail`:** it is missing after an apply, differs, is another link or one that leads
  nowhere, or can't be read; or the journal can't be understood.

**Unchecked: whether a fresh Omarchy ships one of the four files** in `/etc/skel` or
`/usr/share/omarchy/config`. If it does, every `zanmarchy` command that reads the
manifests stops with a manifest error, so check that before first use.

**Switching over from links.** [`--replace-links`](#links-into-dotfiles) makes an agent's
link into `~/dotfiles` a real file only when the text behind it is the same as
`agents/AGENTS.md` renders to. While they differ, the link stays and the check warns.

The files are [private](#private-content-outside-the-private-folder), as every rendered
file is: no backup is kept, so `rollback` removes one that apply created and keeps one
that apply updated. Compare the rendered rules with local ones before switching a PC over.

### `plan`

`plan` reads; it writes nothing, not even a temporary file or the state folder. The
decisions are in `lib/zanmarchy/engine.sh`, which `apply` uses too, so what `plan.sh`
shows and what `apply.sh` does come from the same code. A source's content is read from
git's own copy, never from the disk, so a file swapped for a link can't be followed.
Without `--profile`, the profile is detected as `zanmarchy profile` does, and the output
says so; a bad `~/.config/zanmarchy/profile` stops it with an error. Any manifest error,
including a destination on the never-manage list or in `~/.config/zanmarchy/` (below),
stops it before a file in HOME is read.

Detecting the profile in `plan` and `apply` never asks the running Hyprland, so a frozen one
can't make them wait. Only `zanmarchy profile` asks it, because it also shows whether there is a
touchpad: Omarchy's `omarchy-hw-touchpad` reads the devices with `hyprctl devices -j`. That
answer never decides the profile; the battery tells a laptop from a desktop.

**The private folder.** No entry may install into `~/.config/zanmarchy/`, so the
values file and `override/` can never be compared or shown. JSON reports
`create_private_directory` separately from file counts. `private_notes` lists
configuration hints without including values.

For each file, after the overlap rules pick its entry and a machine override in
`~/.config/zanmarchy/override/<path below ~>` replaces the source, there is one outcome:

| Outcome | When |
|---|---|
| `create` | Nothing is there |
| `update` | An `own` file that is still what apply last wrote, by the journal's hash, and differs in content or mode |
| `unchanged` | An `own` file with the same content and mode. If apply didn't write it, apply adopts it |
| `leave` (left alone) | Seeded once and already present; a `never` entry; edited by the user (since apply wrote it, or never written by apply and different); a link on the way; something that is not a file in its place, or not a folder where one above it belongs (the reason names it); a missing `render` value |

Each `create` and `update` shows a unified diff, and so does an `own` file the user
edited, so the owner sees what they would give up. A mode change is a `mode 0644 ->
0755` line. A `render` result or a machine override is marked private and never
diffed, and so is a file the journal marks private, even after its entry changes from
`render` to `copy`. A `render` source with a NUL byte is not rendered; the file is left
alone. A destination plan can't read is left alone, without a diff. Diffs go to the
terminal only; nothing is logged.

**Overrides.** A machine override that is a link, sits below one, or is not a plain
readable file is never read. The file is left alone, with a reason naming the override,
and the repository's copy is not used in its place.

**Links.** A destination that is, or sits below, a link is `leave` with the reason
naming the link, such as `~/.config/hypr is a link; apply never writes through one`.
`plan` never looks behind it, except with `--replace-links` at a link that `apply` would
[replace with a real copy](#links-into-dotfiles).

**The journal.** `plan` reads `${XDG_STATE_HOME:-~/.local/state}/zanmarchy/journal`.
It has a hash for each file apply wrote, a note for each seed it wrote or found there, and a
line for each run with the Omarchy version;
`zm_load_journal` in `lib/zanmarchy/engine.sh` describes the format. Only `apply` and its undo
script write it. A journal plan can't read or doesn't understand stops the run with an error.

**`~/.config/hypr/zanmarchy/`** is one entry in the list, not one per file: the folder is
[swapped whole or left alone whole](#the-hyprland-folder). Its `source`, `mode` and `method`
are `null`. Its diff has every file that differs, unless one of them is private.

**The marked line** is reported on its own, as `create` or `remove` (with its diff),
`unchanged` or `leave` with the reason, following the rules [below](#who-owns-a-file).

`plan --json`'s `data`: `profile`; `profile_source`, `given` or `detected`; `only`, the name
`--only` got, or `null` (with it, `line` and `editor_line` are `null` too); `files`, each with `destination`, `class`, `source`
(`null` for `never`), `mode`, `method`, `outcome`, `reason`, `private` and `diff` (a
string, or `null`); `line` and `editor_line`, the same shape with class `line`, for
`hyprland.lua` and `~/.bashrc`; `links`, the links `--replace-links` would replace; and
`summary`, the counts `create`, `update`, `unchanged` and `leave` for `files`. The diff for
`~/.bashrc` shows only the new line, because people keep tokens in that file.

### Selecting a single module with `--only`

`plan --only skills` and `apply --only skills` select [shared agent skills](../agents/README.md#shared-skills)
from the pinned submodule. The manifest contains comments only. At runtime
the planner expands the tracked files into seed entries. The preview lists
files without repeating their contents for each agent. JSON diff fields
are null for this module. Ordinary apply
does not include them. The following rules describe packaged programs.

`plan --only rook` and `apply --only rook` look at and install the files of the
manifest `config/apply.d/rook`, and nothing else of Zanmarchy. There is no second
installer: the same code decides and writes, with the same checks, backups, journal
and undo. All manifests are still read and checked, so an error in any of them stops
the run.

- **The name** is a manifest's. A program whose entries are all `package` ones can
  be installed alone: the Hyprland folder and the marked lines need all of
  Zanmarchy's files. A name that is missing, unknown or has other than small letters,
  digits and hyphens is refused, as is `--replace-links`.
- **It fails**, with the reason and exit 1, when nothing usable is packaged, or the
  profile gets nothing (`headless`).
- **Not done:** no other file, no folder, no marked lines, no links, no `repo` pointer
  for the installed command, no note about the security audit.
- **Written outside the program's own files:** `${XDG_STATE_HOME:-~/.local/state}/zanmarchy/`
  (the `lock`, the `journal` and `backups/<run>/`), the folders above the files that
  are missing, such as `~/.local/bin`, and for the moment of the run a temporary file
  beside each file. A run that fails for want of a package still makes the state
  folder and its lock.
- **With a full apply**, in either order, a file of the program is one and the same:
  the journal is shared, so nothing is installed twice or taken for edited.
- **After a run that was cut short**, a full `apply` finishes either kind. `--only`
  finishes only its own kind; otherwise it stops and says what will.

### `apply`

Run `plan` first, with the same options. `apply` decides again from what is there now, so
an edit made since `plan` is seen, and kept.

**It refuses to run**, and changes no file it manages, when:

- it runs as root, or HOME isn't the plain folder the user database gives this user;
- the state folder isn't below HOME, is behind a link or is on the never-manage list;
- another apply is running;
- the never-manage list, a manifest, the profile or the journal has an error;
- an undo was cut short (below);
- the marked line loads something that is missing, and neither can be mended
  ([the table](#the-hyprland-folder));
- a file it is about to change was changed while it ran.

**The order.** Each step is on the disk before the next one starts:

1. A run that was cut short is closed: what landed is journaled, what waits is removed.
2. Every file that will change is copied to a new folder in
   `${XDG_STATE_HOME:-~/.local/state}/zanmarchy/backups/` (mode 0700), and each copy's hash
   is checked, and so is the syntax of the undo script. Until now, nothing outside the state folder has changed.
3. Each new file is written whole beside the one it replaces, as `.<name>.zanmarchy-<kind>`,
   and checked. A full disk stops the run here at the latest, with nothing changed.
4. Every file is compared once more with what was decided. If one differs, the run stops.
5. Each file is put in place by one rename: links first, then new files, then changed
   ones, then the marked lines. `~/.config/hypr/zanmarchy/` counts as one file here. The old
   file's hash is checked again just before. An error stops the run there, and the message
   says how many changes were made.
6. The journal is replaced by one with the new hashes.

So a kill, a power cut or an error leaves each file old or new, never missing or half
written, and the next `apply` finishes the work. After one, run `apply` from the checkout:
`<checkout>/bin/zanmarchy apply`, with the same options. The path of the checkout is in
`~/.local/state/zanmarchy/repo`. The installed command may then be
[part old and part new](#limits).

**What it installs today.** Every profile gets the CLI, library, shell editor,
Git and mise seeds, [agent rules](#the-global-rules-check-agents-global) when
values are available, and [inactive session helpers](../agents/README.md).
The skills step is optional. Service activation stays separate.

Laptops and desktops also get terminal settings, Omarchy shell and theme
seeds, the two custom hooks, default apps, [launchers](../apps/README.md#launchers),
maintenance tools and user units, and [Rook](#rook-the-built-program) if packaged.
The shared Hyprland module stays inactive if Omarchy’s main loader is missing.
A missing monitors.lua is seeded once. The owner controls later changes.

**Two shell files also run at login or in a new shell**

- `~/.config/uwsm/env.d/50-zanmarchy-editor`: uwsm reads it when the desktop starts. It skips
  a file with a syntax error, but one that exits or hangs would stop the login.
- `~/.config/bash/zanmarchy/editor.bash`: the marked line in `~/.bashrc` loads it. An `exit` or
  a hang in it would stop every interactive shell, a text console's too.

Today's files do neither. Both are replaced whole, so they are never half written. But apply
checks the syntax of Lua files only, and login-guard puts back neither of the two. A graphical
login can read `~/.bashrc` too. There only Omarchy's line that returns when the shell isn't
interactive, above the marked line, keeps `editor.bash` from running.

If the desktop doesn't start, [undo the run from a text console](#undo-by-hand), or move the bad
file away there:

```bash
mv ~/.config/uwsm/env.d/50-zanmarchy-editor ~/50-zanmarchy-editor.bad
mv ~/.config/bash/zanmarchy/editor.bash ~/editor.bash.bad
```

Without `editor.bash` the marked line does nothing, and uwsm reads only the files that are
there. If the shell on the text console doesn't start either, do the same from another account
that may change your files, or from a live system, with your home folder's full path for `~`.

#### Modes

**Apply never makes a file that exists more open.** It adds no read or write permission for
the group or for others that the file doesn't have now, whether the owner took it away with
`chmod` or a newer version of Zanmarchy asks for more. A file that only its owner may use gets
nothing for them, execute included. The owner's own permissions follow the manifest. So a file
made private with `chmod 600` stays private when apply replaces its content, and apply says
which mode it kept, also in `next_steps`. The run's record holds that mode, so `verify` and
`rollback` expect it.
A new file gets the manifest's mode. If a file is made stricter while apply runs, apply stops.
`rollback` still keeps and names any file whose mode was changed.

`verify` names a file `kept stricter` when the run that last wrote it held a permission back,
or when you made it stricter since. It doesn't name one for which a newer version only asks
for a more open mode, with the same content. **Your own `chmod` in the Hyprland folder is
different, on purpose:** the folder is one unit, so it counts as an edit. `verify` says
`changed` and exits 1, and apply leaves the whole folder alone.

**What it doesn't do.** It reloads and restarts nothing; Hyprland itself reloads when it
sees `hyprland.lua` change. It never uses sudo; it prints the command for
[the security audit](#the-security-installer) when the installed copy is missing or older.

A second `apply` with nothing to do writes nothing: no backup, no journal line.

`apply --json`'s `data` is `plan`'s, decided before writing, and: `changed`;
`omarchy_version`; `backup`, the run's folder; `undo`, the command that undoes it (these
three `null` when nothing changed); and `next_steps`, a list of texts for the owner, which
says so when the Hyprland folder was not updated. When apply stops after some changes, `ok`
is `false`, and `data` has what was planned.

#### Limits

These cases have no fully safe outcome:

- **Another file than `init.lua` is missing** from the Hyprland folder, and a line loads it:
  apply stops, so a login keeps showing the Lua error until someone acts.
- **Starting over with that folder** (the printed command): between the move and the end of
  `apply`, the line leads nowhere, and a login shows a Lua error.
- **An edit in the last milliseconds** before a file's rename is lost. In the Hyprland folder
  it is found after the swap and goes back, or is kept under a name apply tells you.
- **A file of yours that appears under apply's own waiting name**,
  `.<name>.zanmarchy-<kind>`, right after apply looked there is not overwritten, but it is
  removed when apply cleans up.
- **A change of only a file's mode**, such as `chmod -x`, doesn't stop `apply`, which can
  put a mode back only as far as [modes](#modes) allow. `rollback` and the undo script count
  it as an edit, so does `verify` unless apply would keep it, and so does apply in the
  Hyprland folder.
- **A cut while apply replaces its own command** can leave library files of two versions in
  `~/.local/lib/zanmarchy/`, and the installed command would load both. Run `apply` from the
  checkout then. A check that they are one version has to come before the second release.
- **After an undo that kept the folder**, or a cut and then an edit, the journal is older
  than the folder. Apply then leaves the folder alone until you start over. If the folder was
  edited too, apply can stop over a file that a newer version dropped. That one needn't be put
  back; start over instead.
- **A file is missing and the backups were deleted too:** apply can't know what was there. It
  names what differs from Zanmarchy's and leaves the folder alone, but doesn't stop.
- **The file system can't swap two folders in one step:** the Hyprland folder stays old, and
  what the run had already put in place stays too.
- **A line that loads the folder only counts if it names `hypr.zanmarchy`.** Apply and undo
  can't see one in another file, or one that builds the name.
- **A power cut** is only imitated in the tests, by killing apply. That the disk keeps the
  order relies on `sync`.
- **`verify` reads Omarchy's [layout commands](#omarchys-layout-commands), it doesn't run them.** A
  `tds`, `hds`, `tdl` or `hdl` that you define yourself, in `~/.bashrc` or elsewhere, isn't
  seen. A function Omarchy writes another way than `name() {` is reported as `missing`.
- **After apply takes the marked line out** of `hyprland.lua`, the journal keeps the older
  hash, so `verify` calls the file changed.
- **`rollback` can't see every lost line.** The record has no checksum. A line without a
  backup or a journal line, at the end of the record of a run that was cut short, can be
  lost unnoticed.

#### Links into `~/dotfiles`

PCs set up by the old installer use links into `~/dotfiles`: whole folders such as
`~/.config/hypr`, and single files such as `~/.local/bin/close-app`. Without an option,
whatever is a link or behind one is left alone, and apply says so.

**Before switching a linked `~/.config/hypr`**, the owner
must [upgrade and verify Login Guard](login.md#laptop-pilot) on the approved pilot
laptop. Apply never checks or changes the installed guard. Keep it running and
leave `~/dotfiles` in place. Follow the [pilot checks](laptop-pilot.md) before
and after the exchange. A successful preview cannot confirm a working login.

With `--replace-links`, an eligible link becomes a real copy of its target. The
usual rules decide each file in it. From then on, edits in `~/dotfiles` no longer reach it.

- Only a link that a file is about to be written or adopted behind is replaced.
- A linked desktop stays linked if the shared module would be private or the
  marked loader cannot be activated. A missing shortcut helper or conflicting
  binding can prevent the switch.
- If `~/.config` itself is linked and contains a desktop, it stays linked.
  Login Guard refuses to install its service files through a linked parent.
  A linked `~/.config` containing private `zanmarchy` settings also stays linked.
- The copy is made beside the link and compared with the original. Then the two trade
  places in one step, so there is no moment without a working `~/.config/hypr`.
- `~/dotfiles` is only read. It is never moved, changed or deleted.
- The link stays, and the reason is shown, when it leads nowhere or outside `~/dotfiles`,
  or when the folder holds anything on the never-manage list, a relative link out of the
  folder, or anything but files, folders and links.
- A link inside a linked folder is copied as the link it is, and nothing is written behind it.

### `verify` and `rollback`

**`verify`** compares each file in the journal with its recorded hash, and writes nothing. It
prints each that differs, as `missing`, `changed`, `not-a-file` (a link, or something else, is
in its place or above it), `unreadable`, `mode` (the content is the same, the mode is not the
one apply gave it) or `no-mode` (no record holds a mode, so a `chmod` can't be ruled out), and
each run of apply or of an undo that was cut short. A stricter mode that apply [kept or would
keep](#modes) is named `kept stricter` (`kept-stricter` in JSON) and is not a difference. A
[seed](#who-owns-a-file) is yours: one you edited or removed is named `yours` and is no
difference either. It exits 0 only when nothing differs. With no journal it fails, because nothing can be
told then. `verify --json`'s `data` is `files`, each with `destination` and `status`
(`unchanged`, `yours` or one of the above), `unfinished`, the runs' names, and `layouts`
(below), each with `command` and `status`.

##### Omarchy's layout commands

[`editor.bash`](../apps/README.md#editor) swaps the editor that Omarchy's `tds`, `hds`, `tdl`
and `hdl` type into a tmux or herdr pane. It can only do that while they type the text it
looks for, so an Omarchy update can quietly bring the old editor back. Where apply wrote
`editor.bash`, `verify` takes that list from the installed file and reads Omarchy's functions
in `$OMARCHY_PATH/default/bash/fns/` (`/usr/share/omarchy` if unset). It starts nothing.

| Status | Meaning | Exit |
|---|---|---|
| `matches` (JSON only) | Omarchy's function still passes that text to tmux or herdr | 0 |
| `drifted` | It no longer does | 1 |
| `missing` | There is no such function to read | 1 |
| `unreadable` | Omarchy's functions can't be read | 1 |
| `not checked` (`not-checked`) | tmux (for `tds`, `tdl`) or herdr (for `hds`, `hdl`) is not installed | 0 |

If `editor.bash` can't be read or has no such list, `verify` says `not checked` once and
`layouts` is `null`. A missing or edited `editor.bash` is also named with the files.

**`rollback`** undoes the newest run that isn't undone, by running that run's
[`restore.sh`](#undo-by-hand), and then notes it in the journal as a `# rollback <run>` line.
A file edited since, or with a new mode, is named and kept, the rest goes back, and it exits 1.
Cut short, it is finished by running it again. Once it has printed `Undone`, also with files
kept, running it again undoes the apply *before*. It never stops, disables or changes
login-guard.

A seed goes only if the run wrote it and it is still exactly that; one that was already there
stays. A seed you had removed stays removed: the undo notes it in the journal as a
`# removed <file>` line, so the next `apply` doesn't write it.

When a link into `~/dotfiles` comes back, the real folder is kept beside it as
`<name>.zanmarchy-<run>`. Edits and new modes made in that folder are in it, not behind the link.

A run made by a version that didn't compare modes has an older `restore.sh`. `rollback`
refuses such a run while a file it wrote has another mode.

Before anything is written it checks the run, and refuses, changing nothing, when:

- the record, `restore.sh`, `swap.sh`, a backup, a folder listing or `journal.before` is
  missing, damaged, half written or a link;
- the record names a path that isn't plainly below HOME, or one on the never-manage list;
- the record and the journal don't agree, or the record of a newer run is gone;
- the never-manage list can't be read (it needs the checkout), or apply is running.

It never takes an older run in place of a damaged one. `rollback --json`'s `data` is `run`,
`finished`, `restored`, `removed`, `kept` (each a list of the script's lines) and `output`,
all it printed.

#### Undo by hand

Every backup folder holds a script, `restore.sh`, that undoes its run, and `apply` prints the
command. It needs neither the checkout nor a desktop, so use it when `zanmarchy rollback`
can't run. It checks less than `rollback` does. When the desktop doesn't start:

1. Press Ctrl+Alt+F3 for a text console, and log in with your name and password.
2. List the runs, oldest first. The names are UTC times; `-2` is a second run in the same second.

   ```bash
   ls ~/.local/state/zanmarchy/backups
   ```

3. Undo the newest one, the last in the list. Skip names that end in `.partial`: those runs
   changed nothing.

   ```bash
   bash ~/.local/state/zanmarchy/backups/<run>/restore.sh
   ```

4. Read what it says:
   - `Undone: run ...`: everything is as it was before that run.
   - `kept <file>: ...` and exit 1: the rest is undone, and that file stays as it is, mostly
     because you edited it since. Running the script again changes nothing.
   - `restore: ... run it again` and exit 1: it is not finished. Do what it says, then run it again.
   - `restore: ... Nothing was changed`: do what it says first.
   - `Run ... is already undone`: take the next older run, from step 3. Do the same if the
     desktop still doesn't start after steps 5 to 7.
5. Only if it kept `hyprland.lua` and the desktop still doesn't start, put the old one back.
   The script prints this command with the run filled in, also when you run it again:

   ```bash
   bash ~/.local/state/zanmarchy/backups/<run>/restore.sh --put-back-hyprland
   ```

   It keeps yours beside it, says under which name, and can be run again. It refuses, and
   changes nothing, when the file or a folder above it is a link, when that run didn't change
   `hyprland.lua`, and when it took the marked line out: the old file loads what is missing.
   If the old file turns out worse, go back: `mv -T <the name it printed> ~/.config/hypr/hyprland.lua`.

6. Run `login-guard status`, and mend what it reports.
7. Type `exit`, and go back to the login screen with Ctrl+Alt+F1 (on some PCs F2).

The script puts the old files back, also where one is missing now, removes the files apply
created, and names and keeps each one edited since. A replaced link comes back only if it
still leads somewhere, and the real folder is kept beside it as `<name>.zanmarchy-<run>`.

Each file goes back by one rename, and `~/.config/hypr/zanmarchy/` whole, by one swap
([when](#the-hyprland-folder)). So an undo that is cut short leaves a login that works. Run
it again to finish it; `apply` refuses to run until then. The journal goes back too, so
later runs leave a file that was kept alone, unless it is the same as Zanmarchy's.

Beside the script are `files/`, the old files by their path below `~`, and the run's record;
the top of `lib/zanmarchy/apply.sh` describes its format. Old backups are not deleted yet (#31).

No backup is kept of [private content](#private-content-outside-the-private-folder). A
backup of `~/.bashrc` holds whatever is in it, which is one reason the folder is 0700.

### Where the command and the checkout are

- **On the PATH.** Apply's own module (#22) installs `bin/zanmarchy` as a real file in
  `~/.local/bin/` and `lib/zanmarchy/` in `~/.local/lib/zanmarchy/`. The command finds
  its library at `../lib/zanmarchy/` from where it sits, which works in a checkout and
  installed. Omarchy's bash setup puts `~/.local/bin` on the PATH; anything started
  outside a shell, such as a systemd unit or the update hook, calls
  `~/.local/bin/zanmarchy` by its full path.
- **The checkout.** The first of these that is set is used, and the others are not
  tried: `$ZANMARCHY_REPO`; the checkout the command sits in (a folder above it with
  `config/apply.d` and `.git`); the path on the one line of
  `${XDG_STATE_HOME:-~/.local/state}/zanmarchy/repo`, which apply writes. If that one
  has no `config/apply.d`, `doctor` fails and says to set `ZANMARCHY_REPO`, even when a
  later one would have worked.
- A manifest's source is a literal path, never a git pattern.

`tests/apply` runs the command in a sandbox with a fake HOME, where nothing else can be
written and neither the desktop nor the network can be reached. It checks that first. The
long part breaks apply, its undo and the put-back at each call of the eight tools that change
files: `cp`, `mv`, `ln`, `mkdir`, `rm`, `rmdir`, `chmod` and `sync`. A short test makes `cat`
write half of a new `hyprland.lua`.
`tests/apply cuts` ends the run there, as a power cut would; `tests/apply others` makes the
command fail or a copy come out half; `tests/apply no-cuts` leaves that part out. Run them
through `tests/walled`.

Not tested: a real PC, login or running Hyprland; a real power cut; and a file system that
can't swap two folders (only an `mv` without `--exchange`).

Some safeguards are in the code, but no test fails without them. The ones we know of:

- apply ignores a closed pipe while it writes;
- the new Hyprland folder is listed and compared before it is swapped in;
- the put-back looks once more for an edit before it replaces `hyprland.lua`;
- HOME and the state folder must belong to the user who runs apply.

A test of the second and third would have to write to a path that `tests/no-wide-kills`
reserves. An exception to that is the owner's decision. A test of the last one needs a folder
that another user owns and this one can write to, which a test without root can't make.

## Rook, the built program

Rook is compiled, so what apply installs is not a file git tracks. `rook/package`
builds it ([how to use it](LOCAL-DEV.md#install-rook)) into
`rook/app/target/rook-package/`, which git ignores, with a `VERSION` and a
`SHA256SUMS` of every file. The manifest `config/apply.d/rook` installs from there:

| File | Where |
|---|---|
| The program | `~/.local/bin/rook` |
| The launcher entry, from `rook/rook.desktop` | `~/.local/share/applications/rook.desktop` |
| The icon at 32, 48, 64 and 128 pixels | `~/.local/share/icons/hicolor/<size>/apps/rook.png` |

They are real files with apply's usual backups and journal, never links into the
checkout, so Rook runs when the checkout is gone. The entry says `Exec=rook`, which
works because Omarchy puts `~/.local/bin` on the session's PATH. It is named `rook`
so the taskbar finds its icon: with no GTK app id set, the window's app id is the
program's name.

**The rules for `package` entries** differ from the rest:

- An entry is `own`, and its source is one file below `rook/app/target/rook-package/`.
  Nothing else that git doesn't track can be installed, and nothing into the Hyprland
  folder.
- The package is used whole or not at all. With no `SHA256SUMS`, a file that differs
  from it or is missing, a link, or a manifest source it doesn't list, a full apply
  installs nothing of Rook, says why, installs everything else and exits 0; with
  [`--only rook`](#only-one-program---only) it fails. `plan --json` and `apply --json`
  have the reason in `package_note`; a full `apply --json` also lists it in
  `next_steps`.
- A file that changes between that check and the copy stops the run before anything
  is changed.
- The hashes notice damage on this PC. They don't show who built the package: anyone
  who can write to the checkout can write both.

**An update never writes into the running program.** The new file takes the old
name by one rename, so an open Rook goes on with the old one until it is closed.
Each update keeps the old program in the run's backup folder, and old backups are
not deleted yet (#31).

### Why each PC builds Rook

| | Build on each PC (chosen) | A release on the owner's code server |
|---|---|---|
| Time | A full build takes minutes; later ones reuse the build folder | A download |
| Disk | The toolchain and a build folder of a few gigabytes | The program |
| Tools | Rust, Node, a C compiler, WebKitGTK | WebKitGTK |
| Updates | `git pull`, `rook/package`, `apply` | Someone publishes, then each PC downloads |
| A wrong or damaged file | The source is git's, the crates and npm packages are checked against the lockfiles, and `SHA256SUMS` catches damage afterwards | A hash from the same server catches damage only; noticing a wrong file needs a signing key |

The release was rejected for now: it needs something that builds and publishes, a
signing key to look after, and a download step, while the toolchain is already
pinned and a PC that develops Rook has it. It is worth another look when a PC can't
or shouldn't build.

**Not tested:** the launcher entry and its icon in a real launcher and taskbar.

## Who owns a file

| Class | Meaning |
|---|---|
| **Zanmarchy-owned** (`own`) | A whole file Zanmarchy adds. Replaced only while it is still what apply last wrote; otherwise the difference is shown and the file is kept |
| **Seeded once** (`seed`) | Written if missing, never again: one that apply wrote, or found already there, stays gone when you remove it |
| **Never touched** (`never`) | Omarchy, a program or the user owns it. Apply writes nothing there |

An `own` file that already exists but isn't in the journal:

- **Same content and mode:** adopted. Apply journals it without writing, so later
  versions can update it. Rollback leaves it in place.
- **Different:** shown and kept. To accept Zanmarchy's, the owner moves the file away and
  runs `apply` again. No option replaces it, so no mistyped option can.

**A file Omarchy seeds is never replaced.** Omarchy's seeds are the files in
`/usr/share/omarchy/config` and `/etc/skel`; its migrations edit them later. So such
a file is never `own`.

One edit is allowed: `~/.config/hypr/hyprland.lua` gets one marked line,
`require("hypr.zanmarchy.init")`, which loads Zanmarchy's shared Hyprland settings from
`~/.config/hypr/zanmarchy/` ([why there](#where-shared-hyprland-settings-live)). It is
not a manifest entry, so no module can add an edit of its own.

- It ends in the comment `-- zanmarchy:apply`. If a line with that marker exists, or one
  that names `hypr.zanmarchy` and isn't a comment, apply adds nothing.
- It goes directly after `require("default.hypr.omarchy")`, so the user's `hypr.*`
  files load later. If that line is missing, or holds anything else but a comment, apply
  changes nothing and says so.
- **The link rule covers this edit too.** If `~/.config`, `~/.config/hypr` or
  `hyprland.lua` is a link, the line is not added, unless [`--replace-links`](#links-into-dotfiles)
  replaces it.
- **The line comes last,** once the folder is in place and Zanmarchy's, and an undo takes it
  out first. A line that leads nowhere is a Lua error at login.

#### The Hyprland folder

The files in `~/.config/hypr/zanmarchy/` load each other, so they are one unit. Apply builds
the whole new folder beside the old one, and the two trade places in one step. A login finds
the old set or the new one, never a part of each. The journal has one hash for the folder, of
every name, content and mode in it. The owner's own changes go in `~/.config/zanmarchy/hypr.lua`.
"Waits" means: the folder is left as it is until every file in it can be used, and each
`apply` tries again.

| The folder | `apply`, line present | `apply`, line absent |
|---|---|---|
| is absent | Installed; the line stays | Installed, then the line is added |
| is what apply wrote last | Swapped whole | Swapped whole, then the line is added |
| is the same as the new one | Nothing to do, or adopted | Adopted if needed, then the line is added |
| has a file that was edited or added | Folder and line left alone; each difference is named | The same |
| lacks a file other than `init.lua` | Apply stops with an error that names it | Folder left alone, no line |
| lacks `init.lua`, or is absent and can't be installed | The line comes out; the folder is left alone. If `hyprland.lua` is a link or behind one, or the line lacks its marker, apply stops with an error | Folder left alone, no line |
| can't be built: a missing value, a bad override, a Lua syntax error, no `init.lua` | The whole folder waits; the line stays | The whole folder waits, no line |
| is a link or behind one | Left alone unless [explicitly replaced](#links-into-dotfiles) | The same |

| Undo of a run that | The folder is as that run wrote it | Anything else |
|---|---|---|
| updated it | The old folder is swapped back whole. If it had a private file that is no longer there, the present folder stays | The present folder stays |
| installed it and added the line | The line comes out, then the folder goes. If the line can't come out, the folder stays | The line comes out, the folder stays |
| installed it, with the line already there | Folder and line stay: the line still loads it | The same |
| took the line out | The line stays out | The line stays out |

- When a file is missing, two rows can fit; the one with the missing file counts.
- To get Zanmarchy's files over an edited folder, run the command `apply` prints. It moves
  the folder to a free name in `~` and runs `apply` again.
- `luac -p` checks the syntax of each Lua file in the folder, which runs none of them.
  Without `luac` on the PC, apply goes on and says they were not checked.
- Every entry in the folder is `own`; a `seed` or `never` entry is a manifest error.

There is one more such edit: `~/.bashrc` gets one marked line that sources
`~/.config/bash/zanmarchy/editor.bash`. The exact line is in
[`apps/README.md`](../apps/README.md#editor). It is not a manifest entry either.

- It ends in the comment `# zanmarchy:editor`. If a line with that marker exists,
  apply adds nothing.
- It goes directly after Omarchy's own line, `source "$OMARCHY_PATH/default/bash/rc"`, so the
  user's own lines below still win. If that is missing, apply changes nothing and says so.
- The link rule covers it too, and it is added only when `editor.bash` is in place. A line
  left behind is harmless, because it checks that the file is readable.

## Precedence

Low to high; a later layer wins:

1. Omarchy's defaults
2. Zanmarchy's shared settings
3. The profile
4. The machine override in `~/.config/zanmarchy`
5. The user's own changes, which are never overwritten

For plain Hyprland settings, the later file wins. **Key bindings and gestures don't work
that way:**

- Two binds on one chord both run. Whoever loads later must replace the earlier one
  with `o.rebind`: Zanmarchy over Omarchy, the user over Zanmarchy.
- Hyprland rejects a second gesture on the same fingers and direction. The later file
  must unset the first one.
- Before activating the shared module, plan and apply scan the Omarchy user
  Lua files, `workspaces.lua` and the private `~/.config/zanmarchy/hypr.lua` as
  text. They leave the loader alone for known legacy settings, overlapping
  `o.bind` or `hl.bind` calls, ambiguous physical keycodes, computed chords, or a linked
  or unreadable settings file. The check never executes Lua or shows private
  contents. Use `o.rebind` with key names for intentional overrides after the shared module.
  Review aliases, additional imported files and custom Lua manually. A static
  check cannot follow every Lua expression or detect later edits.

Where a format can load other files, layers 2 to 4 are loaded in that order. A file
that can't be layered comes whole from the highest layer that has it; the machine's
copy is `~/.config/zanmarchy/override/<path below ~>`.

`~/.config/hypr/zanmarchy/init.lua` loads workspaces before key bindings, then
sets the MEGAsync rule and loads the optional Super+Space fallback. Its last step
reads `~/.config/zanmarchy/hypr.lua` with `dofile` on every reload. A missing override
is normal. On an error, a generic message identifies the file without printing private
values. Omarchy then loads the user's own files, including the monitor layout.

### Private content outside the private folder

A `render` result or a machine override puts private values in a normal destination. For
those files:

- `plan` says that the file would change, never what changes, also in `--json`.
- The journal holds a hash, never content, and there is no backup.
- So rollback can only remove such a file if apply created it and it is unchanged.
  Otherwise it keeps the current one and says so.
- An existing file that apply didn't write is never replaced. The owner moves it first.

The result is a normal file that Rook can read, so keys and tokens never go in `values`
or an override. Keeping private backups would need its own rule in Rook's deny list; the
plan doesn't settle that, so there are none for now.

## Includes, by format

| Format | Mechanism | Who wins | Used for |
|---|---|---|---|
| Hyprland Lua | `require` | The later line, except for bindings and gestures (above) | The marked line above |
| git | `[include] path = ...` | The later line; a missing file is ignored (tested) | Credential helper; identity from `~/.config/zanmarchy` (#43) |
| alacritty | `general.import` | The importing file | Only settings the seed doesn't set |
| ghostty | `config-file = ?"..."` | The included file, even over later lines | Only settings the user is not expected to change |
| foot | `include=` in `[main]` | The later line, from upstream's source; not run | Nothing: a missing file is an error (`foot --check-config` exits 230 on 1.28.0), so removing the included file would break the owner's config |
| mise | Any file in `~/.config/mise/conf.d/`, no include line needed | `config.toml`, so the user (tested) | The tool list |
| Omarchy `shell.toml` | None, but Omarchy lays it over the theme's own | This file | Seeded |
| `shell.json`, `omarchy-menu.jsonc`, `hyprland-portals.conf`, `starship.toml`, lazygit, `.conf` files in `hypr/` | None used | | Never touched |

Git gets a seed with an optional include for `~/.config/zanmarchy/gitconfig`.
An existing `~/.config/git/config` stays intact. A linked, invalid or unreadable
identity file or one with nested includes blocks the seed until corrected. Plan and apply show the include
to add if it is missing. Check [the private examples](../profiles/examples/)
before adding local values. Keep display layouts in `~/.config/hypr/monitors.lua`.

Fonts need no include. `omarchy font set` rewrites the font in the alacritty, ghostty
and foot files and replaces `fontconfig/fonts.conf`, so Zanmarchy uses that command.

## Every file in `config/`

The first matching row counts; `*` also matches `/`. `repo` means the file stays in
the repository. `tests/manifest` fails if a file has no row or a row matches nothing.
The class describes the file's own path in `~/.config` unless the note names another.

<!-- classes:start -->
| File in `config/` | Class | Note |
|---|---|---|
| `README.md` | repo | |
| `apply.d/*` | repo | The manifests |
| `bash/zanmarchy/editor.bash` | own | Editor selection after Omarchy’s Bash rc |
| `uwsm/env.d/50-zanmarchy-editor` | own | Desktop editor after 10-omarchy |
| `hypr/zanmarchy/*.lua` | own | Shared module loaded after Omarchy defaults |
| `hypr/monitor-default.lua` | seed | Creates monitors.lua only if missing on first apply |
| `hypr/.luarc.json` | never | Same as Omarchy's |
| `hypr/hyprsunset.conf` | never | Same as Omarchy's |
| `hypr/xdph.conf` | never | Same as Omarchy's |
| `git/config` | seed | Optional local identity include (#43) |
| `alacritty/alacritty.toml` | seed | Differs from Omarchy's only in the font |
| `ghostty/config` | seed | Differs from Omarchy's only in the font |
| `foot/foot.ini` | seed | Differs in the font and `workers` |
| `lazygit/config.yml` | never | Same as Omarchy's (empty) |
| `starship.toml` | never | Same as Omarchy's |
| `mise/headless.toml` | seed | Additional CLI tools on the headless profile |
| `mise/config.toml` | seed | Installed as `~/.config/mise/conf.d/zanmarchy.toml`; `config.toml` stays the user's |
| `autostart/megasync.desktop` | own | |
| `fontconfig/conf.d/*` | own | |
| `fontconfig/fonts.conf` | seed | `omarchy font set` rewrites it |
| `systemd/user/*` | own | |
| `xdg-desktop-portal/hyprland-portals.conf` | never | Omarchy's, and migrations edit it |
| `xdg-desktop-portal/*` | own | The wallpaper portal |
| `omarchy/shell.json` | never | The shell rewrites it; see below |
| `omarchy/shell.toml` | seed | |
| `omarchy/theme` | seed | `remember-theme.hook` rewrites it (#44) |
| `omarchy/themes/aether/*` | seed | Managed by the Aether app |
| `omarchy/branding/*` | never | Omarchy's |
| `omarchy/extensions/omarchy-menu.jsonc` | never | Omarchy's; only comments here, so nothing is lost |
| `omarchy/plugins/*` | own | |
| `omarchy/hooks/*.sample` | never | Omarchy's |
| `omarchy/hooks/post-update.d/*` | never | Leave dictation, default agent and fingerprint invitations to Omarchy (#44) |
| `omarchy/hooks/*` | own | `missing-default-apps` and `remember-theme` |
<!-- classes:end -->

Shell plugins and hooks live in `config/omarchy/plugins/` and
`config/omarchy/hooks/`, not in `os/omarchy/`.

### `shell.json` and the idle plugin

Apply never writes `shell.json`. Omarchy's own `omarchy plugin enable <id>` adds a
plugin to it, and for a clone such as the idle plugin it also turns off the original.
The command needs a running shell.

So the first time apply installs a plugin, it prints that command as the next step. It
does not repeat it later: a plugin the user turned off stays off. Until the command is
run, Omarchy's own idle service keeps working. **Not written yet**, and it has no issue: apply
doesn't print the command, so the owner has to know it.

### What this leaves for the owner

These parts of the current setup live in files apply may not change, so on a PC where
Omarchy has already seeded them they need one manual step each:

- The idle times and bar layout in `shell.json`.
- The font: `omarchy font set "RobotoMono Nerd Font"`.
- `workers=0` in `foot.ini`, added directly.
- The include line in the git config.
- `org.freedesktop.impl.portal.Wallpaper=omarchy` in `hyprland-portals.conf`, for "Set as Background".

## Never manage, never back up

[`config/apply.d/never-manage.list`](../config/apply.d/never-manage.list) covers SSH and
GPG keys, the Forgejo token, `~/.config/omarchy/agent-local/`, the `claude` and `codex`
credentials, keyrings, browser profiles and, by name, every other token. It also covers
`~/dotfiles`, login-guard's and session-guard's installed copies, units and state, and the
Claude, Codex and Qwen settings files, whose hooks start session-guard.

- A match is never read, copied, diffed, backed up or journaled, and an entry that
  leads to one stops the run.
- Every destination is checked, each file of a folder entry included. Links need no
  second check, because apply never follows one. The exception is `--replace-links`, which
  checks every name in the linked folder before it copies the folder.
- The list can only grow. No profile or machine override removes a line.

`~/.config/zanmarchy` is not on it, because apply reads it. Apply installs no file there,
and never backs up, prints or journals its content. What it builds from it is covered
[above](#private-content-outside-the-private-folder). Full apply creates the empty directory with mode 0700 and
warns about other modes without changing them. Rollback removes it only while empty.
The values file is data. Linked files and blank assignments are ignored.

## The security installer

`rook/security/bin/install-zempire` stays a separate step the owner runs, because it
needs sudo.

## Where shared Hyprland settings live

> **Decided by the owner on 2026-12-21: option A.** Zanmarchy's shared Hyprland
> settings live in `~/.config/hypr/zanmarchy/`, loaded by the marked line
> `require("hypr.zanmarchy.init")`. `~/.config/zanmarchy` stays the private-values
> folder on Rook's deny list, and nothing is installed in it. Recorded on #1 and #49.

Omarchy's `bootstrap.lua` looks for modules in `~/.local/state`, then `~/.config`. So
the first name, `zanmarchy.init`, led to `~/.config/zanmarchy/init.lua`, inside the
folder for private values. Rook may not read that folder, so it could not have read or
changed shared Hyprland settings, and shared and private files would have sat side by
side. These were the options:

| Option | For | Against |
|---|---|---|
| **A. `~/.config/hypr/zanmarchy/`**, line `require("hypr.zanmarchy.init")` | Private folder stays fully closed. Beside the files it belongs with. Omarchy's bootstrap already reloads every `hypr.*` module. `omarchy refresh hyprland` doesn't remove the folder | The agreed line changes. One Omarchy migration has searched all Lua files below `~/.config/hypr` for gestures, so it would see Zanmarchy's too |
| **B. `~/.config/zanmarchy/`**, with an exception in Rook's deny list | The agreed line stays | A hole in a secrets rule that every engine and sandbox must copy exactly. `zanmarchy.*` is not in the bootstrap's reload list |
| **C. `~/.local/state/zanmarchy/`** | The agreed line stays | Settings would sit with the apply journal and backups, in a folder meant for state. Same reload gap |
| **D. `~/.local/lib/zanmarchy/`**, loaded with `dofile` | `super-space.lua` already works this way | The agreed line changes. Not a place anyone looks for settings |
| **E. Move the private values elsewhere** | The agreed line stays | Changes the README, `tests/privacy-check`, the security files and several issues. Same reload gap |

**Chosen: A.** It needs no exception to the secrets rule and reloads with Omarchy's
own rules. The machine override stays private in `~/.config/zanmarchy`. By default a linked
`~/.config/hypr` stays intact, including its loader. See the [link exchange
rules](#links-into-dotfiles) for a migration.

Checked with plain `lua` and Omarchy's real `bootstrap.lua`: both names lead where this
says, and within one Lua state only the `hypr.` one loads again. An Omarchy comment says
Hyprland starts a fresh Lua state on each reload, which would close the reload gap in B,
C and E. The isolated `tests/hypr` checks the loader, a simulated reload, recovery
and rollback. It also runs Hyprland's config verifier when available. See
[Login Guard](login.md#real-file-recovery) for the recovery boundary and pilot.
