# shellcheck shell=bash
# A PID namespace of its own for every test that starts, signals or stops
# processes. On 2026-12-21 a test's `pkill -KILL -f "$work"` ran with $work
# empty and killed every process the owner had, desktop included, twice.
# Inside its own PID namespace a script sees and can signal only what it
# started: even `pkill -f ""` or `kill -9 -1` there cannot reach the desktop.
# When the script (the namespace's PID 1) exits, the kernel kills whatever it
# left behind.
#
#   source "$REPO/tests/pidns.sh"
#   pidns_enter "${BASH_SOURCE[0]}" "$@"   # before the test starts anything
#   pidns_require                          # in a script that must already be in one
#   pid_ok "$pid" && kill "$pid"           # the only way a test signals a PID
#
# If no namespace can be made, the script stops before it starts anything.
# tests/no-wide-kills checks that every process-starting test uses this.

# How many processes this namespace holds besides its PID 1 and the caller.
# Run it as $(pidns_others): the subshell doing the counting is left out.
pidns_others() {
  local p n=0
  for p in /proc/[0-9]*; do
    p=${p#/proc/}
    [[ $p == 1 || $p == "$BASHPID" ]] || n=$((n + 1))
  done
  echo "$n"
}

# Stops the script unless it is in a PID namespace that is not the desktop's:
# PID 1 is not the system's init, at most a few dozen processes are visible,
# and no compositor or user manager is among them. Reads /proc only.
pidns_require() {
  local p comm n=0 why=
  comm=$(cat /proc/1/comm 2>/dev/null)
  [[ $comm == systemd || $comm == init ]] && why="PID 1 is $comm"
  for p in /proc/[0-9]*/comm; do
    n=$((n + 1))
    read -r comm <"$p" 2>/dev/null || continue
    case $comm in
      Hyprland | sway | Xwayland | gnome-shell | kwin_wayland | sddm | uwsm | systemd | quickshell)
        why="$comm is visible" ;;
    esac
  done
  ((n > 64)) && why="$n processes are visible"
  if [[ -n $why ]]; then
    echo "FAIL  ${0##*/}: not in a PID namespace of its own ($why); nothing was started" >&2
    exit 1
  fi
}

# Re-runs the calling script as PID 1 of a new user + PID namespace, with its
# own /proc. Returns only when it is already there.
pidns_enter() {
  local script=$1
  shift
  if [[ ${ZANMARCHY_PIDNS:-} == 1 && $$ == 1 ]]; then
    pidns_require
    # As PID 1, a signal with no handler is ignored; Ctrl+C and kill still stop it.
    trap 'exit 130' INT
    trap 'exit 143' TERM HUP
    return 0
  fi
  if ! command -v unshare >/dev/null; then
    echo "FAIL  ${script##*/}: unshare (util-linux) is needed for a PID namespace; nothing was started" >&2
    exit 1
  fi
  # unshare forwards no INT or TERM; --kill-child ends the namespace if unshare dies.
  exec env ZANMARCHY_PIDNS=1 unshare --user --map-current-user --pid --fork --mount-proc \
    --kill-child=KILL -- /bin/bash "$script" "$@"
}

# True only for a PID that can name one process: digits, more than 1, not this
# shell. Empty, 0, -1 or a negative group never pass.
pid_ok() {
  [[ ${1:-} =~ ^[1-9][0-9]*$ ]] && (($1 > 1 && $1 != $$ && $1 != BASHPID))
}
