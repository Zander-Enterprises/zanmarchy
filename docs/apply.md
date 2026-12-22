# How `zanmarchy apply` decides what goes where

`zanmarchy apply` will install this repository onto a PC as real files. This page
defines the manifest it reads, who owns each file, and what it must never touch.
Only [`doctor` and `plan`](#the-zanmarchy-command) are written so far.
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
| method | `copy`, or `render`: replace each `@@name@@` with the value of `name` in `~/.config/zanmarchy/values` (`name=value` lines, never run as code). A missing value skips that file and says so; the rest continues |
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
nothing in it is written until #33 settles how a linked folder becomes a real one.

## The `zanmarchy` command

`bin/zanmarchy` is bash, with shared functions in `lib/zanmarchy/common.sh`. It runs as
the user and refuses to run as root, so it never uses sudo.

| Subcommand | Does |
|---|---|
| `doctor` | Reports and changes nothing: the checkout it found, the Omarchy version (from `omarchy-version`), the never-manage list, and every manifest checked against the rules above. No manifests yet is not an error. A missing Omarchy version is a warning |
| `plan [--profile P]` | Shows what `apply` would do on this PC, file by file, and changes nothing. The profile is the detected one (see `profile`) unless `--profile` gives `laptop`, `desktop` or `headless`. [Below](#plan) |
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

### `plan`

`plan` reads; it writes nothing, not even a temporary file or the state folder. The
decisions are in `lib/zanmarchy/engine.sh`, which `apply` (#33) uses too, so what is
shown and what is done come from the same code. Without `--profile`, `plan` uses
`zm_detect_profile` from `lib/zanmarchy/profile.sh`, the same detection as `zanmarchy
profile`; a bad `~/.config/zanmarchy/profile` stops it with an error. Detection runs only after the never-manage list and
the manifests pass, and the output says whether the profile was given or detected. Any
manifest error, including a destination on the never-manage list or in
`~/.config/zanmarchy/` (below), stops it before a file in HOME is read.

**The private folder.** No entry may install into `~/.config/zanmarchy/`, so the
values file and `override/` can never be compared or shown. There is no exception:
the module the marked line loads lives in `~/.config/hypr/zanmarchy/`
([below](#where-shared-hyprland-settings-live)).

For each file, after the overlap rules pick its entry and a machine override in
`~/.config/zanmarchy/override/<path below ~>` replaces the source, there is one outcome:

| Outcome | When |
|---|---|
| `create` | Nothing is there |
| `update` | An `own` file that is still what apply last wrote, by the journal's hash, and differs in content or mode |
| `unchanged` | An `own` file with the same content and mode. If apply didn't write it, apply adopts it |
| `leave` (left alone) | Seeded once and already present; a `never` entry; edited by the user (since apply wrote it, or never written by apply and different); a link on the way; something that is not a file in its place; a missing `render` value |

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
`plan` never looks behind it. How such a folder becomes a real one is #33's.

**The journal.** `plan` reads `${XDG_STATE_HOME:-~/.local/state}/zanmarchy/journal`.
Its first line is `# zanmarchy journal 1`; the version goes up when #33 adds fields.
Each other line is `sha256  private|-  ~/destination`, the last one for a destination
counting; `private` means the content is never shown. Apply (#33) writes it; until then
it doesn't exist, and no file counts as written by apply. A journal that is not a plain
file, can't be read, has another first line or has lines plan doesn't understand stops
the run with an error.

**The marked line** is reported on its own, as `create` (with its diff), `unchanged` or
`leave` with the reason, following the rules [below](#who-owns-a-file). "The files it
loads" are read as the module `~/.config/hypr/zanmarchy/init.lua` (where Omarchy's bootstrap
finds `hypr.zanmarchy.init`) and every other `own` or `seed` file ending in `.lua`. The line
is shown as a change only when the module is installed and none of those is skipped.
When the line is already there and one is skipped, the other Lua files are `leave`, held.

`plan --json`'s `data`: `profile`; `profile_source`, `given` or `detected`; `files`, each with `destination`, `class`, `source`
(`null` for `never`), `mode`, `method`, `outcome`, `reason`, `private` and `diff` (a
string, or `null`); `line`, the same shape with class `line`; and `summary`, the counts
`create`, `update`, `unchanged` and `leave` for `files`.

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

`tests/apply` runs the command in a bubblewrap sandbox where only a temporary folder is
writable, with HOME, the XDG folders and TMPDIR inside it. A write anywhere else fails.
The sandbox has no network and no IPC, so abstract and TCP sockets are blocked. `/run`,
`/tmp` and `/home` are empty except for the checkout and the test's own folders, so the
session bus, Hyprland's sockets, systemd `--user` and sockets in the real home are hidden.
A socket file in a folder that stays visible could still be reached. The test checks
this first, with sockets of its own in `/tmp`, and checks that a file in the real
home can't be seen. It writes nothing to the real home.

## Who owns a file

| Class | Meaning |
|---|---|
| **Zanmarchy-owned** (`own`) | A whole file Zanmarchy adds. Replaced only while it is still what apply last wrote; otherwise the difference is shown and the file is kept |
| **Seeded once** (`seed`) | Written if missing, never again |
| **Never touched** (`never`) | Omarchy, a program or the user owns it. Apply writes nothing there |

An `own` file that already exists but isn't in the journal:

- **Same content and mode:** adopted. Apply journals it without writing, so later
  versions can update it. Rollback leaves it in place.
- **Different:** shown and kept. #33 defines how the owner accepts the replacement.

**A file Omarchy seeds is never replaced.** Omarchy's seeds are the files in
`/usr/share/omarchy/config` and `/etc/skel`; its migrations edit them later. So such
a file is never `own`.

One edit is allowed: `~/.config/hypr/hyprland.lua` gets one marked line,
`require("hypr.zanmarchy.init")`, which loads Zanmarchy's shared Hyprland settings from
`~/.config/hypr/zanmarchy/` ([why there](#where-shared-hyprland-settings-live)). It is
not a manifest entry, so no module can add a second edit.

- It ends in the comment `-- zanmarchy:apply`. If a line with that marker exists,
  apply adds nothing.
- It goes directly after `require("default.hypr.omarchy")`, so the user's `hypr.*`
  files load later. If that line is missing, apply changes nothing and says so.
- **The link rule covers this edit too.** If `~/.config`, `~/.config/hypr` or
  `hyprland.lua` is a link, the line is not added.
- **The line comes last.** Apply adds it only when every file it loads is in place:
  written or adopted by apply, even if the user has edited it since. If one was skipped
  (a link, a missing `render` value, an unknown file in its place), there is no line.
  If the line is already there, apply updates none of those files until all can be.
- Rollback removes the line before the files. If it can't remove the line, it keeps
  the files. A line that leads nowhere is a Lua error at login.

A second edit is agreed but not written yet (#33): `~/.bashrc` gets one marked line that
sources `~/.config/bash/zanmarchy/editor.bash`. The exact line is in
[`apps/README.md`](../apps/README.md#editor). It is not a manifest entry either.

- It ends in the comment `# zanmarchy:editor`. If a line with that marker exists,
  apply adds nothing.
- **The anchor** is Omarchy's own line, `source "$OMARCHY_PATH/default/bash/rc"`. The new
  line goes directly after it, so it overrides Omarchy's functions and the user's own
  lines below still win. If the anchor is missing, apply changes nothing and says so.
- If `~/.bashrc` is a link, the line is not added.
- Apply adds it only when `editor.bash` is in place, and rollback removes the line first.
  A line left behind is harmless, because it checks that the file is readable.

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
- On a PC whose `~/.config/hypr/*.lua` already hold today's settings, adding the line
  would double every binding. Apply must not add it there until those files no longer
  repeat what moved. The plan doesn't say how they are cleaned up; #49 has to settle it.

Where a format can load other files, layers 2 to 4 are loaded in that order. A file
that can't be layered comes whole from the highest layer that has it; the machine's
copy is `~/.config/zanmarchy/override/<path below ~>`.

Zanmarchy's `~/.config/hypr/zanmarchy/init.lua` loads the Hyprland machine override,
which stays in the private folder, like this, last. A missing
file is normal, and a broken one can't stop the user's files from loading. `dofile` reads
it again on every reload; `require` might not. How the error reaches the user is up to #49.

```lua
local path = (os.getenv("HOME") or "") .. "/.config/zanmarchy/hypr.lua"
local file = io.open(path)
if file then
  file:close()
  local ok, err = pcall(dofile, path)
  if not ok then print("zanmarchy: " .. tostring(err)) end
end
```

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

git, alacritty and ghostty need a line in a file Omarchy seeds, and only `hyprland.lua`
and `~/.bashrc` may be edited. So when that file already exists, apply **prints the line
for the owner to add once**. When it is missing, the seeded copy includes it. Only git needs this today.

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
| `hypr/hyprland.lua` | never | Omarchy's; gets the one marked line. Its additions move to owned files (#49) |
| `hypr/*.lua` | never | Omarchy's or the user's path. The content moves to owned files (#49) |
| `hypr/.luarc.json` | never | Same as Omarchy's |
| `hypr/hyprsunset.conf` | never | Same as Omarchy's |
| `hypr/xdph.conf` | never | Same as Omarchy's |
| `git/config` | seed | Not before the identity leaves it (#43) |
| `alacritty/alacritty.toml` | seed | Differs from Omarchy's only in the font |
| `ghostty/config` | seed | Differs from Omarchy's only in the font |
| `foot/foot.ini` | seed | Differs in the font and `workers` |
| `lazygit/config.yml` | never | Same as Omarchy's (empty) |
| `starship.toml` | never | Same as Omarchy's |
| `mise/config.toml` | own | Installed as `~/.config/mise/conf.d/zanmarchy.toml`; `config.toml` stays the user's |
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
| `omarchy/branding/boot-logo.png` | never | Leaves the repository in #44 |
| `omarchy/branding/*` | never | Omarchy's; the screensaver text here is custom |
| `omarchy/extensions/omarchy-menu.jsonc` | never | Omarchy's; only comments here, so nothing is lost |
| `omarchy/plugins/*` | own | |
| `omarchy/hooks/*.sample` | never | Omarchy's |
| `omarchy/hooks/post-update.d/boot-branding.hook` | never | Leaves the repository in #44 |
| `omarchy/hooks/post-update.d/*` | never | Older copies of hooks Omarchy installs itself; #44 reviews them |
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
run, Omarchy's own idle service keeps working.

### What this leaves for the owner

These parts of the current setup live in files apply may not change, so on a PC where
Omarchy has already seeded them they need one manual step each:

- The idle times and bar layout in `shell.json`.
- The font: `omarchy font set "RobotoMono Nerd Font"`.
- `workers=0` in `foot.ini`, added directly.
- The include line in the git config.
- `org.freedesktop.impl.portal.Wallpaper=omarchy` in `hyprland-portals.conf`, for "Set as Background".
- The custom screensaver text.

## Never manage, never back up

[`config/apply.d/never-manage.list`](../config/apply.d/never-manage.list) covers SSH and
GPG keys, the Forgejo token, `~/.config/omarchy/agent-local/`, the `claude` and `codex`
credentials, keyrings, browser profiles and, by name, every other token. It also covers
`~/dotfiles` and login-guard's installed copy, units and state.

- A match is never read, copied, diffed, backed up or journaled, and an entry that
  leads to one stops the run.
- Every destination is checked, each file of a folder entry included. Links need no
  second check, because apply never follows one.
- The list can only grow. No profile or machine override removes a line.

`~/.config/zanmarchy` is not on it, because apply creates it (mode `0700`). Apply
installs no file there, and never backs up, prints or journals its content. What it
builds from them is covered [above](#private-content-outside-the-private-folder).

## The security installer

`rook/security/bin/install-zempire` stays a separate step the owner runs, because it
needs sudo. Apply never uses sudo; it only prints the command.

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
own rules. The machine override stays private in `~/.config/zanmarchy`. Nothing can be
installed on a PC where `~/.config/hypr` is still a link until #33 turns it into a real
folder: `hyprland.lua` is behind the same link.

Checked with plain `lua` and Omarchy's real `bootstrap.lua`: both names lead where this
says, and within one Lua state only the `hypr.` one loads again. An Omarchy comment says
Hyprland starts a fresh Lua state on each reload, which would close the reload gap in B,
C and E. Not tested in a running Hyprland. Today's `login-guard` reads option A's line as
a file called `zanmarchy.lua`, finds none and carries on; #46 should teach it the folder.
