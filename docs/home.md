# First install and home folders

Zanmarchy starts on a fresh Omarchy laptop or desktop. The terminal installer is
the first delivery method. A future ISO should use the same folders, manifests
and rollback rules. There is no Zanmarchy ISO yet.

## Start from a clean checkout

Use a reviewed Forgejo checkout in `~/Documents/Projects/zanmarchy`. Omarchy
doesn't ship the Zanmarchy command. From that checkout, preview the install
with `./bin/zanmarchy install --dry-run`. Read the proposed changes, especially
files left alone. Run `./bin/zanmarchy install` to install the available
configuration and CLI. The installed command is `~/.local/bin/zanmarchy`.

Run `zanmarchy verify` to compare installed files with the journal.
`zanmarchy rollback` undoes the latest run and keeps edited files and folders
that gained contents. `zanmarchy apps plan` compares packages.
`zanmarchy apps install` installs missing per-user development tools and prints
package commands for the owner to review. [Application setup](../apps/README.md#installation)
lists which managers can run. Shared skills have a separate preview and install.

Full apply creates `~/.config/zanmarchy/` with mode 0700 when missing.
[Example files](../profiles/examples/) show optional local values. Only the
owner supplies these files. The local theme choice stays in `~/.config/omarchy/theme`.
Only the missing-default-apps and remember-theme hooks are managed.
Omarchy retains the samples and setup prompts, including fingerprints.

This is the first part of setup. It installs the available manifests, including
terminal defaults, launchers, default app helpers and editor settings. The
[agent rules](../agents/README.md) need local values. With Omarchy's standard
loader, the laptop and desktop profiles load the [shared Hyprland module](apply.md#where-shared-hyprland-settings-live).
The installer leaves Login Guard installation and package changes to the owner.
No install command moves existing files between folders or migrates a PC
from dotfiles.

## Where files belong

| Content | Path and behavior |
|---|---|
| All new Git repositories | `~/Documents/Projects/<repository>`. Rook and the Claude Code launcher use the same parent. Keep project worktrees under that parent too. |
| System and developer tools installed per user | `~/Tools/<tool>`, including `Godot/<version>` and `ComfyUI`. A tool built from a repository keeps its checkout in Projects. |
| Files a user opens or saves in an app | `~/Documents/<app>` with subfolders as needed, such as `~/Documents/DaVinci Resolve`. |
| Games and gaming tools | `~/Games/<game or launcher>`, including `~/Games/Steam` for the Steam library. Put mods, game files, prefixes and saves there when configurable. |
| Requested downloads | `~/Downloads`. |
| Configuration | Real files in `~/.config/<app>`. Zanmarchy's private values, overrides and profile belong in `~/.config/zanmarchy`. |
| Internal files | Hidden directories such as `~/.local/share`, `~/.local/state`, `~/.cache` and `~/.local/bin`. Package managers retain ownership of system files. |

Do not create a visible folder at the top of home for an individual app or
checkout. Leave existing personal folders in place. The first install creates
only missing parent folders, Projects and the Steam library target. Create
app-specific folders when the app has something to put there. See the
`folder` field of `zanmarchy apps plan --json` for each package's suggested
destination. This is a convention for user-visible files. The plan does not
edit app preferences, game saves or login data.

Steam still needs its library selected in Storage. Existing libraries stay
where they are. Treat game clients' account stores as sensitive even when
their library is in Games. Keep those stores hidden and out of shared files.
For an existing ComfyUI installation, set `ROOK_COMFYUI_DIR` to its directory
before use. `COMFYUI_MODELS` can override the model path separately.
The optional Claude Remote Control unit expects its own trusted directory
in `~/Tools/Claude/remote`. Review trust separately before enabling it.

## Existing dotfiles machines

Keep `~/dotfiles` exactly where it is. `zanmarchy doctor` reports known legacy
links, including indirect links. `zanmarchy plan --replace-links` previews
the limited migration support. A clean report covers only known locations
and cannot authorize removing a checkout.

Before switching, preserve per-machine display and idle choices, file picker,
theme hooks, app defaults, shell layout, skills and agent hooks (#3).
Review the [Login Guard pilot](login.md#laptop-pilot) (#46) and the Hyprland
module (#49). Both have isolated tests. Existing links remain protected even
with `--replace-links` for the Hyprland folder and its parents.
Rehearse install, verification, login checks and rollback on the laptop
(#57, #66). Review rollout on each remaining machine separately (#79).
