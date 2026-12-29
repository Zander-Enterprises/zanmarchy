# apps

The app list, split into **user apps** (things you open) and **system apps** (the OS's own
plumbing: drivers, desktop, terminal and dev tools). Also intentional exclusions and the
default app for each role (browser, editor, terminal, file manager).

Some launchers come from Omarchy, and the icons are other companies' logos.
[`LICENSES/`](../LICENSES/README.md) has the details.

`zanmarchy apps plan [--profile laptop|desktop|headless] [--json]` compares
`manifest` with `pacman -Qq`. It detects the profile when omitted. Each row
lists a package, class, source, profiles and an optional reason separated
by whitespace. Use `all` or comma-separated profiles. Keep `repo` and `aur`
rows in sync with `packages` and `aur` for the audit and legacy sync tool.
Use `excluded` with a reason for deliberate omissions, including the Notion
web app. The security audit accepts an excluded package that is installed.
Hardware globs in `ignore` win. Unlisted packages are left alone: taking a
row out never uninstalls anything.
JSON returns `data.profile` and `data.apps` with package, class, source,
status (present, missing or excluded), reason and a suggested `folder` for
user-visible files. Excluded packages have a null folder. See [home folders](../docs/home.md).

`zanmarchy apps install [--profile laptop|desktop|headless] [--json]` installs
nothing and never calls `sudo`. It prints the commands for you to run: `sudo
pacman -S --needed` for the missing `repo` rows and `yay -S --aur --needed` for
the missing `aur` rows, with the `login-guard status` and `hyprctl
configerrors` checks when a Hyprland, SDDM or uwsm package, Steam, Sunshine or
DaVinci Resolve (it needs a graphics driver) is among them. Before Steam it prints Omarchy's 32-bit driver command (without
a known graphics card it leaves Steam out), it warns about Sunshine, and
DaVinci Resolve gets its own command after what it needs. On a headless PC, or
with `--profile headless`, it prints no command until the server has its list.
No command removes or upgrades the whole system by itself. Read pacman's
questions: it asks, defaulting to no, before replacing a conflicting package.
It has no refresh (`-y`), so a package list older than your mirror can make a
download fail, and one newer than your installed system can upgrade
dependencies; run your usual system update first. One name pacman cannot find
stops its whole command, and pacman names it. Not done yet: the development
tools, and replacing `apps-sync`.
JSON returns `data.profile`, `data.commands`, `data.notes` (the lines to read
with them) and `data.login_checks`.

Every PC with a screen gets the whole list, so apps with windows have
`laptop,desktop`. The server (`headless`) gets its own list later, and
`apps-sync save` and `apply` refuse to run there.

Two apps depend on the graphics card:

- **Ollama**: every PC with a screen gets `ollama`. `apps plan` and `apps-sync`
  add the one add-on that fits: `ollama-cuda` for NVIDIA cards from Turing on
  (GTX 16, RTX 20 and newer), `ollama-rocm` for AMD, `ollama-vulkan` for Intel
  and for older NVIDIA and AMD cards. With two cards, NVIDIA goes first, then
  AMD. Without a known card it's plain `ollama`.
- **Steam**: `apps-sync` first installs the 32-bit driver for the PC's card,
  with Omarchy's own command, and says so before it asks. Run
  `login-guard status` before you say yes.

**Sunshine**: installing it reloads the input device rules and re-triggers the
keyboard and mouse, and so does every upgrade of it. From then on, programs you
run can create a virtual keyboard. `apps-sync` says so before it asks: save your
work and run `login-guard status` first.

Run it as `APPS_DIR=<checkout>/apps <checkout>/bin/apps-sync`. The plain
`apps-sync` command can be an older copy without these safeguards, and
`~/.config/apps` an older list without the new ignore patterns.

Trilium needs `electron45-bin`, and it is listed because the audit warns about
AUR packages that aren't in `apps/aur`. When Trilium moves to another Electron,
change its row here and its name in `kept` in `bin/apps-sync`.

`nautilus-megasync` stays by the owner's choice although Nautilus is gone, so
don't remove it as a leftover.

**DaVinci Resolve** needs two things by hand: its zip from Blackmagic's site in
`~/Downloads`, which the AUR package can't fetch, and the OpenCL driver for the
PC's card, or pacman picks an NVIDIA one. Until both are there, `apps-sync`
skips only Resolve and says what is missing. An AUR package that fails to
install doesn't stop the others; `apps-sync` names it at the end.

## Dev apps installed another way

These have no package in the manifest:

- **MakeHuman 2**: the `makehumancommunity/makehuman2` source on GitHub, run
  from a Python virtual environment. Installed by hand.
- **Godot**: the official build, pinned and checked by `maintenance/bin/dev-tools`.

## Launchers

`zanmarchy apply` installs `launchers/` and its icons on PCs with a screen, as
listed in [`config/apply.d/launchers`](../config/apply.d/launchers). A launcher
or icon that is already there is never replaced, and one you remove stays removed.
One you removed before the first `apply` is installed once, since apply never saw
it. To get one back, copy it from `launchers/`.

Every address here is a service's general one, so nothing needs filling in. To
open your own page, edit the installed copy in `~/.local/share/applications/`;
apply leaves it. Don't save such a copy back with `apps-sync save`: the
repository is meant to be public. `tests/apps` fails on any command it doesn't
list, so a new launcher needs a line there and one in the manifest. One that is
dropped from `launchers/` loses its manifest line too, or `apply` stops.

## Editor

`zanmarchy apply` adds this line once, immediately after Omarchy's
`rc` source line in `~/.bashrc`. It leaves a missing anchor alone.
[`docs/apply.md`](../docs/apply.md#who-owns-a-file) has the full rule.

```bash
[[ -r "$HOME/.config/bash/zanmarchy/editor.bash" ]] && source "$HOME/.config/bash/zanmarchy/editor.bash" || : # zanmarchy:editor
```

The desktop uses Sublime Text (proprietary evaluation copy). SSH and
console shells use nano. Existing panes keep their original environment.
Missing binaries leave Bash defaults alone until the owner installs them
in #47. This does not configure visudo.

`editor.bash` replaces the editor command that `tds`, `hds`, `tdl` and `hdl`
send to a pane. If an Omarchy update changes that text, the pane gets
Omarchy's command, and
[`zanmarchy verify`](../docs/apply.md#omarchys-layout-commands) reports it.
