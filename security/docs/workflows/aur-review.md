# Reviewing an AUR package

The AUR is a collection of build scripts anyone can upload. Nobody checks them.
A **PKGBUILD** is the script that downloads and builds the package; it runs on
your machine, and the installed result runs with your permissions (some parts
as root). Read it before installing, and read the *changes* on every update.

## Before installing something new

1. **Do you need the AUR?** Check first: `pacman -Ss <name>` (official repos),
   Flatpak, or a web app. Prefer those.
2. **Look at the AUR page** (`https://aur.archlinux.org/packages/<name>`):
   - Votes and popularity: is it widely used?
   - Maintainer and "Last Updated": is it maintained? Did the maintainer change recently? (A takeover is a classic attack.)
   - Comments: anyone reporting something odd?
3. **Read the files** without installing: `yay -G <name> && cd <name>`, then read
   `PKGBUILD` and any `*.install` file.
4. **Red flags**:
   - `source=()` downloads from somewhere other than the project's official site or GitHub releases
   - `sha256sums=('SKIP')` for anything except a git checkout
   - `curl`, `wget`, `base64`, `eval`, or obfuscated strings in `build()`/`package()`/`.install`
   - A `.install` file that does more than print messages or reload a service
   - Writing to `~`, `/etc/profile.d`, systemd units or cron that the app doesn't obviously need
   - `-bin` packages: you're trusting a prebuilt binary. Fine for well-known vendors, but check the URL is theirs.
5. **Install**, then record it: `apps-sync save` (adds it to `dotfiles/.config/apps/aur`, so the audit expects it).

## On every AUR update

`yay` shows a diff of the PKGBUILD before building. **Read it.** Pay attention
to changed `source=` URLs, checksums switched to `SKIP`, and new install hooks.
If anything is unexplained, stop and ask.

## Currently trusted AUR packages
See `dotfiles/.config/apps/aur`. The audit lists them as INFO and warns about any not on the list.
