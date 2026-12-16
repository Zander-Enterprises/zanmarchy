# Stability

```bash
stability/install     # this PC, this user; safe to re-run
tests/launcher        # logic tests: no windows, no keypresses
```

Everything is installed as real copies outside the repo, so moving the repo or
switching branches can't take a safeguard away. Re-run `stability/install`
after changing anything here.

## The freeze

After waking and unlocking, the Omarchy shell can hang. It draws the menu, bar,
dock and lock screen, so Super+Space does nothing. Seen on 2026-12-16 at 07:36
and 16:39 on an NVIDIA desktop with Omarchy 4.5.0, quickshell 0.3.2.r7.g2b4501a
and Qt 6.12.0, both times right after an unlock. The first one's core dump has
the main thread inside `QQuickWindow::~QQuickWindow()`, waiting on a
`QWaitCondition`; most likely it is tearing down the lock screen. Omarchy
relaunches a shell that dies, not one that hangs, and `omarchy restart shell`
asks the hung process to quit.

## What covers it

| Tool | What it does |
|---|---|
| `shell-watchdog` | Pings the shell every second. No answer for 8+ seconds: kills it so it relaunches. Starts a missing shell. If the session was locked, has the new shell lock it again. `shell-watchdog status` lists recoveries |
| `emergency-launcher` | Covers the seconds until then. Super+Space opens the normal menu and also checks the shell; no answer in 0.7s opens an app list in a terminal (foot + fzf), which needs nothing from the shell. Super+Ctrl+Alt+Space opens it any time |
| `login-guard` | Keeps logins working when `~/dotfiles` is moved, deleted or broken |
| `update-safety-check` | Weekly report on whether `omarchy update` is safe. Installs nothing |

`hypr/super-space.lua` is loaded with `pcall` and replaces the normal binding as
its last step, so a mistake in it leaves Omarchy's own Super+Space in place.

## Not tested yet

- The emergency launcher from a real keypress during a freeze. An attempt with
  synthetic keys while a full-screen game was running did not open it, and the
  cause wasn't found (keys held in the game may have changed the combination).
  The same command started through Hyprland works.
- Taking the keyboard over a full-screen window (`take_focus`, `stay_focused`).
- The watchdog restoring the lock screen when the shell hangs while locked.
