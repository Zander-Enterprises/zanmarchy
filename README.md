# Zanmarchy

An opinionated layer on top of [Omarchy](https://omarchy.org). First opinion:
**the desktop works every time.** When something breaks, it repairs itself, and
there is always another way in.

It is a layer, not a fork of Omarchy's source: Omarchy stays a package and keeps
getting its updates the normal way, and Zanmarchy's defaults survive them.
The creator's own setup is the default: a fresh install looks and behaves like it.

| Folder | What |
|---|---|
| [`maintenance/`](maintenance/README.md) | Keeps the desktop usable: shell watchdog, emergency launcher, login guard, keyboard guard, update safety check, boot branding, dev toolchains |
| [`config/`](config/README.md) | The desktop itself: Hyprland, the Omarchy shell, terminals, git, prompt, fonts, wallpaper portal |
| [`apps/`](apps/README.md) | The app list (user and system apps), web apps, defaults, what's never touched |
| [`agents/`](agents/README.md) | Shared rules and skills for coding agents, the Claude session keeper |
| [`rook/`](rook/README.md) | Rook, the on-device assistant. [`rook/security/`](rook/security/README.md) is the Security Protocol (Zempire) |
| [`bin/`](bin/README.md) | Small desktop helpers, and later the `zanmarchy` command |
| `profiles/` | What differs on laptops, desktops and headless machines |
| `models/` | Model list and lockfile (weights are never stored here) |
| `os/omarchy/` | Hooks and plugins that plug into Omarchy |
| `share/` | Files for `~/.local/share` (wallpaper portal D-Bus service) |
| `tests/` | Checks to run before committing |
| `docs/` | How it all fits together |

## How it installs

Installs write real files into `~/.config` and `~/.local`, never links into this
checkout, so moving or deleting the checkout can't break a login. Private values
(accounts, hostnames, keys, monitor layouts, per-machine security files) live in
`~/.config/zanmarchy` or in files git ignores, never in this repo.

## Status

`maintenance/install` works on its own on any Omarchy PC.

**Nothing else installs from here yet.** PCs still run from `~/dotfiles`, which
`login-guard` protects. `config/`, `apps/`, `agents/` and `bin/` were imported from
dotfiles at `a6be923` (2026-12-15). Until `zanmarchy apply` exists and a PC is
switched over, change dotfiles there, not here. The old installers are kept in
`os/omarchy/legacy-install.sh` and `agents/install-claude-sessions.sh` for
reference and refuse to run.

## Order of work

1. **Self-repair**: done on one PC (watchdog, emergency launcher, keyboard guard). Still to do: every PC.
2. **`zanmarchy apply`**: preview, back up, write real files, verify, roll back.
3. **Controlled updates**: PCs install only package versions that passed on a test machine.
4. **Automatic tests**: login, lock/unlock, sleep/wake and Super+Space before an update is approved.
5. **Automatic rollback**: an update that breaks the desktop returns to the last good snapshot.
6. **Rook**: the assistant (Tauri 2 + Svelte), with the Security Protocol, Models, Apps, Updates and Storage.
7. **Shell**: a new Super+Space menu (start menu + command palette) and a top-bar taskbar.
8. **The unlock freeze**: reproduce it, report it upstream, patch it until it's fixed.

## Before this repo goes public

`tests/privacy-check` lists every tracked file that still holds a personal value
(names, hosts, accounts, home paths). `config/`, `apps/` and `agents/` still do.
They all have to pass before the repo is published anywhere.
