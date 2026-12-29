# Stability

```bash
maintenance/install   # print owner steps only
tests/maintenance     # isolated file, permission and service checks
tests/launcher        # logic tests: no windows, no keypresses
tests/keyboard-guard  # logic tests: fake USB devices, touches no real one
tests/no-wide-kills   # static: no wide kills, session commands or unguarded deletes
tests/crash-log       # logic tests: fake sysfs and systemctl, reads no real pstore
```

On a fresh Omarchy desktop or laptop, `zanmarchy plan` previews
`config/apply.d/maintenance`. Apply writes real user files for the watchdog,
launcher, crash reporter and weekly safety check. The Hyprland module loads the
launcher. Its standalone installer only copies files. Neither step reloads
Hyprland or activates a service. The [pilot sheet](../docs/laptop-pilot.md)
covers linked installations.

`maintenance/install` now prints the separate owner steps. Review the package
list and previous unit state before enabling anything. Only a running
ckb-next daemon gets the optional keyboard service instructions. Review boot
and lockup settings separately with `./maintenance/bin/crash-log commands`.
File rollback cannot undo system changes or service activation. Leave them
until after the rollback rehearsal. Login Guard remains a separate owner step.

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

It happened again on 2026-12-20, from 12:16 to 18:37 and from 20:04 to 20:28,
while keyboard-guard was not installed. The same daemon process ran throughout;
each time the keyboard came back, it was the daemon's own reconnect on a later
wake (`System has woken from sleep`, then `Setup finished`). So setting the
keyboard up again can work; it fails only some of the time, right after a wake.
That is why there is no separate "restart ckb-next on every resume" unit: it
would run at the same moment as the daemon's own reconnect, which is the step
that fails. keyboard-guard restarts the driver only once the failure shows, about
20 seconds after the wake at the daemon's rate of one error every 11 seconds,
and re-plugs the keyboard first.

USB runtime autosuspend is already off for the keyboard (`power/control` is `on`
on the PC with it). The udev rule keeps it that way, so it is a guard against a
power tool changing it, not the fix.

## A crash log across hard resets

Three times (2026-12-14, 15 and 16) the PC stopped with no shutdown and no kernel
message, because the kernel log lives in memory until it is written to disk.
pstore keeps the last part of it in firmware storage instead. On the desktop the
kernel has the EFI backend built in but off (`efi_pstore.pstore_disable=Y`),
`systemd-pstore.service` is disabled, and nothing has been saved. ramoops needs
memory set aside at boot and keeps it only across a warm reset; pstore-blk needs
a spare partition. EFI needs neither.

`crash-log status` says whether it is on; `crash-log list` shows saved logs;
`crash-log commands` prints the owner's sudo steps and their undo. They add one
kernel parameter through a Limine drop-in (`boot/zanmarchy-pstore.conf`), so
`login-guard status` comes before and after. A panic then leaves a log. A hang
leaves one only if lockups are made to panic, the optional last step
(`sysctl/90-zanmarchy-lockup-panic.conf`), which turns a lockup the kernel might
have survived into a stop. A power loss leaves nothing either way.

## What covers it

| Tool | What it does |
|---|---|
| `shell-watchdog` | Pings the shell every second. No answer for 8+ seconds: kills it so it relaunches. Starts a missing shell. If the session was locked, has the new shell lock it again. `shell-watchdog status` lists recoveries |
| `emergency-launcher` | Covers the seconds until then. Super+Space opens the normal menu and also checks the shell; no answer in 0.7s opens an app list in a terminal (foot + fzf), which needs nothing from the shell. Super+Ctrl+Alt+Space opens it any time |
| `login-guard` | Repairs linked dotfiles or a verified Zanmarchy Hyprland module. See the [laptop pilot](../docs/login.md#laptop-pilot) before installing |
| `keyboard-guard` | Root service, installed only where ckb-next runs. When the Corsair driver logs two fatal errors within a minute, re-plugs the keyboard in software (the K95, `1b1c:1b89`, only; no other Corsair device) and restarts the driver. If the keyboard won't switch back on, it retries five times, then logs an error and sends a critical desktop notification to replug it by hand (given 5 seconds, so a stuck notification daemon can't stall it). If the guard is stopped, restarted or removed mid-re-plug, it switches the keyboard back on before it exits. A third time within 10 minutes it stops the driver, so the keyboard types as a plain one without RGB or macros. `keyboard-guard status` lists what it did; `keyboard-guard remove` takes it out |
| `udev/90-zanmarchy-corsair-power.rules` | Installed and removed with keyboard-guard. Keeps USB autosuspend off for the K95 (`1b1c:1b89`) |
| `crash-log` | Reports whether a kernel log survives a hard reset, lists saved logs, prints the owner's steps. Changes nothing |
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
- The udev rule on the real keyboard: `udevadm verify` passes and the tests read
  it, but it has not been loaded by udev.
- pstore on the real PC: that `efi_pstore.pstore_disable=0` turns the backend on
  with this firmware, that a panic writes a record, and that
  `systemd-pstore.service` moves it. No panic was caused to find out.
- Whether an oops, and not only a panic, is saved.
- The retry and the desktop notification when the keyboard can't be switched
  back on: tested with a fake USB tree and stand-ins for `runuser`, never on
  the real keyboard or desktop.
