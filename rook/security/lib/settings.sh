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

REPO_ADDRESS='^git@github\.com:[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$'

# read_local_conf FILE: takes STATUS_REPO from local.conf, or says why not. The file
# is read as data and never run: git ignores it, so no review sees it, and root
# reads it. The installer and every script use this one reader.
read_local_conf() {
  local file=$1 line value controls
  # Only space and tab are blanks to Bash, so only they are blanks here.
  local comment=$'^[ \t]*(#.*)?$'
  [[ -e $file ]] || return 0
  if [[ ! -f $file ]]; then
    echo "local.conf is not a plain file" >&2
    return 1
  fi
  # Counted on the file itself: read drops NUL bytes without a word.
  controls=$(LC_ALL=C tr -cd '\000-\010\013-\037\177' <"$file" | wc -c) || return 1
  if ((controls)); then
    echo "local.conf holds a control character, such as a Windows line ending" >&2
    return 1
  fi
  while IFS= read -r line || [[ -n $line ]]; do
    [[ ! $line =~ $comment ]] || continue
    value=${line#STATUS_REPO=}
    [[ $value != \"*\" ]] || value=${value:1:-1}
    if [[ $line != STATUS_REPO=* || (-n $value && ! $value =~ $REPO_ADDRESS) ]]; then
      echo "local.conf may only hold comments and STATUS_REPO=git@github.com:owner/repo.git. Put other settings in your machine file" >&2
      return 1
    fi
    STATUS_REPO=$value
  done <"$file"
}

# Load shared settings first, then any differences for this machine.
load_settings() {
  source "$SECURITY_DIR/baseline.conf"
  # Not 1: the service counts that as an audit with warnings.
  read_local_conf "$SECURITY_DIR/local.conf" || exit 3
  [[ -n $MACHINE_DIR ]] || return 0
  if [[ -n ${1:-} ]] && private_file "$MACHINE_DIR/$1.conf"; then
    source "$MACHINE_DIR/$1.conf"
  fi
}
