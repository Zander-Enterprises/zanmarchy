# apps

The app list, split into **user apps** (things you open) and **system apps** (the OS's own
plumbing: drivers, desktop, terminal and dev tools). Also intentional exclusions and the
default app for each role (browser, editor, terminal, file manager).

`zanmarchy apps plan [--profile laptop|desktop|headless] [--json]` compares
`manifest` with `pacman -Qq`. It detects the profile when omitted. Each row
lists a package, class, source, profiles and an optional reason separated
by whitespace. Use `all` or comma-separated profiles. Keep `repo` and `aur`
rows in sync with `packages` and `aur` for the audit and legacy sync tool.
Use `excluded` with a reason for deliberate omissions, including the Notion
web app. The security audit accepts an excluded package that is installed.
Hardware globs in `ignore` win. Unlisted packages are left alone.
JSON returns `data.profile` and `data.apps` with package, class, source,
status (present, missing or excluded) and reason.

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
Omarchy's command. `zanmarchy verify` (#42) will report that.
