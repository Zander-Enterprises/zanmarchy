# `zanmarchy plan`, and what `apply` shares with it: reading the arguments, and showing what
# engine.sh decided as a diff, text or JSON. Sourced after engine.sh, never run. Writes nothing.
# shellcheck shell=bash

# Prints why COMMAND didn't run: zm_refuse COMMAND JSON ERROR... (each "id|message").
zm_refuse() {
  local command=$1 json=$2 r
  shift 2
  if ((json)); then zm_envelope "$command" false null "$@"; else
    for r in "$@"; do echo "zanmarchy $command: ${r#*|}"; done
    [[ $command == plan ]] && echo "Nothing was planned." || echo "Nothing was changed."
  fi
}

# zm_prepare COMMAND JSON ARGS...: what `plan` and `apply` share before a file is decided.
# Reads the arguments, checks the never-manage list and every manifest, and picks the
# profile. Sets ZM_REPLACE_LINKS, ZANMARCHY_REPO_DIR, ZM_PLAN_PROFILE and
# ZM_PLAN_PROFILE_SOURCE. Returns 2 with ZM_USAGE set for a usage error, before printing
# anything, and 1 after printing any other error.
zm_prepare() {
  local command=$1 json=$2 profile='' repo r
  local -a errors=()
  shift 2
  ZM_REPLACE_LINKS=0
  while (($#)); do
    case $1 in
      --profile) profile=${2:-}; shift 2 || { ZM_USAGE="--profile needs a value"; return 2; } ;;
      --profile=*) profile=${1#*=}; shift ;;
      --replace-links) ZM_REPLACE_LINKS=1; shift ;;
      *) ZM_USAGE="$command takes only --profile and --replace-links"; return 2 ;;
    esac
  done
  # Without --profile, zm_detect_profile (lib/zanmarchy/profile.sh) decides, after the
  # checks below, which read nothing in HOME.
  local profile_source=given
  if [[ -z $profile ]]; then
    profile_source=detected
  elif [[ ! $profile =~ ^(laptop|desktop|headless)$ ]]; then
    ZM_USAGE="--profile is laptop, desktop or headless"
    return 2
  fi

  if ! repo=$(zm_find_repo "$here"); then
    errors+=("repository|no checkout found; set ZANMARCHY_REPO to the repository folder")
  elif ! zm_load_never_list "$repo"; then
    errors+=("never-manage|config/apply.d/never-manage.list is missing, unreadable or empty")
  else
    zm_read_manifests "$repo"
    for r in "${ZM_ERRORS[@]}"; do errors+=("manifest|$r"); done
  fi
  if ((${#errors[@]} == 0)) && [[ $profile_source == detected ]]; then
    profile=$(zm_detect_profile 2>/dev/null)
    [[ $profile =~ ^(laptop|desktop|headless)$ ]] ||
      errors+=("profile|$ZM_PROFILE_ERROR; or give --profile laptop, desktop or headless")
  fi
  if ((${#errors[@]})); then zm_refuse "$command" "$json" "${errors[@]}"; return 1; fi
  declare -gA ZM_JOURNAL=() ZM_JOURNAL_PRIVATE=() ZM_VALUES=()
  ZANMARCHY_REPO_DIR=$repo ZM_PLAN_PROFILE=$profile ZM_PLAN_PROFILE_SOURCE=$profile_source
}

# zm_folder_diff HOME: the diff of every file that differs between the folder and the new
# set. Nothing while the set can't be used, or for a folder behind a link that stays.
zm_folder_diff() {
  local r path old src _
  local -A new=()
  [[ -n $ZM_FOLDER_NEW ]] && ! zm_link_blocks "$ZM_FOLDER" || return 0
  for r in "${ZM_FOLDER_FILES[@]}"; do
    IFS=$ZM_SEP read -r src _ _ path <<<"$r"
    new[$path]=$src
  done
  # Lines that are in both listings are left out.
  while IFS= read -r path; do
    old=$1/$path src=${new[$path]:-}
    [[ -f $old && ! -L $old ]] || old=/dev/null
    [[ -n $src || $old != /dev/null ]] || continue
    diff -u --label "$ZM_FOLDER/$path" --label "$ZM_FOLDER/$path${src:+, new}" -- "$old" <([[ -z $src ]] || zm_content "$src") &&
      echo "$ZM_FOLDER/$path: an empty file, or only its mode changes"
  done < <(printf '%s\n' "$ZM_FOLDER_OLD" "$ZM_FOLDER_NEW" | LC_ALL=C sort | uniq -u | cut -f3- | LC_ALL=C sort -u | grep .)
}

# zm_plan_diff RECORD: the diff for a record, or nothing. Never for private content, and
# never for a file apply leaves alone without having compared it.
zm_plan_diff() {
  local outcome class dest source mode method private skipped reason path home now
  IFS=$ZM_SEP read -r outcome class dest source mode method private skipped reason path <<<"$1"
  home=$(zm_home_path "$dest")
  ((!private)) || return 0
  if [[ $dest == "$ZM_FOLDER" ]]; then zm_folder_diff "$home"; return 0; fi
  case $class-$outcome in
    line-remove) diff -u --label "$dest" --label "$dest" -- "$home" <(zm_without_line "$home" "$dest") ;;
    line-create)
      # No context lines from ~/.bashrc: people keep tokens there.
      diff "-U$([[ $dest == "$ZM_BASH_DEST" ]] && echo 0 || echo 3)" --label "$dest" --label "$dest" \
        -- "$home" <(zm_with_line "$home" "$dest")
      ;;
    line-*) ;;
    *-create) diff -u --label /dev/null --label "$dest" -- /dev/null <(zm_content "$path") ;;
    *-update | *-leave)
      [[ $outcome == update || $reason == "edited by the user"* ]] || return 0
      diff -u --label "$dest" --label "$source" -- "$home" <(zm_content "$path")
      now=$(zm_mode_of "$home")
      [[ $now == "$mode" ]] || printf 'mode %s -> %s\n' "$now" "$mode"
      ;;
  esac
  return 0
}

# Prints how many files have each outcome: create, update, unchanged, leave.
zm_plan_counts() {
  local r
  local -A n=([create]=0 [update]=0 [unchanged]=0 [leave]=0)
  for r in "${ZM_PLAN[@]}"; do r=${r%%"$ZM_SEP"*} n[$r]=$((n[$r] + 1)); done
  echo "${n[create]} ${n[update]} ${n[unchanged]} ${n[leave]}"
}

# Prints one record as text, without its diff.
zm_plan_text() {
  local outcome class dest source mode method private skipped reason path
  IFS=$ZM_SEP read -r outcome class dest source mode method private skipped reason path <<<"$1"
  [[ $outcome == leave ]] && outcome="left alone"
  if [[ $class == line ]]; then
    zm_mark "$dest"
    printf '%-10s %s: the line %s\n' "$outcome" "$dest" "$ZM_MARK_LINE"
  elif [[ $class == never ]]; then
    printf '%-10s %s\n' "$outcome" "$dest"
  elif [[ $dest == "$ZM_FOLDER" ]]; then
    printf '%-10s %s  (the whole folder)\n' "$outcome" "$dest"
  else
    printf '%-10s %s  (%s, %s, from %s)\n' "$outcome" "$dest" "$class" "$mode" "$source"
  fi
  [[ -n $reason ]] && printf '           %s\n' "$reason"
  return 0
}

zm_plan_json() {
  local outcome class dest source mode method private skipped reason path diff
  IFS=$ZM_SEP read -r outcome class dest source mode method private skipped reason path <<<"$1"
  diff=$(zm_plan_diff "$1")
  printf '{"destination":%s,"class":"%s","source":%s,"mode":%s,"method":%s,"outcome":"%s","reason":%s,"private":%s,"diff":%s}' \
    "$(zm_json_str "$dest")" "$class" "$( [[ $source == - ]] && echo null || zm_json_str "$source")" \
    "$( [[ $mode == - ]] && echo null || echo "\"$mode\"")" "$( [[ $method == - ]] && echo null || echo "\"$method\"")" \
    "$outcome" "$(zm_json_str "$reason")" "$( ((private)) && echo true || echo false)" \
    "$( [[ -n $diff ]] && zm_json_str "$diff" || echo null)"
}

# The decisions as the inside of a JSON object, for `plan` and `apply`.
zm_plan_data() {
  local r list='' links='' create update unchanged leave
  for r in "${ZM_PLAN[@]}"; do list+="${list:+,}$(zm_plan_json "$r")"; done
  for r in "${ZM_LINKS[@]}"; do links+="${links:+,}$(zm_json_str "$r")"; done
  read -r create update unchanged leave < <(zm_plan_counts)
  printf '"profile":"%s","profile_source":"%s","links":[%s],"files":[%s],"line":%s,"editor_line":%s,' \
    "$ZM_PLAN_PROFILE" "$ZM_PLAN_PROFILE_SOURCE" "$links" "$list" "$(zm_plan_json "$ZM_LINE")" "$(zm_plan_json "$ZM_EDITOR_LINE")"
  printf '"summary":{"create":%d,"update":%d,"unchanged":%d,"leave":%d}' "$create" "$update" "$unchanged" "$leave"
}

# zm_plan_command JSON ARGS...: the `plan` subcommand. Returns 2 with ZM_USAGE set for a
# usage error.
zm_plan_command() {
  local json=$1 r private _ create update unchanged leave
  zm_prepare plan "$@" || return
  if ! zm_load_journal; then zm_refuse plan "$json" "journal|$ZM_JOURNAL_ERROR"; return 1; fi
  zm_plan "$ZM_PLAN_PROFILE"
  if ((json)); then zm_envelope plan true "{$(zm_plan_data)}"; return 0; fi

  echo "zanmarchy plan, profile $ZM_PLAN_PROFILE ($ZM_PLAN_PROFILE_SOURCE). This changes nothing; zanmarchy apply would do this:"
  for r in "${ZM_LINKS[@]}"; do
    printf '\nreplace    %s, a link, with a real copy of what it leads to. ~/dotfiles keeps its own\n' "$r"
  done
  for r in "${ZM_PLAN[@]}" "$ZM_LINE" "$ZM_EDITOR_LINE"; do
    echo
    zm_plan_text "$r"
    IFS=$ZM_SEP read -r _ _ _ _ _ _ private _ <<<"$r"
    [[ $r != leave* && $private == 1 ]] && printf '           holds private values, so what changes is not shown\n'
    zm_plan_diff "$r"
  done
  read -r create update unchanged leave < <(zm_plan_counts)
  echo
  echo "$create to create, $update to update, $unchanged unchanged, $leave left alone."
  return 0
}
