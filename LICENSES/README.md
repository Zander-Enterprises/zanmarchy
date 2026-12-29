# Third-party work in this repository

Publishing hands this work to others, so each author's notice has to go with it
(issue #78). This list is not Zanmarchy's own licence, which the owner has not
chosen yet (#91).

In the last column, a name is a file in this folder, `missing` is a licence text
still to be added, and `unknown` is a source or terms still to be found. Both
`missing` and `unknown` must be settled before the repository goes public.

| Work | Where it is here | Source and version | Licence | Text |
|---|---|---|---|---|
| Geist and Geist Mono fonts | `rook/app/src/lib/tokens/fonts/`, `rook/design/assets/` | github.com/vercel/geist-font; Geist 1.800, Geist Mono 1.701 | SIL Open Font License 1.1 | `Geist-OFL-1.1.txt` |
| Omarchy | the files listed below | Omarchy's shipped files; the version each was copied from is not recorded | MIT, according to #78 | missing |
| Product logos | `apps/launchers/icons/` | unknown | unknown; logos are usually trademarks too | unknown |

## Omarchy's licence text

The text with Omarchy's copyright notice was not found among Omarchy's installed
files, so it is not here. Take the `LICENSE` file from Omarchy's own repository,
github.com/basecamp/omarchy, and add it to this folder unchanged. Other Omarchy
add-ons have licence files of their own, which do not stand in for it.

## Files that come from Omarchy

Some are unchanged and some are edited.

- `config/alacritty/alacritty.toml`, `config/foot/foot.ini`,
  `config/ghostty/config`, `config/git/config`, `config/starship.toml`
- `config/hypr/`: `.luarc.json`, `hyprsunset.conf`, `xdph.conf`
- `config/hypr/zanmarchy/`: `autostart.lua`, `bindings.lua`, `input.lua`, `looknfeel.lua`
- `config/omarchy/shell.json`, `config/omarchy/extensions/omarchy-menu.jsonc`
- `config/omarchy/branding/about.txt`, which is Omarchy's logo drawn in text
- `config/omarchy/hooks/`: every `*.sample` file, and in `post-update.d/` the
  `setup-agent.hook`, `setup-fingerprint.hook` and `install-voxtype.hook`
  invitations
- `config/omarchy/plugins/zan.idle/`, cloned from the `omarchy.idle` plugin
- `config/xdg-desktop-portal/hyprland-portals.conf`
- `apps/launchers/`: `Discord.desktop`, `Google Contacts.desktop`,
  `Google Maps.desktop`, `Google Messages.desktop`, `WhatsApp.desktop`,
  `YouTube.desktop`, `Zoom.desktop`
- The shell functions that `tests/editor` copies to test against

## Not listed

- **disktree:** the repository holds none of its code, only the name of its
  package in the app list.
- **Rook's icons and marks:** drawn for Rook; `rook/design/` records how.
- **Packages:** what `package.json`, `Cargo.toml` and the app list name is not
  stored in the repository. A built Rook does contain its packages, so a release
  of the built program needs their notices too; they are not collected here.
