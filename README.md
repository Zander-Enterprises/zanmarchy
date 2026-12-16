# Zanmarchy

An opinionated layer on top of [Omarchy](https://omarchy.org). First opinion:
**the desktop works every time.** When something breaks, it repairs itself, and
there is always another way in.

It is a layer, not a fork of Omarchy's source: Omarchy stays a package and keeps
getting its updates, and Zanmarchy replaces the parts it disagrees with.

| Folder | What |
|---|---|
| [`stability/`](stability/README.md) | Keeps the desktop usable: shell watchdog, emergency launcher, login guard, update check |
| [`dotfiles/`](dotfiles/CLAUDE.md) | The desktop itself: Hyprland, Omarchy shell, terminals, apps, themes |
| [`security/`](security/README.md) | Zempire: a read-only security audit against a written baseline |
| `tests/` | Checks to run before committing |

## Status

`stability/install` works on its own on any Omarchy PC.

**Don't run `dotfiles/install.sh` from here yet.** PCs still run from
`~/dotfiles`, which `login-guard` protects. The copy here was imported from
`dotfiles` at `a6be923` (2026-12-15). Until PCs are switched over, change
dotfiles there, not here. `install.sh` refuses to run unless `~/dotfiles` leads
to this folder.

## Order of work

1. **Self-repair**: done on one PC (watchdog, emergency launcher). Still to do: every PC.
2. **Controlled updates**: PCs install only package versions that passed on a test machine.
3. **Automatic tests**: login, lock/unlock, sleep/wake and Super+Space before an update is approved.
4. **Automatic rollback**: an update that breaks the desktop returns to the last good snapshot.
5. **The unlock freeze**: reproduce it, report it upstream, patch it until it's fixed.

## Nothing about your machines in here

Host names, report repos, keys and monitor layouts stay in files git ignores
(`.gitignore`). `dotfiles/` is still personal (its apps, web app shortcuts, git
name and agent rules), so split those out before making this repo public.
