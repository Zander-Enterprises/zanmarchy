# Compare the selected app manifest with pacman's local database. Never install or remove.
# shellcheck shell=bash

zm_apps_error() {
  if ((json)); then zm_envelope apps false null "apps|$1"
  else echo "zanmarchy: $1" >&2
  fi
  return 1
}

# One manifest row: a package name, class, source and profiles; excluded rows need a reason, others none.
zm_apps_row_ok() {
  local name=$1 kind=$2 source=$3 profiles=$4 reason=$5
  [[ $name =~ ^[a-z0-9_+][a-z0-9@._+-]*$ ]] || return 1
  [[ $kind =~ ^(system|user)$ && $source =~ ^(repo|aur|excluded)$ ]] || return 1
  [[ $profiles =~ ^(all|(laptop|desktop|headless)(,(laptop|desktop|headless))*)$ ]] || return 1
  if [[ $source == excluded ]]; then [[ -n $reason ]]; else [[ -z $reason ]]; fi
}

# The steps below read and set the local variables of zm_apps, which calls them.

# Sets profile, with the same machine override and detection as file planning.
zm_apps_profile() {
  if (( ! $# )); then
    profile=$(zm_detect_profile) || { zm_apps_error "$ZM_PROFILE_ERROR"; return 1; }
  elif (( $# == 2 )) && [[ $1 == --profile ]]; then profile=$2
  elif (( $# == 1 )) && [[ $1 == --profile=* ]]; then profile=${1#*=}
  else usage_error "apps plan takes only --profile"
  fi
  [[ $profile =~ ^(desktop|laptop|headless)$ ]] || usage_error "invalid profile"
}

# Sets manifest, ignored and present. Refuses an incomplete checkout or failed query.
zm_apps_load() {
  local repo installed name
  repo=$(zm_find_repo "$here") || { zm_apps_error "no checkout found"; return 1; }
  manifest=$repo/apps/manifest
  [[ -f $manifest && -s $manifest && -r $manifest ]] ||
    { zm_apps_error "missing or empty apps/manifest"; return 1; }
  mapfile -t ignored < <(sed 's/#.*//; s/[[:space:]]//g; /^$/d' "$repo/apps/ignore")
  ((${#ignored[@]})) || { zm_apps_error "missing or empty apps/ignore"; return 1; }
  installed=$(pacman -Qq) || { zm_apps_error "pacman -Qq failed"; return 1; }
  while read -r name; do
    [[ -z $name ]] || present[$name]=1
  done < <(printf '%s\n' "$installed")
}

# Whether a row belongs to this profile. Hardware globs take precedence over every row.
zm_apps_wanted() {
  local name=$1 profiles=$2 pattern
  [[ $profiles == all || ,$profiles, == *",$profile,"* ]] || return 1
  for pattern in "${ignored[@]}"; do
    [[ $name != $pattern ]] || return 1
  done
  zm_fits_card "$name"
}

# Adds one row's status to rows (text) or list (JSON).
zm_apps_add() {
  local name=$1 kind=$2 source=$3 reason=$4 status=missing
  [[ -v present[$name] ]] && status=present
  [[ $source == excluded ]] && status=excluded
  if (( ! json )); then
    rows+="$status $kind $name${reason:+ — $reason}"$'\n'
    return
  fi
  # Only free-form reasons need escaping after field validation.
  [[ -z $reason ]] && reason=null || reason=$(zm_json_str "$reason")
  list+="${list:+,}{\"package\":\"$name\",\"class\":\"$kind\",\"source\":\"$source\",\"status\":\"$status\",\"reason\":$reason}"
}

# Checks every manifest row and adds those this profile wants.
zm_apps_compare() {
  local name kind source profiles reason
  local -A seen=()
  while read -r name kind source profiles reason || [[ -n $name ]]; do
    [[ -z $name || $name == '#'* ]] && continue
    if [[ -v seen[$name] ]] || ! zm_apps_row_ok "$name" "$kind" "$source" "$profiles" "$reason"; then
      zm_apps_error "invalid or duplicate apps/manifest entry: $name"
      return 1
    fi
    seen[$name]=1
    zm_apps_wanted "$name" "$profiles" || continue
    zm_apps_add "$name" "$kind" "$source" "$reason"
  done <"$manifest"
  ((${#seen[@]})) || { zm_apps_error "empty apps/manifest"; return 1; }
}

zm_apps() {
  local profile manifest rows='' list='' ignored=()
  local -A present=()
  [[ ${1:-} == plan ]] || usage_error "expected apps plan"
  shift
  zm_apps_profile "$@" || return 1
  zm_apps_load || return 1
  zm_apps_compare || return 1
  if ((json)); then zm_envelope apps true "{\"profile\":\"$profile\",\"apps\":[$list]}"
  else printf 'Profile: %s\n%s' "$profile" "$rows"
  fi
}
