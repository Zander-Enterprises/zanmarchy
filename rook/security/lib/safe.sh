# What root may trust, and who owns this machine. Sourced by bin/install-zempire and bin/security-publish.

# safe_path d|f PATH: a real folder or file, root's, that only root can change.
# A link never passes: stat reports the link's own mode, which is 0777.
safe_path() {
  local owner mode
  test "-$1" "$2" || return 1
  read -r owner mode < <(stat -c '%u %a' "$2") || return 1
  ((owner == 0 && (8#$mode & 8#022) == 0))
}

# load_owner NAME: sets OWNER_UID, OWNER_GID and OWNER_HOME, or says why not.
# The group must hold nobody else, since group members read the owner's files.
load_owner() {
  local name=$1 entry accounts others
  if [[ -z $name || $name == root ]]; then
    echo "The owner must be a normal user, not '${name:-nobody}'" >&2
    return 1
  fi
  if ! entry=$(getent passwd "$name"); then
    echo "No account named '$name'" >&2
    return 1
  fi
  IFS=: read -r _ _ OWNER_UID OWNER_GID _ OWNER_HOME _ <<<"$entry"
  if [[ ! $OWNER_UID =~ ^[0-9]+$ || ! $OWNER_GID =~ ^[0-9]+$ || $OWNER_HOME != /?* || ! -d $OWNER_HOME ]]; then
    echo "The account '$name' has no usable ids or home folder" >&2
    return 1
  fi
  if ! entry=$(getent group "$OWNER_GID") || ! accounts=$(getent passwd); then
    echo "Couldn't look up the group of '$name'" >&2
    return 1
  fi
  others=$(awk -F: -v group="$OWNER_GID" -v name="$name" '$4 == group && $1 != name' <<<"$accounts")
  if [[ -n $others || (-n ${entry##*:} && ${entry##*:} != "$name") ]]; then
    echo "The main group of '$name' has other members, who could read the private files" >&2
    return 1
  fi
}
