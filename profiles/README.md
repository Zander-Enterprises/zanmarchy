# Profiles

`zanmarchy profile` reports the role and its reasons without installing anything.
With `--json`, the [standard envelope](../docs/apply.md) contains
`data.profile` and `data.reasons` (a list of strings). Machine names play no part.

| Detected role | Rule | Files selected by [profiles](../config/apply.d/profiles) |
|---|---|---|
| headless | No display evidence, even with a battery | None. No Hyprland, Omarchy shell, terminal or other desktop files |
| laptop | Display and system battery | Seed Omarchy shell.toml and the Alacritty, Ghostty and foot configs if missing |
| desktop | Display without a system battery | Same seeds as laptop. The imports need no separate desktop variant yet |

A display requires an installed graphical session, identified by a `*.desktop`
file in `/usr/share/wayland-sessions` or `/usr/share/xsessions`. A closed lid,
a disconnected monitor and the current login do not affect detection. DRM
connectors appear in the reasons. A server with a VGA connector and no
installed graphical session is headless.

When available on PATH, `omarchy-battery-present`, `omarchy-hw-touchpad` and
`omarchy-hw-nvidia` provide positive evidence. Sysfs also identifies power
supplies of type Battery (excluding Device scope and present=0), input names
containing touchpad or trackpad, and DRM card vendors. Touchpad and GPU are
informational. Fixtures set `ZANMARCHY_SYSFS` (default `/sys`) and
`ZANMARCHY_SESSION_DIR` (default `/usr/share`) and control PATH.

## Overrides

Put exactly one line containing `laptop`, `desktop` or `headless` in
`~/.config/zanmarchy/profile` to replace the detected role. The file must be a
readable regular file. Invalid entries and symlinks fail resolution.
Remove the file to restore detection.

The engine hook `zm_detect_profile` prints just the resolved profile name and
a newline to stdout on success and returns zero. On a bad override it returns
nonzero, writes the reason to stderr and leaves stdout empty.

[Precedence](../docs/apply.md#precedence) runs from Omarchy defaults through
shared Zanmarchy settings, the profile, machine overrides and finally the
user's changes. A named profile beats an `all` entry for the same destination.
The role selector is separate from whole-file overrides under
`~/.config/zanmarchy/override/`.

The `tests/apply` case proving that a machine override file (layer 4) beats a
laptop-only entry (layer 3) needs the engine from #130. It lands with whichever
of #129 and #130 merges second.

## Verification

`tests/profiles` checks detection on fake sysfs data in a fake HOME, with and
without the Omarchy helpers on PATH, and checks that headless selects no desktop file.
Bubblewrap could not start in the review sandbox, so the test suites and
privacy check were not run for this revision. ShellCheck was unavailable.
Detection was not tested on a real PC or against real sysfs. Installation and
login were also untested. On an authorized pilot
laptop only, run `login-guard status` before trying changes and
`hyprctl configerrors` afterwards.
