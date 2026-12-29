# Why login failed on 2026-11-24

Moving `~/dotfiles` broke the link at `~/.config/hypr`, so Hyprland
could neither read its config nor create a new one and crashed at each login.

The old installer (`os/omarchy/legacy-install.sh:26–44`) made that link
point to the full path `~/dotfiles/.config/hypr`. The move left the link
in place, so each retry hit the same problem.

## From the login screen to the crash

1. The journal shows that SDDM chose
   `/usr/local/share/wayland-sessions/omarchy.desktop` and ran
   `/usr/share/sddm/scripts/wayland-session`. That script runs the login
   shell, then runs `uwsm start -g -1 -e -D Hyprland hyprland.desktop`.
   Each shell has its own rules. Bash reads the first file it can open
   from `~/.bash_profile`, `~/.bash_login` and `~/.profile`, in that order.
   We don't know which ran that day.
2. uwsm sets up the user environment and starts Hyprland through the
   wayland-wm service. The journal shows it read
   `/usr/share/uwsm/env.d/10-omarchy`. See `man uwsm` for optional files
   such as `~/.config/uwsm/env`, per-compositor `env-*` files and their
   drop-in folders. The old installer linked none of these or the shell
   profiles. The installed `/usr/share/wayland-sessions/hyprland.desktop`
   runs `/usr/bin/start-hyprland`. If it was the same then, the command
   gave no config path.
3. At 08:49:07 local time the user compositor (PID 1194) reached
   ConfigManager. Its last messages included these lines, with home shortened.

   ```text
   DEBUG ]: [cfg] Regular config at ~/.config/hypr/hyprland.lua
   ERR ]: Couldn't create config home directory (File exists): ~/.config/hypr
   CRIT ]: [cfg] Couldn't generate default config: Config could not be generated.
   ```

   In that same second, systemd-coredump logged SIGSEGV for PID 1194
   and wayland-wm failed with result 'protocol'. Hyprland failed to make
   a default config six times from 08:49:07 through 08:56:19.

[Login Guard](desktop.md#login-guard) records the move. The broken link
best explains the crash loop because the test below gave the same
directory error. The journal shows neither the link target nor the exact
step that caused SIGSEGV.

## Other crashes in the same half hour

These crashes remain unexplained. At 08:48:29, before the first failed
login, the running user session's Hyprland hit SIGSEGV next to NVRM
lines saying “Ran out of a critical resource”. The user's Hyprland
crashed four more times from 09:00:40 to 09:01:02 (two SIGSEGV and two
SIGABRT).

The login screen's Hyprland also hit SIGSEGV six times between user
crashes. It reads its own `/usr/share/sddm/hyprland.lua` and does not
read the user's home folder. Match process IDs to tell the two apart
when checking the journal with
`journalctl --since '2026-11-24 08:40' --until '2026-11-24 09:10' --no-hostname`.

## What to protect in #46

Only the broken link to the whole folder fits the recorded directory
error. **Tested** means a config check or a folder check. No test showed
that one missing file alone crashes a real login.

* **Tested** — `~/.config/hypr` must lead to a folder Hyprland can open.
  A broken link blocked both the config check and `mkdir`.
* **Tested** — Keep `hyprland.lua` complete. A missing file failed with
  `-c`. A file cut off at `require(` failed too. An empty file passed
  but loaded none of the setup.
* **Assumption** — If only `hyprland.lua` is missing and the folder is
  writable, Hyprland may create a default file on a normal start.
* **Tested** — The check failed when any one of these files was missing
  from the same folder.
  * **Tested** — `monitors.lua` (keep the machine's copy, absent from the repo)
  * **Tested** — `workspaces.lua`
  * **Tested** — `input.lua`
  * **Tested** — `bindings.lua`
  * **Tested** — `looknfeel.lua`
  * **Tested** — `autostart.lua`

The legacy `hyprland.lua` loads the system bootstrap and defaults,
then asks for those six modules. Omarchy's `default/hypr/bootstrap.lua`
looks in local state first, then user config, then system defaults.
Another copy of a module could change the result.

## What might only look wrong after login

**Tested** — Breaking each of the other 32 links one at a time still
let the config pass. Omarchy's `default/hypr/omarchy.lua:28` treats
the current theme as optional. The last launcher override uses `pcall`.

**Assumption** — The shell, terminal, fonts or wallpaper may look
different. Apps, services or helpers may fail to start. We tested no
real login, VM, session, service or app.

## Real-file recovery

A broken link once made the entire desktop configuration inaccessible. On a
fresh Omarchy installation, apply keeps the main loader in place and adds
`require("hypr.zanmarchy.init") -- zanmarchy:apply`. That line and a public
folder entry in the apply journal identify an active installation (#46, #49).
The installed guard is separate from the checkout and from `zanmarchy install`.

On a clean `hyprctl configerrors` result, the new guard saves just the six shared
Lua files under `~/.local/state/login-guard/zanmarchy/<folder hash>/`. It checks
their names, contents and modes against the journal before publishing the copy.
Keep the guard's file list in sync with the manifest. A private journal entry,
a changed public file or a failed check cannot produce a new recovery copy.
The legacy guard path continues to protect the linked dotfiles checkout separately.

Before login, the guard can restore missing or empty shared files for the
journaled version, even if the whole Hyprland folder disappeared. It rebuilds a
lost or empty loader from the shipped Omarchy loader and the marked line.
Missing required Omarchy files come from Omarchy. An existing monitor file,
even an empty one, stays as it is. The guard never backs up the personal
loader, monitor layout or private override on this path. Keep a separate
private backup for those edits. A damaged file with content needs manual repair.

A disabled loader stays disabled. Rollback selects the earlier journal version.
Before the first verified snapshot of each version, the guard cannot restore that
version's shared files. A missing snapshot, a changed stock loader or missing
system defaults can prevent repair. The service manager ignores guard failures
and limits the pre-login command to eight seconds.

## Laptop pilot

**Owner only, after independent review and explicit approval on the pilot laptop.**
Keep `~/dotfiles` in place and the current guard enabled. From a clean checkout
of the reviewed revision, check the existing recovery copy and configuration.

```bash
cd ~/Documents/Projects/zanmarchy
login-guard status
hyprctl configerrors
```

Stop if a good copy is missing or the config has errors. For the guard upgrade
alone, run the following in that same checkout.

```bash
./maintenance/bin/login-guard install && ./maintenance/bin/login-guard status
~/.local/lib/login-guard/login-guard status
systemctl --user is-active login-guard.timer
login-guard status
hyprctl configerrors
```

The short command may still resolve to dotfiles. Compare the checkout script to
the installed copy using the first status above. Require an up-to-date installed
guard, an active timer, a good legacy copy and no config errors. Stop here.
Replacing the Hyprland link and testing login and rollback are separate pilot
steps (#57, #66). After an authorized switch, require `good copy  yes (Zanmarchy)`
for the applied version before relying on recovery.

Run `tests/login-guard` and `tests/hypr` in development. They use temporary homes
inside the test wall. Neither test exercises a real login or upgrades a PC.

## Repeat the isolated checks

Run this Bash block from the repo root on Omarchy (tested with
Hyprland 0.56.2-4 and uwsm 0.27.1-1; not re-tested on Omarchy 4.6.1's
Hyprland 0.57.2, so the codes below may differ there). It tests each link on its own,
with three separate copies standing in for the shared agent rules.
Only Hyprland gets real config files. The empty monitor file avoids
hardware settings.

The first check on an unchanged copy exited 139 even with a dummy
session signature. We don't know why. Setting the pending flag to false
in the temporary copy skips the first cursor setup in Omarchy's
`default/hypr/startup-cursor.lua`. That gave us a working baseline.

| Case | Expected exit code | Expected message |
| --- | --- | --- |
| Baseline | 0 | `config ok` |
| Broken link at `.config/hypr` | 1 | Canonical path error. Separate `mkdir` check reports `File exists`. |
| Each of the other 32 links broken alone | 0 | `config ok` |
| Each of the six modules missing alone | 1 | Module not found |
| Empty `hyprland.lua` | 0 | `config ok` |
| `hyprland.lua` cut off at `require(` | 1 | Unexpected end of file (`<eof>`) |
| Missing `hyprland.lua` in a real folder | 1 | Canonical path error |

The codes are for the config check. With `-c`, Hyprland rejects both
missing paths before it tries to make a default config. The separate
`mkdir` check shows why it could not make the folder. We did not test
the fallback without `-c`.

```bash
(
set -eu
t=$(mktemp -d "$PWD/.login.XXXXXXXX")
trap 'find "$t" -depth -delete' EXIT
h=$t/home
c=$h/.config
d=$h/dotfiles
mkdir -p "$c" "$d/.config" "$t"/{run,data,state,cache}
chmod 700 "$t/run"
cp -R config/hypr "$d/.config/"
: > "$d/.config/hypr/monitors.lua"
paths=()
add() {
  paths+=("$1")
  mkdir -p "$(dirname "$h/$1")" "$(dirname "$d/$1")"
  if [[ $2 == dir ]]; then mkdir -p "$d/$1"; else touch "$d/$1"; fi
  ln -s "$d/$1" "$h/$1"
}
for p in hypr omarchy alacritty foot ghostty git lazygit default-apps apps mise xdg-desktop-portal fontconfig; do
  add ".config/$p" dir
done
for p in .config/starship.toml .local/bin/{default-app,apps-sync,zans-skills,hypr-errors-ai,claude-keep-sessions,dev-tools,agent-activity,google-search,boot-branding,login-guard,close-app} \
  .config/autostart/megasync.desktop .claude/CLAUDE.md .codex/AGENTS.md .qwen/QWEN.md \
  .local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.omarchy.service \
  .config/systemd/user/{xdg-desktop-portal.service.d/omarchy-wallpaper.conf,claude-supervisor.service,claude-keep-sessions.service,claude-keep-sessions.timer}; do
  add "$p" file
done
f=$c/hypr/hyprland.lua
check() {
  rc=0
  env -i HYPRLAND_INSTANCE_SIGNATURE=fixture OMARCHY_PATH=/usr/share/omarchy PATH=/usr/bin HOME="$h" XDG_CONFIG_HOME="$c" XDG_RUNTIME_DIR="$t/run" \
    XDG_DATA_HOME="$t/data" XDG_STATE_HOME="$t/state" XDG_CACHE_HOME="$t/cache" \
    Hyprland --verify-config -c "$f" >"$t/log" 2>&1 || rc=$?
  echo "$1 $rc"
  grep -E "config ok|error|Error|not found|eof|invalid" "$t/log" | head -2 || true
}
sed -i '1i omarchy_startup_cursor_pending = false' "$f"
check baseline
[[ $rc == 0 ]] || { tail -5 "$t/log"; exit 1; }
for p in "${paths[@]}"; do
  mv "$d/$p" "$t/away"
  [[ -L $h/$p && ! -e $h/$p ]]
  if [[ $p == .config/hypr ]]; then
    mkdir -p "$c/hypr" || echo "mkdir failed"
  fi
  check "$p"
  mv "$t/away" "$d/$p"
done
for p in monitors workspaces input bindings looknfeel autostart; do
  mv "$c/hypr/$p.lua" "$t/away"
  check "$p"
  mv "$t/away" "$c/hypr/$p.lua"
done
: >"$f"
check empty
echo 'require(' >"$f"
check truncated
unlink "$c/hypr"
mkdir -p "$c/hypr"
check missing
)
```
