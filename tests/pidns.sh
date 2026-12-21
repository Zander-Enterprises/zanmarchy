# shellcheck shell=bash
# The wall around every test that starts, signals or stops processes.
#
# On 2026-12-21 a test's `pkill -KILL -f "$work"` ran with $work empty and
# killed every process the owner had, desktop included, twice. Signals are
# only half of it: a test that can reach the desktop's sockets can also end
# it (`hyprctl dispatch exit`, a D-Bus StopUnit, `loginctl terminate-user`) or
# type into it (`wtype`, `ydotool`). So pidns_enter re-runs the test:
#
#   - as PID 1 of a PID namespace of its own, with its own /proc: it sees and
#     can signal only what it started, even with `pkill -f ""` or `kill -9 -1`,
#     and whatever it leaves dies when it exits;
#   - in a session and process group of its own (setsid): a `kill 0` or a
#     signal to its group reaches only the wall. A process group is not bound
#     to a PID namespace, so without this a walled `kill 0` would reach the
#     host processes that started the test;
#   - with no session variables (the harness's refusal list and more);
#   - in mount, network and IPC namespaces of its own: an empty tmpfs over the
#     owner's runtime dir (/run/user/UID: Wayland, Hyprland, session bus,
#     PipeWire, agents), /run/dbus (system bus), /run/systemd, /tmp/.X11-unix
#     and /tmp/.ICE-unix; /dev/null over every other socket path that was
#     open on the host; no abstract sockets (new network namespace, loopback
#     only); no inherited file descriptor above 2;
#   - with every host filesystem read-only (the real HOME, ~/.config/hypr,
#     ~/.bashrc, the checkout, /var/tmp), a private /tmp and a fake HOME
#     (/tmp/home) as the only writable places, besides tests/walled's four
#     build folders of its own checkout (PIDNS_WRITABLE, never taken from the
#     environment). A script or working folder under /tmp gets its top /tmp
#     folder back, read-only, with /dev/null over every socket in it. The
#     owner's privacy-denylist is bound read-only into the fake HOME;
#   - with a /dev of null, zero, full, random and urandom only: no uinput,
#     dri, input, hidraw, snd or tty devices.
#
# This namespace is the protection. tests/no-wide-kills is a second line: it
# catches the patterns that hurt before, but no static check can see through
# `eval` or a command built at run time.
#
#   source "$REPO/tests/pidns.sh"
#   pidns_enter "${BASH_SOURCE[0]}" "$@"   # top level, before the test starts anything
#   pidns_require                          # in a script that must already be walled in
#   pid_ok "$pid" && child_ok "$pid" && kill "$pid"
#                                          # the only way a test signals a PID
#   pid_ok "$pid" && group_ok "$pid" && kill -- "-$pid"
#                                          # ... or the group a child leads
#
# If any part of the wall can't be made, the script stops before it starts
# anything. It never falls back to running unwalled.

# Variables that point at the session it was started from. Cleared inside.
# Set only by tests/walled, after sourcing this: its build folders, made
# writable inside, and its caller's folder under /tmp, kept read-only. Reset on
# load so nothing inherited can set them.
PIDNS_WRITABLE=()
PIDNS_KEEP=

ZANMARCHY_SESSION_VARS=(WAYLAND_DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE HYPRLAND_CMD
  SWAYSOCK I3SOCK NIRI_SOCKET DISPLAY XAUTHORITY DBUS_SESSION_BUS_ADDRESS DBUS_SYSTEM_BUS_ADDRESS
  AT_SPI_BUS_ADDRESS XDG_RUNTIME_DIR XDG_SESSION_ID XDG_SEAT XDG_VTNR XDG_SESSION_TYPE
  XDG_SESSION_CLASS YDOTOOL_SOCKET PIPEWIRE_REMOTE PULSE_SERVER SSH_AUTH_SOCK GPG_AGENT_INFO
  TMUX TMUX_PANE STY KITTY_LISTEN_ON KITTY_PID ALACRITTY_SOCKET WEZTERM_UNIX_SOCKET NVIM
  NOTIFY_SOCKET JOURNAL_STREAM INVOCATION_ID MANAGERPID SYSTEMD_EXEC_PID WATCHDOG_PID)

# The owner's real home folder, from the user database, not from $HOME.
_pidns_home() {
  local home
  home=$(getent passwd "$(id -u)" | cut -d: -f6)
  echo "${home:-/home/$(id -un)}"
}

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

# Stops the script unless it is walled off from the desktop: PID 1 is not the
# system's init, few processes are visible and no compositor, bus or user
# manager is among them, no session variable is set, and the owner's runtime
# dir, the system bus, systemd's sockets, X11 sockets and abstract sockets are
# out of reach. Reads only.
pidns_require() {
  local p comm n=0 why=() name uid home
  uid=$(id -u)
  comm=$(cat /proc/1/comm 2>/dev/null)
  [[ $comm == systemd || $comm == init ]] && why+=("PID 1 is $comm")
  for p in /proc/[0-9]*/comm; do
    n=$((n + 1))
    read -r comm <"$p" 2>/dev/null || continue
    case $comm in
      Hyprland | sway | Xwayland | gnome-shell | kwin_wayland | sddm | uwsm | systemd | quickshell | dbus-daemon | dbus-broker)
        why+=("$comm is visible") ;;
    esac
  done
  ((n > 64)) && why+=("$n processes are visible")
  for name in "${ZANMARCHY_SESSION_VARS[@]}"; do
    [[ -v $name ]] || continue
    # The harness's sandbox has a runtime dir of its own, never the owner's.
    [[ $name == XDG_RUNTIME_DIR && $XDG_RUNTIME_DIR != /run/user/* ]] && continue
    why+=("$name is set")
  done
  if [[ -n $(find "/run/user/$uid" -mindepth 1 -maxdepth 1 -print -quit 2>/dev/null) ]]; then
    why+=("/run/user/$uid is not empty")
  fi
  [[ -S /run/dbus/system_bus_socket ]] && why+=("the system bus is reachable")
  [[ -S /run/systemd/private || -S /run/systemd/notify || -S /run/systemd/journal/stdout ]] &&
    why+=("systemd's sockets are reachable")
  compgen -G '/tmp/.X11-unix/*' >/dev/null && why+=("an X11 socket is reachable")
  if awk 'NR > 1 && $8 ~ /^@/ { found = 1 } END { exit !found }' /proc/net/unix 2>/dev/null; then
    why+=("abstract sockets are reachable")
  fi
  # Input and display devices: the harness's /dev/uinput is a FIFO trap, never the device.
  [[ -c /dev/uinput ]] && why+=("/dev/uinput is the real device")
  for p in /dev/dri /dev/input /dev/snd /dev/hidraw* /dev/tty[0-9]* /dev/ttyS* /dev/ttyUSB* /dev/vcs* /dev/console; do
    [[ -e $p ]] && why+=("$p is visible")
  done
  # The owner's real HOME (~/.config/hypr, ~/.bashrc) and the rest of the host's
  # files are read-only, and HOME is not the owner's.
  home=$(_pidns_home)
  [[ ${HOME:-} == "$home" ]] && why+=("HOME is the owner's")
  for p in "$home" "$home/.config" "$home/.config/hypr" "$home/.bashrc" /var/tmp /etc; do
    [[ -e $p && -w $p ]] && why+=("$p is writable")
  done
  if ((${#why[@]})); then
    echo "FAIL  ${0##*/}: not walled off from the desktop (${why[*]}); nothing was started" >&2
    exit 1
  fi
}

# Runs as root of a new user namespace, inside the new mount, network and PID
# namespaces: hides the sockets, brings up loopback, then drops back to the
# owner's uid in a nested user namespace and runs the script, still PID 1.
# The script can't undo these mounts: it has no rights in this user namespace.
# shellcheck disable=SC2016
_PIDNS_WALL='
set -u
uid=$1 gid=$2 home=$3
shift 3
fail() { echo "FAIL  pidns: $*; nothing was started" >&2; exit 1; }
# Already inside a wall (a harness started by a walled test): the filesystem
# is already read-only and /tmp private; only the sockets and /dev are redone.
nested=
awk '\''$5 == "/tmp" && $0 ~ / - tmpfs pidns-wall / { found = 1 } END { exit !found }'\'' /proc/self/mountinfo && nested=1
for dir in "/run/user/$uid" /run/dbus /run/systemd /tmp/.X11-unix /tmp/.ICE-unix; do
  [[ -d $dir ]] || continue
  mount -t tmpfs -o mode=0700,size=1m,nosuid,nodev pidns-wall "$dir" || fail "could not hide $dir"
done
while IFS= read -r path; do
  [[ -n $path && -S $path ]] || continue
  mount --bind /dev/null "$path" || fail "could not hide the socket $path"
done <<<"${ZANMARCHY_PIDNS_SOCKETS:-}"
unset ZANMARCHY_PIDNS_SOCKETS
if [[ -z $nested ]]; then
  # Every host filesystem read-only: the real HOME (~/.config/hypr, ~/.bashrc),
  # the checkout, /var/tmp, everything. Only the tmpfs mounts below are writable.
  mount -o remount,bind,ro=recursive / || fail "could not make the filesystem read-only"
  # Its own /proc stays writable: user namespaces write their uid maps there.
  mount -o remount,bind,rw /proc || fail "could not keep its /proc writable"
  # A script in a folder under /tmp (a checkout there), or the folder the caller
  # works in (ZANMARCHY_PIDNS_KEEP), would vanish under the private /tmp, so
  # that top folder of /tmp is bound back, read-only, with /dev/null over every
  # socket in it (a plain bind brings back none of the covers made above).
  keep=() fd=3
  for path in "$1" "${ZANMARCHY_PIDNS_KEEP:-}"; do
    [[ $path == /tmp/?*/* || $path == /tmp/?* ]] || continue
    top=${path#/tmp/}
    top=/tmp/${top%%/*}
    [[ " ${keep[*]} " == *" $top "* ]] && continue
    eval "exec $fd<\"\$top\"" || fail "could not open $top"
    keep+=("$top")
    fd=$((fd + 1))
  done
  mount -t tmpfs -o mode=1777,nosuid,nodev pidns-wall /tmp || fail "could not give it a /tmp of its own"
  fd=3
  for top in "${keep[@]}"; do
    mkdir -p "$top" && mount --no-canonicalize --bind "/proc/self/fd/$fd" "$top" &&
      mount -o remount,bind,ro "$top" || fail "could not bring back $top"
    eval "exec $fd<&-"
    fd=$((fd + 1))
    while IFS= read -r -d "" sock; do
      mount --bind /dev/null "$sock" || fail "could not hide the socket $sock"
    done < <(find "$top" -xdev -type s -print0 2>/dev/null)
  done
  # Build output kept writable (tests/walled only, through PIDNS_WRITABLE).
  # Only the four build folders of the script s own checkout are accepted, and
  # only when no part of the path is a link.
  repo=${1%/tests/*}
  while IFS= read -r dir; do
    [[ -n $dir ]] || continue
    case $dir in
      "$repo/rook/app/target" | "$repo/rook/app/src-tauri/target" | "$repo/rook/app/src-tauri/gen" | \
        "$repo/rook/app/node_modules") ;;
      *) fail "$dir is not a build folder of $repo" ;;
    esac
    [[ $(realpath -e -- "$dir" 2>/dev/null) == "$dir" && -d $dir ]] || fail "$dir is a link or is missing"
    mount --bind "$dir" "$dir" && mount -o remount,bind,rw "$dir" || fail "could not make $dir writable"
  done <<<"${ZANMARCHY_PIDNS_WRITABLE:-}"
fi
unset ZANMARCHY_PIDNS_WRITABLE ZANMARCHY_PIDNS_KEEP
# A /dev with only null, zero, full, random and urandom: no uinput, dri, input,
# hidraw, snd or tty. /dev/tty is an empty file nothing can open.
# Each kept node is opened first and bound back from its descriptor.
exec 5</dev/null 6</dev/zero 7</dev/full 8</dev/random 9</dev/urandom || fail "could not open /dev"
mount -t tmpfs -o mode=0755,nosuid,size=1m pidns-wall /dev || fail "could not replace /dev"
fd=5
for node in null zero full random urandom; do
  : >"/dev/$node" && mount --no-canonicalize --bind "/proc/self/fd/$fd" "/dev/$node" || fail "could not provide /dev/$node"
  eval "exec $fd<&-"
  fd=$((fd + 1))
done
: >/dev/tty && chmod 000 /dev/tty
mkdir -m 1777 /dev/shm && mount -t tmpfs -o mode=1777,nosuid,nodev pidns-wall /dev/shm || fail "no /dev/shm"
ln -s /proc/self/fd /dev/fd && ln -s fd/0 /dev/stdin && ln -s fd/1 /dev/stdout && ln -s fd/2 /dev/stderr
mount -o remount,bind,ro /dev || fail "could not make /dev read-only"
# A fake HOME of its own; the real one is read-only, and nested runs keep theirs.
if [[ -z $nested || ${HOME:-} == "$home" ]]; then
  mkdir -p /tmp/home && export HOME=/tmp/home
  unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME
  # tests/privacy-check needs the owner s denylist: only that file, read-only.
  list=$home/.config/zanmarchy/privacy-denylist
  if [[ -f $list && ! -e /tmp/home/.config/zanmarchy/privacy-denylist ]]; then
    mkdir -p /tmp/home/.config/zanmarchy && : >/tmp/home/.config/zanmarchy/privacy-denylist &&
      mount --bind "$list" /tmp/home/.config/zanmarchy/privacy-denylist &&
      mount -o remount,bind,ro /tmp/home/.config/zanmarchy/privacy-denylist || fail "could not bring in $list"
  fi
fi
ip link set lo up || fail "loopback did not come up"
[[ -r $1 ]] || fail "$1 is not visible inside the wall"
exec unshare --user --map-user="$uid" --map-group="$gid" -- /bin/bash "$@"
'

# Re-runs the calling script inside the wall, as PID 1. Returns only when it
# is already there.
pidns_enter() {
  local script=$1 fd name sockets
  local -a clear=()
  shift
  if [[ ${ZANMARCHY_PIDNS:-} == 1 ]]; then
    # Not inherited by anything this script starts.
    unset ZANMARCHY_PIDNS
    if [[ $$ != 1 ]]; then
      echo "FAIL  ${script##*/}: unshare made no PID namespace (PID is $$); nothing was started" >&2
      exit 1
    fi
    # setsid made PID 1 the leader of a session and group of its own. A group
    # or session that belongs to the host reads as 0 here.
    if [[ $(_pidns_group_session 1) != "1 1" ]]; then
      echo "FAIL  ${script##*/}: PID 1 shares a process group or session with the host; nothing was started" >&2
      exit 1
    fi
    pidns_require
    # As PID 1, a signal with no handler is ignored. unshare passes Ctrl+C (INT)
    # and TERM on to it (--forward-signals), so both still stop it.
    trap 'exit 130' INT
    trap 'exit 143' TERM HUP
    return 0
  fi
  for name in unshare setsid ip mount awk getent; do
    if ! command -v "$name" >/dev/null; then
      echo "FAIL  ${script##*/}: $name is needed to wall the test off; nothing was started" >&2
      exit 1
    fi
  done
  # No inherited file descriptor (a terminal's or launcher's socket) goes in.
  for fd in /proc/$$/fd/*; do
    fd=${fd##*/}
    ((fd > 2)) && eval "exec $fd>&-" 2>/dev/null
  done
  # Every socket path open on this side now; each gets /dev/null bound over it.
  sockets=$(awk 'NR > 1 && $8 ~ /^\// { sub(/^([^ ]+ +){7}/, ""); print }' /proc/net/unix 2>/dev/null | sort -u)
  for name in "${ZANMARCHY_SESSION_VARS[@]}"; do clear+=(-u "$name"); done
  # unshare passes INT and TERM on to PID 1 (--forward-signals); --kill-child
  # ends the namespace if unshare dies. PID 1 starts in a session and process
  # group of its own (setsid). unshare's fork never leads a group, so setsid
  # does not fork and the wall stays PID 1; should it ever fork, PID 1 would
  # be setsid itself (--wait) and the check above stops the test.
  # Writable build folders and a kept /tmp folder come only from the shell
  # variables tests/walled sets after sourcing this, never from the environment.
  exec env "${clear[@]}" ZANMARCHY_PIDNS=1 ZANMARCHY_PIDNS_SOCKETS="$sockets" \
    ZANMARCHY_PIDNS_WRITABLE="$(((${#PIDNS_WRITABLE[@]})) && printf '%s\n' "${PIDNS_WRITABLE[@]}")" \
    ZANMARCHY_PIDNS_KEEP="$PIDNS_KEEP" \
    unshare --user --map-root-user --pid --fork --forward-signals --mount-proc --net --ipc --uts \
    --kill-child=KILL -- setsid --wait -- /bin/bash -c "$_PIDNS_WALL" pidns-wall "$(id -u)" "$(id -g)" "$(_pidns_home)" "$(readlink -f "$script")" "$@"
}

# True only for a PID that can name one process: digits, more than 1, not this
# shell. Empty, 0, -1 or a negative group never pass.
pid_ok() {
  [[ ${1:-} =~ ^[1-9][0-9]*$ ]] && (($1 > 1 && $1 != $$ && $1 != BASHPID))
}

# The process group and session of PID $1 as this namespace numbers them
# ("pgid sid"). One that belongs to an outer namespace reads as 0. Reads /proc.
_pidns_group_session() {
  local stat _state _ppid pgrp sid
  { read -r stat <"/proc/$1/stat"; } 2>/dev/null || return 1
  read -r _state _ppid pgrp sid _ <<<"${stat##*) }"
  echo "$pgrp $sid"
}

# True only while PID $1 is a child of this shell (or of PID $2) that has not
# been reaped. Until the reap its number can name nothing else; after it, the
# number may be reused by a process with another parent. Reads /proc only.
child_ok() {
  local pid=${1:-} parent=${2:-$BASHPID} stat _state ppid
  pid_ok "$pid" && [[ $parent =~ ^[1-9][0-9]*$ ]] || return 1
  { read -r stat <"/proc/$pid/stat"; } 2>/dev/null || return 1
  read -r _state ppid _ <<<"${stat##*) }"
  [[ $ppid == "$parent" ]]
}

# True only while PID $1 passes child_ok and still leads its own process
# group, so `kill -- -$1` reaches that group and nothing else.
group_ok() {
  child_ok "$@" && [[ $(_pidns_group_session "$1") == "$1 "* ]]
}
