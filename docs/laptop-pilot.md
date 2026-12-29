# Laptop migration rehearsal (#57)

**Rollback after a confirmed pilot write** — From the reviewed checkout run
`./bin/zanmarchy rollback`. This undoes the newest outstanding run. Match the
run to the backup path recorded below first. If there is any doubt, use the
exact `bash …/restore.sh` command that apply printed for that run. Never undo a
previous installation because a preview, refusal or second apply made no changes.

**Owner approval required.** The shipped CLI can exchange the link with
`--replace-links`. Approval for isolated testing covers no live changes.
Do not apply the rest of a plan that leaves the linked desktop behind.
Keep `~/dotfiles` where it is and Login Guard enabled at every step.
If `~/.config` itself is a link, stop. The guard cannot install its units
through a linked parent. This pilot covers a linked `~/.config/hypr` only.

## What can be rehearsed now

From the repository root on an Omarchy development machine, run these checks
one at a time. Each test enters its own wall with a temporary home.

```bash
tests/walled --check
tests/login-guard
tests/hypr
tests/maintenance
tests/laptop-pilot
```

The laptop fixture starts with an Omarchy loader behind a dotfiles link,
personal additions and a local display file. It checks that the shipping CLI
keeps the link by default and exchanges it with `--replace-links` in the fake home.
Its loader represents a machine whose conflicting legacy settings have already
been reconciled. The fixture checks plan, apply, verify, a second apply, undo
and reapply. It compares the original dotfiles and guard files after each
transition. Commands for the live session and service manager are stand-ins.
A fixture pass does not establish login, hardware or service behavior.

## Review record

Independent static review of `78dd23e7` found risks in recovery, rollback and
activation. A second review of the changes below cleared the source for
isolated rehearsal. This review covers code and fixtures. Full branch and
independent condition coverage remain unverified.

| Risk | Safeguard and evidence |
|---|---|
| A previous installation or another session appears healthy | `tests/login-guard` checks both journal run IDs, a fresh load marker and a matching Hyprland instance. |
| An upgrade writes the guard through a directory link | `tests/login-guard` checks parent links, leaf links and failed writes. |
| Rollback removes commands needed by an active loader | `tests/hypr` exercises a rebuilt loader and a relinked parent before removing helpers. |
| Two sets of bindings load or the default shortcuts stop working | `tests/hypr` checks overlapping shortcuts, linked settings, missing commands and the app mapping. |
| An ordinary apply switches the desktop | `tests/laptop-pilot` verifies that the default plan keeps the link. `tests/apply` checks the write path. |
| Installing stability tools changes a running desktop | `tests/maintenance` checks the unprivileged files and detects service, package and reload commands. |

## Before a real switch

Review the candidate and outstanding issues. Confirm the guard upgrade (#46)
and reconcile any local shortcut conflicts (#49) before considering a switch.
The owner must approve the pilot separately. Never use test code to switch a PC.

The following is the **future owner procedure on the pilot laptop only**.
Make a separate private backup of machine changes first. Do not paste diffs,
personal paths, IDs or settings into an issue. Stop on any unexpected result.
Keep the current session open and confirm that a text console is available.

### 1. Establish the baseline

```bash
cd ~/Documents/Projects/zanmarchy
git remote -v
git status --short --branch
git rev-parse HEAD
git -C ~/dotfiles status --short
readlink -e ~/.config/hypr
login-guard status
hyprctl configerrors
./bin/zanmarchy doctor
```

Require the approved Forgejo revision, a clean Zanmarchy checkout, the expected
link target, a working guard with a recovery copy and no compositor errors.
Record the existing dotfiles status privately for comparison. Preserve existing
local edits. Resolve any outstanding recovery problems before proceeding.

Follow the [owner guard upgrade](login.md#laptop-pilot) as a separate step on
the reviewed revision. Check the installed copy and the timer directly. The
short command on the laptop may still point to the old dotfiles script.

```bash
./maintenance/bin/login-guard status
~/.local/lib/login-guard/login-guard status
systemctl --user is-active login-guard.timer
hyprctl configerrors
```

Expect installed, up to date, a good legacy copy, an active timer and no errors.

### 2. Read the whole plan

```bash
./bin/zanmarchy plan --profile laptop --replace-links
```

Review every replacement and every file left alone. Require the expected
Hyprland folder exchange, a complete module, usable shortcut helpers, one
marked loader line and preservation of the display layout and personal Lua.
Stop if the loader would remain inactive, the module is private or the guard
would lose protection. Check custom workspace keys, Super+Space, autostart and
window rules for overlap. Preserve local choices before resolving duplicates.

This is the configuration rehearsal. Defer packages and agents to #66.
If the plan would change agent files or replace their links, stop. The normal
apply path can include agent rules when private values are available.
Do not enable services, run printed system commands or change the boot path.

**Stop until the owner authorizes the switch.** The steps below require a separately approved
candidate that has passed both checkpoints above.

### 3. Apply once and prove recovery

Immediately before any write, repeat the guard and compositor checks from
step 1. Allow only one operator and one run at a time.

```bash
./bin/zanmarchy apply --profile laptop --replace-links
```

Record the backup directory and exact undo command immediately. If apply stops
partway, keep the session open and follow its recovery message. Check the
following after **each** apply, including the second and final ones.

```bash
./bin/zanmarchy verify
test -d ~/.config/hypr && test ! -L ~/.config/hypr
grep -Fxc 'require("hypr.zanmarchy.init") -- zanmarchy:apply' ~/.config/hypr/hyprland.lua
hyprctl configerrors
~/.local/lib/login-guard/login-guard status
systemctl --user is-active login-guard.timer
git -C ~/dotfiles status --short
```

Require zero differences, a real directory, exactly one marked line, no errors,
an active timer and the same dotfiles status as at baseline. Allow a timer cycle
for the active desktop to load the new module. Require `module     enabled`
and `good copy  yes (Zanmarchy)` before relying on recovery. If either is
missing, stop. Do not log out. A missing instance marker or failed reload
prevents a fresh recovery copy.

### 4. Repeat, then rehearse rollback

Run the identical apply command in step 3 and repeat its checks. Expect
`Nothing to do` and no new backup. A new backup changes the rollback target.
Stop and inspect it before undoing anything.

For the confirmed pilot run, execute the rollback at the top of this sheet.
Check for the expected restored link, the legacy recovery copy and a clean
session immediately afterwards.

```bash
readlink -e ~/.config/hypr
git -C ~/dotfiles status --short
hyprctl configerrors
~/.local/lib/login-guard/login-guard status
systemctl --user is-active login-guard.timer
```

Compare with step 1. A kept file or unfinished rollback needs review. If the
loader was rebuilt, the undo may stop to keep the active shortcuts usable.
Inspect the backed-up loader. Only after deciding to restore it, use the exact
`--put-back-hyprland` command printed for this run. It keeps the current file
beside the restored one. Check login health, then retry that same rollback.

### 5. Reapply and decide on login

Repeat steps 2 and 3 after a clean rollback. Record the new backup. Only the
owner chooses when to log out and back in. After that login repeat step 3's
checks and test the workspace keys, launcher and local displays. Hold #66
until the configuration and rollback are proven. Other PCs and retirement
of dotfiles require a separate decision (#79).

## Result sheet

Keep the full backup path, undo command and baseline locally. Record results
for #57 without personal content. Open a separate issue for each surprise.

| Check | Expected | Laptop result |
|---|---|---|
| Revision and baseline | Approved revision, known link, edits preserved | Pending |
| Installed guard | Current, active, good legacy copy | Pending |
| Plan | Reviewed links and files, no agent changes | Pending |
| First apply | Backup and undo recorded, verify clean | Pending |
| Recovery | One marker, current good copy, no errors | Pending |
| Second apply | No writes or new backup | Pending |
| Rollback | Original link, guard healthy, no differences from baseline | Pending |
| Reapply | New backup, verify and recovery clean | Pending |
| Owner login | Session, shortcuts and displays work | Pending |
| Untried checks and follow-up issues | Recorded separately | Pending |
