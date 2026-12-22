# Shared audit and Wall settings. Source after setting SECURITY_DIR.
REPO_DIR=$(cd "$SECURITY_DIR/../.." && pwd)

# Tests set ZANMARCHY_HOST. Root ignores it: the name picks the file root sources.
machine_host() {
  local name
  name=$(</proc/sys/kernel/hostname)
  if ((EUID != 0)); then
    name=${ZANMARCHY_HOST:-$name}
  fi
  [[ -n $name && $name != */* ]] || return 1
  printf '%s\n' "${name,,}"
}

# Where this machine's private files live: the user's config folder, the installed
# copy's machines/ for root, and nowhere for root in a checkout (.git is a file in a worktree).
if ((EUID != 0)); then
  MACHINE_DIR=$HOME/.config/zanmarchy/security
  if [[ -L $MACHINE_DIR ]]; then
    MACHINE_DIR=$(readlink -f "$MACHINE_DIR") || exit 1
  fi
elif [[ -e $REPO_DIR/.git ]]; then
  MACHINE_DIR=
else
  MACHINE_DIR=$SECURITY_DIR/machines
fi

# Installed settings must be real files. A link could point into HOME.
private_file() {
  if ((EUID == 0)); then
    [[ ! -L $1 && ! -L ${1%/*} ]] || return 1
  fi
  [[ -f $1 ]]
}

# Explain where to put a missing machine file.
machine_hint() {
  if [[ -z $MACHINE_DIR ]]; then
    echo "Root skips private settings in a git checkout. Use the installed copy."
    return
  fi
  if ((EUID == 0)); then
    echo "Check the installed file $MACHINE_DIR/$1.conf"
    return
  fi
  echo "Run security-machine create to create $MACHINE_DIR/$1.conf"
}

# Load shared settings first, then any differences for this machine.
load_settings() {
  source "$SECURITY_DIR/baseline.conf"
  if [[ -f $SECURITY_DIR/local.conf ]]; then
    source "$SECURITY_DIR/local.conf"
  fi
  [[ -n $MACHINE_DIR ]] || return 0
  if [[ -n ${1:-} ]] && private_file "$MACHINE_DIR/$1.conf"; then
    source "$MACHINE_DIR/$1.conf"
  fi
}
