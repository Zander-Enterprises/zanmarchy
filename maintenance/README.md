# Stability

```bash
maintenance/install   # this PC, this user; safe to re-run
tests/launcher        # logic tests: no windows, no keypresses
tests/keyboard-guard  # logic tests: fake USB devices, touches no real one
```

Everything is installed as real copies outside the repo, so moving the repo or
switching branches can't take a safeguard away. Re-run `maintenance/install`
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

## The dead keyboard after sleep

After waking from sleep, `ckb-next-daemon` 0.6.2 can fail to set up a Corsair
K95 RGB Platinum XT again. It logs `Couldn't get bragi device mode. Aborting`
every ~11 seconds and keeps holding the keyboard, so nothing typed gets through,
the lock screen password included. The lock screen looks broken but isn't:
`faillock` shows no attempts. Seen on 2026-12-16 (326 errors) and 2026-12-17
(3,300+ errors over 10 hours, until the keyboard was unplugged and replugged).
That error never appears while the keyboard works.

## What covers it

| Tool | What it does |
|---|---|
| `shell-watchdog` | Pings the shell every second. No answer for 8+ seconds: kills it so it relaunches. Starts a missing shell. If the session was locked, has the new shell lock it again. `shell-watchdog status` lists recoveries |
| `emergency-launcher` | Covers the seconds until then. Super+Space opens the normal menu and also checks the shell; no answer in 0.7s opens an app list in a terminal (foot + fzf), which needs nothing from the shell. Super+Ctrl+Alt+Space opens it any time |
| `login-guard` | Keeps logins working when `~/dotfiles` is moved, deleted or broken |
| `keyboard-guard` | Root service, installed only where ckb-next runs. When the Corsair driver logs two fatal errors within a minute, re-plugs the keyboard in software and restarts the driver. A third time within 10 minutes it stops the driver, so the keyboard types as a plain one without RGB or macros. `keyboard-guard status` lists what it did; `keyboard-guard remove` takes it out |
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
- `keyboard-guard` against the real failure: only its logic is tested, with a
  fake driver log and fake USB devices. The software re-plug (`authorized` 0 then
  1) was not run on the real keyboard.
- That the K95 types as a plain keyboard once `ckb-next-daemon` is stopped (the
  last step). Expected, since the kernel driver takes it back, but not tried.
