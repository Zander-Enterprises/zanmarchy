# shellcheck shell=sh
# The first program in every sandbox. It looks from inside whether the sandbox
# holds, and only then becomes the engine, in the same sandbox. Shell builtins
# only. The arguments: the network ("off" or "ports"), then three times a count
# and that many paths: those that must not be there, those that must not be
# writable and those that must not be a socket or pipe. Then the engine and its
# arguments.
fail() {
  echo "rook-sandbox: refused: $1" >&2
  exit 97
}

read -r line </proc/1/comm || fail "it has no /proc of its own"
[ "$line" = bwrap ] || fail "it sees the processes outside"

# 2 means that a filter for system calls is on. It keeps the kernel's keyrings out.
filter=
while read -r name value; do
  if [ "$name" = Seccomp: ]; then filter=$value; fi
done </proc/self/status
[ "$filter" = 2 ] || fail "it can reach the kernel's keyrings"

for path in /proc/self/fd/*; do
  case ${path##*/} in
  0 | 1 | 2) ;;
  # The one the shell listed this folder with is closed again by now.
  *) if [ -e "$path" ]; then fail "it was handed an open file"; fi ;;
  esac
done

for path in /run /sys /tmp/.X11-unix; do
  if [ -e "$path" ]; then fail "$path is there"; fi
done

# Only what bwrap makes itself: no screen, input or disk.
for path in /dev/*; do
  case ${path##*/} in
  null | zero | full | random | urandom | tty | console | ptmx | pts | shm) ;;
  core | fd | stdin | stdout | stderr) ;;
  *) fail "$path is there" ;;
  esac
done

if [ "$1" = off ]; then
  # A network of its own has no sockets yet, not even abstract ones.
  { read -r line && if read -r line; then fail "it shares the PC's network"; fi; } </proc/net/unix ||
    fail "it can't read /proc/net/unix"
fi
shift

count=$1
shift
while [ "$count" -gt 0 ]; do
  if [ -e "$1" ] || [ -L "$1" ]; then fail "$1 is there"; fi
  shift
  count=$((count - 1))
done

count=$1
shift
while [ "$count" -gt 0 ]; do
  if [ -w "$1" ]; then fail "$1 can be written"; fi
  shift
  count=$((count - 1))
done

count=$1
shift
while [ "$count" -gt 0 ]; do
  if [ -S "$1" ] || [ -p "$1" ]; then fail "$1 leads outside"; fi
  shift
  count=$((count - 1))
done

exec "$@"
