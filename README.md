# Zanmarchy

An opinionated layer on top of [Omarchy](https://omarchy.org). First opinion:
**the desktop works every time.** When something breaks, it repairs itself, and
there is always another way in.

It is a layer, not a fork of Omarchy's source: Omarchy stays a package and keeps
getting its updates the normal way, and Zanmarchy's defaults survive them.
The creator's own setup is the default: a fresh install looks and behaves like it.

| Folder | What |
|---|---|
| [`maintenance/`](maintenance/README.md) | Keeps the desktop usable: shell watchdog, emergency launcher, login guard, keyboard guard, update safety check, dev toolchains |
| [`config/`](config/README.md) | The desktop itself: Hyprland, the Omarchy shell, terminals, git, prompt, fonts, wallpaper portal |
| [`apps/`](apps/README.md) | The app list (user and system apps), web apps, defaults, what's never touched |
| [`agents/`](agents/README.md) | Shared rules and skills for coding agents, the Claude session keeper |
| [`rook/`](rook/README.md) | Rook, the on-device assistant. [`rook/security/`](rook/security/README.md) is the Security Protocol (Zempire) |
| [`bin/`](bin/README.md) | Small desktop helpers and the `zanmarchy` command |
| `profiles/` | What differs on laptops, desktops and headless machines |
| `models/` | Model list and lockfile (weights are never stored here) |
| `os/omarchy/` | Hooks and plugins that plug into Omarchy |
| `share/` | Files for `~/.local/share` (wallpaper portal D-Bus service) |
| `server/` | The service your own server can run for Rook's Drives and Server screens (`docs/hub-server.md`) |
| `tests/` | Checks to run before committing |
| `docs/` | How it all fits together |

## How it installs

On a **fresh Omarchy** desktop or laptop, preview the first install from the
checkout with `./bin/zanmarchy install --dry-run`. The first install sets up
the home folders and currently supported configuration. See
[First install and home folders](docs/home.md) for what remains manual.
On an existing dotfiles machine, keep the checkout in place and use
`./bin/zanmarchy doctor` to see which known links still depend on it.

Installs write real files into `~/.config` and `~/.local`, never links into this
checkout, so moving or deleting the checkout can't break a login. Private values
(accounts, hostnames, keys, monitor layouts, per-machine security files) live in
`~/.config/zanmarchy` or in files git ignores, never in this repo.

## Status

The [laptop pilot](docs/laptop-pilot.md) is in rehearsal. `maintenance/install` prints the remaining owner steps.

The [shared Hyprland module](docs/apply.md#where-shared-hyprland-settings-live)
and [Login Guard recovery](docs/login.md#real-file-recovery) have isolated tests.
The laptop pilot still needs owner approval.

**No PC is switched over yet.** `zanmarchy apply` is written but has run only in tests on a
fake home folder. PCs still run from `~/dotfiles`, which
`login-guard` protects. `config/`, `apps/`, `agents/` and `bin/` were imported from
dotfiles at `a6be923` (2026-12-15). Until a PC is
switched over, change dotfiles there, not here. The old installers are kept in
`os/omarchy/legacy-install.sh` and `agents/install-claude-sessions.sh` for
reference and refuse to run.

## Order of work

Phase numbers name milestones. They don't set the build order.

First, unify the repository and build `zanmarchy apply` to install its contents
as real files. Then work proceeds in parallel on three tracks.

- **Rook** builds out the assistant on the desktop app scaffold (#94).
- **Shell** adds a Super+Space menu and a taskbar in the top bar.
- **Updates** can start now that Rook's scaffold exists. Keep Omarchy's
  normal update process and preserve Zanmarchy's defaults across updates.

Going public is the final milestone.

## Before this repo goes public

Before creating any GitHub repository, complete a full privacy scrub. Keep
per-machine security files out of the repository. The Wall, which shares
security status across the owner's machines, is opt-in.

Then export the cleaned tree from `main` as a single new commit with no prior
history. Run the release gate (`tests/release-gate`, see
[docs/release-gate.md](docs/release-gate.md)) on that export. It must pass
before the owner creates the GitHub repository.

Removing private values from files leaves them in older commits.
`tests/privacy-check` only checks history for commit email addresses, so a
passing result can't rule out private values in earlier versions of files.
