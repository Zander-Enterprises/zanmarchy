# Computer use

Rook's computer use (Phase 9 in `docs/plans/zanmarchy.md`, decisions P-D23 and
P-D24). This page grows as the Phase 9 issues land.

## Test desktop

Every computer-use test runs on a desktop the test starts itself and throws
away: a headless Sway, and inside it a nested Hyprland. Keys sent there can't
reach the desktop you're using. Code: `tests/desktop/`. Its own test:
`tests/nested-desktop`.

### Running it

```sh
env -i HOME="$HOME" PATH=/usr/bin LANG=C.UTF-8 tests/desktop/harness run -- COMMAND [ARGS]
```

The `env -i` is required. The harness refuses to run when it inherits the
session's variables (below). It then:

1. re-runs itself walled off (`tests/pidns.sh`): PID 1 of PID, mount, network
   and IPC namespaces of its own, with the session variables cleared and the
   owner's runtime dir, buses and sockets hidden, a `/dev` without input,
   display or tty devices, every host file read-only, and a private `/tmp`
   and fake HOME. It can see and signal only
   what it started, everything it started ends with it, even on `kill -9`, and
   it never kills by name or pattern;
2. makes its own folder `/tmp/nested-desktop.XXXXXX`, with its own
   `XDG_RUNTIME_DIR`, `HOME` and XDG folders;
3. starts a sandbox (`bwrap`) with new user, PID, network, IPC and mount
   namespaces. The sandbox has `/usr`, `/etc`, a read-only `/sys`, the repo
   (read-only) and that folder. `/run`, `/tmp` and `/home` are empty, so the
   owner's runtime folder, Wayland and Hyprland sockets, session and system
   buses, and `seatd` aren't there. `/dev` has no `dri`, `input` or `tty0`–`ttyN`.
   `/` itself is read-only. `Hyprland --verify-config` 0.57.2 tries to create
   its event socket in `/`, and crashes if that succeeds;
4. checks inside the sandbox that it is isolated, and stops if it isn't;
5. starts its own session bus, then Sway with `WLR_BACKENDS=headless` and
   software rendering, then a nested Hyprland on Sway's Wayland socket with
   `HYPRLAND_NO_SD_VARS=1` and the config in `tests/desktop/hyprland.lua`
   (no XWayland, nothing from the owner's config);
6. opens the **target window** (`zanmarchy.target`, on workspace 2): a text
   field, a password field, a button that opens a dialog. All of them can be
   reached through AT-SPI. It writes what it received to
   `$NESTED_DESKTOP_DIR/target.json` (only the password's length);
7. opens the **canary** (`zanmarchy.canary`, focused on workspace 1). Any key,
   click, scroll or touch that reaches it fails the run;
8. runs `COMMAND` inside with `WAYLAND_DISPLAY`, `HYPRLAND_INSTANCE_SIGNATURE`
   and `DBUS_SESSION_BUS_ADDRESS` set to the nested desktop's, and
   `NESTED_DESKTOP_DIR` set to the folder;
9. stops everything and removes the folder. The sandbox's PID namespace ends
   with it, so nothing it started can outlive it.

`tests/desktop/type-into-target.py TEXT` types into the target's text field
through AT-SPI, the way Rook will. Other tests use it as an example.

Two more modes need no compositor: `harness sandbox-check [-- COMMAND]` starts
only the sandbox and proves it is isolated, and `harness verify-config` checks
the nested Hyprland config.

Exit codes: 0 ok, 1 `COMMAND` failed, 3 refused, 4 a program is missing,
5 the canary was hit or not shown, 6 global input was attempted, 7 the sandbox
isn't isolated, 8 the desktop didn't start.

### What it refuses

- **The owner's session.** If any of `WAYLAND_DISPLAY`, `WAYLAND_SOCKET`,
  `HYPRLAND_INSTANCE_SIGNATURE`, `HYPRLAND_CMD`, `SWAYSOCK`, `I3SOCK`,
  `DISPLAY`, `XAUTHORITY`, `DBUS_SESSION_BUS_ADDRESS`, `AT_SPI_BUS_ADDRESS`,
  `XDG_RUNTIME_DIR`, `XDG_SESSION_ID`, `XDG_SEAT`, `XDG_VTNR`,
  `XDG_SESSION_TYPE` or `YDOTOOL_SOCKET` is set, even empty, it exits 3 before
  it creates or starts anything. It also refuses to run as root.
- **Global input.** `ydotool` and `ydotoold` inside are stand-ins that log the
  attempt. `/dev/uinput` inside is a FIFO, and the harness logs every open of
  it from outside the sandbox. Either one fails the run with exit 6. The real
  `/dev/uinput` is not in the sandbox.
- **A missing canary.** If the canary isn't shown in the nested Hyprland
  before `COMMAND` runs, the run fails, so a canary that never appeared can't
  pass as clean.

### Setup

The owner installs Sway once: `sudo pacman -S --needed sway`. Everything else
(`bubblewrap`, `hyprland`, `python-gobject`, `gtk3`, `at-spi2-core`, `wtype`)
is already on Omarchy. Without Sway, `run` exits 4 and says so, and
`tests/nested-desktop` skips the desktop tests. With Sway it still skips them
unless run as `tests/nested-desktop --desktop`, which the owner decides.

`tests/nested-desktop` runs inside the same wall: on 2026-12-21 an older
version stubbed `mktemp`, `$work` came out empty, and `pkill -KILL -f ""`
killed every process the owner had. Now the harness uses `/usr/bin/mktemp` and
checks the folder's exact form, and neither script kills by pattern: only PIDs
they started and have not reaped, checked with `pid_ok` and `child_ok`. The wall is the protection;
`tests/no-wide-kills` is a second line that fails on the known patterns but
can't see through `eval` or a command built at run time.

### What wasn't tested

- **The desktop itself has not run yet**: it needs Sway and
  `tests/nested-desktop --desktop`, and the owner decides when. So these are written
  but not run: Sway and the nested Hyprland starting in the sandbox, the
  canary and target windows, AT-SPI typing, and the two end-to-end tests in
  `tests/nested-desktop`.
- **Whether the nested Hyprland starts with no `/dev/dri` at all.** Its
  Wayland backend may want a render node for buffers, and the issue asks for
  software rendering. If it won't start, the next things to try are binding
  only `/dev/dri/renderD*` (a render node can't set modes or take the seat)
  or, as the plan says, a VM.
- A GPU-backed headless output.
- Whether reading `/sys` (read-only) is needed; it is bound in case Hyprland
  or Mesa needs it.

What did run: the refusal tests, the sandbox's isolation check (and that the
same check fails when run outside the sandbox), the `ydotool` and
`/dev/uinput` guards, `Hyprland --verify-config` on the nested config inside
the sandbox, that repeated runs leave no folder or process, and that a run
stopped with INT, TERM or KILL leaves none either, all inside the test's own
PID namespace.
