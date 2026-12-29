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
rows in sync with `packages` and `aur` for the audit.
Use `excluded` with a reason for deliberate omissions, including the Notion
web app. The security audit accepts an excluded package that is installed.
Hardware globs in `ignore` win. Unlisted packages are left alone: taking a
row out never uninstalls anything.
JSON returns `data.profile` and `data.apps` with package, class, source,
status (present, missing or excluded), reason and a suggested `folder` for
user-visible files. Excluded packages have a null folder. See [home folders](../docs/home.md).

## Installation

`zanmarchy apps plan --profile laptop` reads the inventory without starting a
tool manager. Use `desktop` or `headless` for the other profiles. Headless
selects common and server rows. A headless PC refuses a desktop installation.

`zanmarchy apps install --profile laptop` can download and run missing
**per-user tools**. Review the checkout and plan first. It validates the whole
manifest before starting any installer. Keep `apps/manifest` and
the two files under `config/mise/` in sync. Desktop profiles get GitHub CLI and
Codex from packages. The headless profile uses mise for both. Claude Code uses
the package list on every profile. A release marked `latest` is only for
initial installation. Existing versions are left alone.

| Source | Action on explicit install |
|---|---|
| `repo`, `aur` | Print the owner’s pacman and yay commands for missing packages |
| `mise` | Install the selected version with mise |
| `rustup` | Add the pinned toolchains with rustfmt and clippy. Keep the existing default |
| `godot` | Check the official archive against the published SHA-512 list and extract the executable under `~/Tools/Godot/<version>` on x86-64 |
| `cargo`, `npm` | Install a named CLI under `~/.local` |
| `venv` | Install a Python CLI into `~/Tools/<name>/.venv` |

The last three CLI managers expect simple package names matching the executable.
For a missing prerequisite, check the pending note. Only selected packages
appear in the owner commands. Repeat the same install once the manager is
available. A failed installer stops further tool installation. Completed tools,
owner commands and login reminders are still reported. File rollback only covers `apply`.
Use `--json` for `data.commands`, `data.notes`, `data.profile` and `data.login_checks`.

Zanmarchy never runs sudo, yay or a removal command. The package list
and AUR list remain inputs to the security audit. The retired `apps-sync`
helper is no longer distributed. Existing copies stay where they are.

- Check `login-guard status` before changes to the login or graphics stack
  and `hyprctl configerrors` afterward.
- Steam needs the appropriate 32-bit driver. The command is shown only for a
  recognized card. Use `~/Games/Steam` for the library.
- Sunshine re-triggers input rules. Save work before installing it.
- The Ollama add-on follows the detected GPU. Resolve has its own command
  because the owner supplies the ZIP and OpenCL driver.
- Trilium needs `electron45-bin`. Keep it in both the manifest and the AUR
  inventory until Trilium changes its dependency. Keep `nautilus-megasync` by
  owner choice. MakeHuman 2 remains a manual Python environment.

## Launchers

`zanmarchy apply` installs `launchers/` and its icons on PCs with a screen, as
listed in [`config/apply.d/launchers`](../config/apply.d/launchers). A launcher
or icon that is already there is never replaced, and one you remove stays removed.
One you removed before the first `apply` is installed once, since apply never saw
it. To get one back, copy it from `launchers/`.

Every address here is a service's general one, so nothing needs filling in. To
open your own page, edit the installed copy in `~/.local/share/applications/`;
apply leaves it. Keep personal launchers out of the repository. `tests/apps` fails on any command it doesn't
list, so a new launcher needs a line there and one in the manifest. One that is
dropped from `launchers/` loses its manifest line too, or `apply` stops.

### Launcher review (#56)

All 21 launchers and 13 bundled icons in this revision can ship. The eight
other icons are provided by the system. None needs a private URL.

| Launchers | Reason |
|---|---|
| Claude Code, Docker | Local terminal commands. Claude starts in `~/Documents/Projects` |
| Discord, GDrive, Github PRs, Github Repos, Gmail, Google Contacts, Google Messages, Purelymail, Tailscale, WhatsApp | The browser session selects the account. No account identifier appears in the URL |
| Claude Web, Google, Google Maps, MegaWeb, Notion, Spotify, Vercel, YouTube | General service or sign-in pages |
| Zoom | Passes a URL supplied at launch to Omarchy’s handler |

The bundled images show product logos. Review all fields and images after
changes. From `apps/`, regenerate `launchers.sha256` with
`sha256sum -- launchers/*.desktop launchers/icons/* | LC_ALL=C sort >launchers.sha256`.
`tests/apps` checks the file list, contents and allowed commands.

## Editor

`zanmarchy apply` adds this line once, immediately after Omarchy's
`rc` source line in `~/.bashrc`. It leaves a missing anchor alone.
[`docs/apply.md`](../docs/apply.md#who-owns-a-file) has the full rule.

```bash
[[ -r "$HOME/.config/bash/zanmarchy/editor.bash" ]] && source "$HOME/.config/bash/zanmarchy/editor.bash" || : # zanmarchy:editor
```

The desktop uses Sublime Text (proprietary evaluation copy). SSH and
console shells use nano. Existing panes keep their original environment.
Missing binaries leave Bash defaults alone until the owner installs them. This does not configure visudo.

`editor.bash` replaces the editor command that `tds`, `hds`, `tdl` and `hdl`
send to a pane. If an Omarchy update changes that text, the pane gets
Omarchy's command, and
[`zanmarchy verify`](../docs/apply.md#omarchys-layout-commands) reports it.
