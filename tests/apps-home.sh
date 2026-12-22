# Copy the engine's selected files into an empty, walled test home until #33.
pidns_require || exit 1
source "$REPO/tests/checkout.sh"
copy_checkout "$REPO" /tmp/checkout || { echo "FAIL  checkout: copy failed"; exit 1; }
export ZANMARCHY_REPO=/tmp/checkout
source "$REPO/lib/zanmarchy/common.sh"
source "$REPO/lib/zanmarchy/engine.sh"

# Plan against the indexed copy so new sources follow the real manifest rules.
ZANMARCHY_REPO_DIR=$ZANMARCHY_REPO
declare -A ZM_JOURNAL=() ZM_JOURNAL_PRIVATE=() ZM_VALUES=()
zm_load_never_list "$ZANMARCHY_REPO" || { echo "FAIL  setup: missing never list"; exit 1; }
zm_read_manifests "$ZANMARCHY_REPO" || { echo "FAIL  manifests: ${ZM_ERRORS[*]}"; exit 1; }
(( ! ${#ZM_ERRORS[@]} )) || { echo "FAIL  manifests: ${ZM_ERRORS[*]}"; exit 1; }
zm_load_journal || { echo "FAIL  journal: $ZM_JOURNAL_ERROR"; exit 1; }
zm_plan desktop || { echo "FAIL  desktop: planning failed"; exit 1; }
for row in "${ZM_PLAN[@]}"; do
  IFS=$ZM_SEP read -r outcome class dest src mode method _ <<<"$row"
  [[ $outcome == create && $method == copy && $class != never ]] || continue
  install -Dm "$mode" "$ZANMARCHY_REPO/$src" "$(zm_home_path "$dest")" || { echo "FAIL  copy: could not install $src"; exit 1; }
done

# Commands that could reach the package manager or desktop are stand-ins.
mkdir /tmp/stubs || exit 1
export PATH=/tmp/stubs:$HOME/.local/bin:/usr/bin
stub() {
  printf '#!/bin/bash\n%s\n' "$2" >"/tmp/stubs/$1"
  chmod +x "/tmp/stubs/$1" || exit 1
}
for tool in sudo xdg-mime omarchy-default-editor tmux herdr subl nano pacman; do
  stub "$tool" 'echo "${0##*/} $*" >>/tmp/calls'
done

failed=0
fail() { echo "FAIL  $1: $2" >&2; failed=1; }
check() {
  if [[ $2 == "$3" ]]; then echo "ok    $1"
  else fail "$1" "expected [$2], got [$3]"
  fi
}
