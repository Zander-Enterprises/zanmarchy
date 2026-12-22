# Omarchy shell hangs after unlock (#10)

**Not attempted here on 2026-12-21.** The owner's desktop was in use and
neither a VM nor a spare session was available. Zero cycles ran. Whether
the current packages still exhibit the hang is unknown.

## Evidence and versions

[The incident notes](../maintenance/README.md#the-freeze) record two hangs
on an NVIDIA desktop on 2026-12-16, at 07:36 and 16:39. Both followed wake
and unlock. The normal Super+Space menu stopped responding. Failure to type
a password *before* unlocking is a separate keyboard problem.

| Component | Recorded on Dec 16 | Installed Dec 21 (package query only) |
|---|---|---|
| Omarchy | 4.5.0 | 4.5.0-3 |
| quickshell | 0.3.2.r7.g2b4501a | 0.3.2.r7.g2b4501a-1 |
| qt6-base | Qt 6.12.0 | 6.12.0-3 |
| qt6-declarative | Qt 6.12.0 | 6.12.0-2 |
| hyprland | unknown | 0.56.2-4 |
| nvidia-utils | unknown | 615.78.08-1 |
| linux-omarchy | unknown | 7.2.15-1 |

Later on Dec 21 the desktop was updated to Omarchy 4.6.1-1, quickshell
0.3.2.r7.g2b4501a-15, qt6-base and qt6-declarative 6.12.1-1, Hyprland
0.57.2-12.1, nvidia-utils 620.85.02-2 and linux-omarchy 1:7.3.10-4. The hang
has not been re-tested on these.

The first incident's main thread was waiting during window destruction.
Selected frames from Dec 16 Quickshell crash metadata, innermost first,
with intervening frames omitted:

- `pthread_cond_wait`
- `QWaitCondition::wait(QMutex*, QDeadlineTimer)`
- `QQuickWindow::~QQuickWindow()`
- `QObject::event(QEvent*)`

The timing suggests lock screen teardown. The stack identifies neither
the window nor what prevented the wait from ending. Never attach a core
or raw logs. Share only sanitized function names from the stack.

## Planned reproduction

Use only an isolated test desktop with no work open. Never send input to
a desktop in use. Stop if the target session is uncertain.

- **VM:** Use a disposable Omarchy guest, take a snapshot, then sign in
  to its default Hyprland session. Turn on the viewer's keyboard grab,
  or run the VM on a machine nobody is using. Use the guest menu to lock
  so a host shortcut cannot lock the host. A virtual GPU may never reproduce the
  NVIDIA failure. Suspend only the guest, and skip the sleep series if
  guest suspend is unavailable.
- **Spare session:** Use an unused Omarchy session on an idle NVIDIA
  test machine. Stay at the machine throughout. Check `loginctl list-sessions`
  before testing. Suspend affects all sessions, and switching consoles on
  NVIDIA can too. If any other graphical session is logged in, even if idle,
  skip the suspend series and test lock/unlock only. Do the same if unsure.

For each target, run the following manually:

1. Record GPU type, watchdog presence and package versions with
   `pacman -Q omarchy quickshell qt6-base qt6-declarative hyprland nvidia-utils linux-omarchy`.
   Note missing packages. Wait 60 seconds after login. Before the first
   cycle, confirm Super+Space opens the normal menu on the test desktop.
   In a VM, stop if the host's menu opens or the guest's menu fails to
   open. Dismiss the test menu.
2. Select Lock in the system menu. Wait 10 seconds at the lock screen,
   then unlock normally. Immediately press Super+Space once. Check whether
   the normal menu opens and whether the bar responds to a click.
3. Observe for 15 seconds. Record time, cycle, menu type (normal, emergency
   or absent), bar response and seconds to recovery. If installed, check
   `shell-watchdog status` for a matching recovery. A fallback app list
   can mask a hung shell. Stop on a suspected hang and preserve the timing.
4. Otherwise dismiss any menu and repeat steps 2–3 for 20 cycles total.
   If safe under the rules above, run 20 more cycles using Suspend
   instead of Lock. Wake after 10 seconds and verify the lock screen appears before unlocking.
   Stop that series if suspend does not lock.

| Target | Series | Hangs / completed cycles | Reason if skipped or stopped |
|---|---|---|---|
| VM | Lock | | |
| VM | Suspend | | |
| Spare session | Lock | | |
| Spare session | Suspend | | |

Keep the [watchdog](../maintenance/bin/shell-watchdog) until a released
fix is confirmed on affected hardware. It replaces an unresponsive shell
after at least eight seconds of failed checks. Recovery is still a failure
for this test.

## Upstream report for Omarchy

**Draft, not filed.** The owner reviews the text before it is posted.

No network access was used. Add the public issue link here after filing.
Start with Omarchy because the only known trigger involves its shell and
unlock flow. There is no standalone Quickshell or Qt reproducer yet.

### Shell stops responding immediately after wake and unlock on NVIDIA

On 2026-12-16 the shell hung twice immediately after unlocking following
wake on an NVIDIA desktop running Omarchy 4.5.0, Quickshell
0.3.2.r7.g2b4501a and Qt 6.12.0.

NVIDIA driver and kernel (current, not recorded on Dec 16) are
`nvidia-utils 615.78.08-1` and `linux-omarchy 7.2.15-1`.

Use an idle NVIDIA test machine. Check `loginctl list-sessions` first.
If another graphical session is logged in, test lock/unlock only.
Otherwise, suspend, wake to the lock screen, unlock and immediately press Super+Space. The normal menu should open.
In both incidents it did nothing. The failure is intermittent and we
have no controlled repeat count or retest on current packages.

During the first hang the main thread was in
`QQuickWindow::~QQuickWindow()`, waiting in `QWaitCondition::wait` and
`pthread_cond_wait`. Could you help identify which window is destroyed
on unlock and how to isolate that sequence in Quickshell? Lock screen
teardown is a hypothesis. A local watchdog replaces the hung shell,
which can make the symptom disappear after several seconds.
