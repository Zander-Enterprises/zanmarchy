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

# zm_check_only NAME...: what --only was given, checked before anything is read. Sets
# ZM_ONLY, or returns 2 with ZM_USAGE set.
zm_check_only() {
  if (($# > 1)); then ZM_USAGE="--only is given once"
  elif [[ ! $1 =~ ^[a-z0-9][a-z0-9-]*$ ]]; then ZM_USAGE="--only needs a manifest's name, such as rook: small letters, digits and hyphens"
  elif ((ZM_REPLACE_LINKS)); then ZM_USAGE="--only and --replace-links don't go together: --only installs a program and replaces no link"
  else ZM_ONLY=$1; return 0; fi
  return 2
}

# True if every entry of the manifest NAME is a built program's file, and there is one. Only
# such a manifest can be installed alone: the folder and the marked lines need all of them.
zm_is_program() {
  local i method found=1
  for i in "${!ZM_ENTRIES[@]}"; do
    zm_from_manifest "$i" "$1" || continue
    IFS='|' read -r _ _ _ _ _ method _ <<<"${ZM_ENTRIES[i]}"
    [[ $method == package ]] || return 1
    found=0
  done
  return "$found"
}

# With --only nothing else was asked for, so having nothing to install is a failure. True,
# with why in ZM_PROBLEM, if so.
zm_only_problem() {
  [[ -n $ZM_ONLY ]] || return 1
  if [[ $ZM_ONLY == skills && -n ${ZM_SKILL_ERROR:-} ]]; then ZM_PROBLEM=$ZM_SKILL_ERROR
  elif [[ -n $ZM_PACKAGE_NOTE ]]; then ZM_PROBLEM=$ZM_PACKAGE_NOTE
  elif ((!${#ZM_PLAN[@]})); then ZM_PROBLEM="config/apply.d/$ZM_ONLY has nothing for the $ZM_PLAN_PROFILE profile"
  else return 1; fi
}

# Skills are a separate owner-selected step. Only the Git objects at the recorded
# commit are eligible. No checkout script, untracked file or network access.
zm_skill_entries() {
  local repo=$1 prefix=agents/zans-skills where=config/apply.d/skills:1
  local tree=$repo/$prefix pin listing path dir name mode blob source target root line
  local -A skills=() files=()
  declare -gA ZM_SKILL_DIRS=()
  local -a roots=('~/.claude/skills' '~/.agents/skills' '~/.qwen/skills')
  if [[ -L $repo/agents || -L $tree || ! -e $tree/.git || -L $tree/.git ]] ||
    ! pin=$(git -C "$repo" rev-parse --verify ":$prefix" 2>/dev/null) ||
    [[ $(git -C "$tree" rev-parse --verify HEAD 2>/dev/null) != "$pin" ]] ||
    ! git -C "$tree" diff --quiet "$pin" -- ||
    ! listing=$(git -C "$tree" --no-replace-objects -c core.quotepath=false ls-tree -r "$pin"); then
    zm_err "$where" "need a clean $prefix checkout at its recorded commit"
    return 1
  fi
  # Flatten each group into the skill name agents discover.
  while IFS= read -r line; do
    path=${line#*$'\t'}
    [[ $path == */SKILL.md ]] || continue
    dir=${path%/*} name=${dir##*/}
    if [[ ! $name =~ ^[A-Za-z0-9_-]+$ || -n ${skills[$name]:-} ]]; then
      zm_err "$where" "invalid or duplicate directory in the skills tree"
      return 1
    fi
    skills[$name]=$dir
  done <<<"$listing"
  ((${#skills[@]})) || { zm_err "$where" "the pinned tree contains no skills"; return 1; }
  while IFS= read -r line; do
    path=${line#*$'\t'}
    [[ $path != '"'* ]] || { zm_err "$where" "unsupported name in pinned tree"; return 1; }
    for name in "${!skills[@]}"; do
      dir=${skills[$name]}
      [[ $path == "$dir/"* ]] || continue
      mode=${line%% *} blob=${line#* blob } blob=${blob%%$'\t'*}
      source=$prefix/$path
      if [[ $mode != @(100644|100755) || $path == *'|'* || -n ${files[$path]:-} ]] ||
        ! zm_real_source "$repo" "$source"; then
        zm_err "$where" "unsafe, nested or missing file in the skills tree"
        return 1
      fi
      files[$path]=1 ZM_BLOBS[$source]=$blob
      for root in "${roots[@]}"; do
        target=$root/$name/${path#"$dir/"}
        if ! zm_plain_dest "$target" || zm_off_limits "$target"; then
          zm_err "$where" "destination protected from skills installation"
          return 1
        fi
        ZM_SKILL_DIRS[$target]=$root/$name
        ZM_FILES+=("${#ZM_ENTRIES[@]}|$target")
        ZM_ENTRIES+=("$where|seed|$source|$target|${mode#10}|copy|all")
      done
    done
  done <<<"$listing"
}

# Keep a local directory intact even if it only contains a helper. Never combine
# local and pinned sources. Rollback can remove files from an interrupted seed.
zm_preflight_skills() {
  local dest dir
  local -A existing=()
  declare -gA ZM_SKILL_KEEP=()
  ZM_SKILL_ERROR=''
  for dest in "${!ZM_SKILL_DIRS[@]}"; do
    dir=${ZM_SKILL_DIRS[$dest]}
    if [[ -z ${existing[$dir]:-} ]]; then
      if zm_link_in "$dir" >/dev/null || [[ -e $(zm_home_path "$dir") ]]; then
        existing[$dir]=keep
      else
        existing[$dir]=new
      fi
    fi
    [[ -z ${ZM_JOURNAL[$dest]:-}${ZM_SEEDED[$dest]:-} ]] || existing[$dir]=keep
  done
  for dest in "${!ZM_SKILL_DIRS[@]}"; do
    dir=${ZM_SKILL_DIRS[$dest]}
    [[ ${existing[$dir]} != keep ]] || ZM_SKILL_KEEP[$dest]=1
  done
}

# An interrupted copy must never advertise an incomplete set of support files.
zm_order_skills() {
  local row outcome dest
  local -a helpers=() markers=()
  for row in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r outcome _ dest _ <<<"$row"
    if [[ $outcome != create && -z ${ZM_SKILL_KEEP[$dest]:-} ]]; then
      ZM_SKILL_ERROR="Cannot install a complete set of files for ${ZM_SKILL_DIRS[$dest]}."
    fi
    if [[ $dest == */SKILL.md ]]; then markers+=("$row"); else helpers+=("$row"); fi
  done
  ZM_PLAN=("${helpers[@]}" "${markers[@]}")
}

# zm_prepare COMMAND JSON ARGS...: what `plan` and `apply` share before a file is decided.
# Reads the arguments, checks the never-manage list and every manifest, and picks the
# profile. Sets ZM_REPLACE_LINKS, ZM_ONLY, ZANMARCHY_REPO_DIR, ZM_PLAN_PROFILE and
# ZM_PLAN_PROFILE_SOURCE. Returns 2 with ZM_USAGE set for a usage error, before printing
# anything, and 1 after printing any other error.
zm_prepare() {
  local command=$1 json=$2 profile='' repo r
  local -a errors=() only=()
  shift 2
  ZM_REPLACE_LINKS=0 ZM_ONLY=''
  while (($#)); do
    case $1 in
      --profile) profile=${2:-}; shift 2 || { ZM_USAGE="--profile needs a value"; return 2; } ;;
      --profile=*) profile=${1#*=}; shift ;;
      --only) only+=("${2:-}"); shift 2 || shift ;;
      --only=*) only+=("${1#*=}"); shift ;;
      --replace-links) ZM_REPLACE_LINKS=1; shift ;;
      *) ZM_USAGE="$command takes only --profile, --only and --replace-links"; return 2 ;;
    esac
  done
  if ((${#only[@]})); then
    zm_check_only "${only[@]}" || return
  fi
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
  elif [[ -n $ZM_ONLY && ! -f $repo/config/apply.d/$ZM_ONLY ]]; then
    ZM_USAGE="there is no manifest config/apply.d/$ZM_ONLY"
    return 2
  elif ! zm_load_never_list "$repo"; then
    errors+=("never-manage|config/apply.d/never-manage.list is missing, unreadable or empty")
  else
    zm_read_manifests "$repo"
    if [[ $ZM_ONLY == skills ]]; then
      # Only generated entries belong in this explicitly selected module.
      if grep -qE '^[[:space:]]*[^#[:space:]]' "$repo/config/apply.d/skills"; then
        zm_err config/apply.d/skills "expected only the pinned skills"
      elif zm_skill_entries "$repo"; then
        zm_check_overlaps
      fi
    fi
    for r in "${ZM_ERRORS[@]}"; do errors+=("manifest|$r"); done
    if [[ -n $ZM_ONLY && $ZM_ONLY != skills ]] && ((!${#errors[@]})) && ! zm_is_program "$ZM_ONLY"; then
      errors+=("only|--only takes the manifest of a built program, such as rook, and config/apply.d/$ZM_ONLY is not one")
    fi
  fi
  if ((${#errors[@]} == 0)) && [[ $profile_source == detected ]]; then
    profile=$(zm_detect_profile 2>/dev/null)
    [[ $profile =~ ^(laptop|desktop|headless)$ ]] ||
      errors+=("profile|$ZM_PROFILE_ERROR; or give --profile laptop, desktop or headless")
  fi
  if ((${#errors[@]})); then zm_refuse "$command" "$json" "${errors[@]}"; return 1; fi
  declare -gA ZM_VALUES=()
  ZANMARCHY_REPO_DIR=$repo ZM_PLAN_PROFILE=$profile ZM_PLAN_PROFILE_SOURCE=$profile_source
  if [[ $command == install ]] && ! zm_install_check; then
    zm_refuse install "$json" "install|$ZM_PROBLEM"
    return 1
  fi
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
  # The pinned skills are seed-only. Listing every destination is sufficient
  # without embedding the same multi-megabyte datasets for each agent.
  [[ $ZM_ONLY != skills ]] || return 0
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
  [[ -n $1 ]] || { printf null; return; } # a marked line that was not looked at
  IFS=$ZM_SEP read -r outcome class dest source mode method private skipped reason path <<<"$1"
  diff=$(zm_plan_diff "$1")
  printf '{"destination":%s,"class":"%s","source":%s,"mode":%s,"method":%s,"outcome":"%s","reason":%s,"private":%s,"diff":%s}' \
    "$(zm_json_str "$dest")" "$class" "$( [[ $source == - ]] && echo null || zm_json_str "$source")" \
    "$( [[ $mode == - ]] && echo null || echo "\"$mode\"")" "$( [[ $method == - ]] && echo null || echo "\"$method\"")" \
    "$outcome" "$(zm_json_str "$reason")" "$( ((private)) && echo true || echo false)" \
    "$( [[ -n $diff ]] && zm_json_str "$diff" || echo null)"
}

zm_private_text() {
  ((ZM_CREATE_PRIVATE)) && echo 'create     ~/.config/zanmarchy/ (0700)'
  return 0
}

# The decisions as the inside of a JSON object, for `plan` and `apply`.
zm_plan_data() {
  if [[ $ZM_ACTION == install ]]; then zm_install_data; fi
  local r list='' links='' create update unchanged leave
  for r in "${ZM_PLAN[@]}"; do list+="${list:+,}$(zm_plan_json "$r")"; done
  for r in "${ZM_LINKS[@]}"; do links+="${links:+,}$(zm_json_str "$r")"; done
  read -r create update unchanged leave < <(zm_plan_counts)
  printf '"profile":"%s","profile_source":"%s","only":%s,' "$ZM_PLAN_PROFILE" "$ZM_PLAN_PROFILE_SOURCE" \
    "$([[ -n $ZM_ONLY ]] && zm_json_str "$ZM_ONLY" || echo null)"
  printf '"links":[%s],"files":[%s],"line":%s,"editor_line":%s,' \
    "$links" "$list" "$(zm_plan_json "$ZM_LINE")" "$(zm_plan_json "$ZM_EDITOR_LINE")"
  local hints=''
  for r in "${ZM_PRIVATE_NOTES[@]}"; do hints+="${hints:+,}$(zm_json_str "$r")"; done
  printf '"create_private_directory":%s,"private_notes":[%s],' "$(((ZM_CREATE_PRIVATE)) && echo true || echo false)" "$hints"
  printf '"package_note":%s,' "$([[ -n $ZM_PACKAGE_NOTE ]] && zm_json_str "$ZM_PACKAGE_NOTE" || echo null)"
  printf '"summary":{"create":%d,"update":%d,"unchanged":%d,"leave":%d}' "$create" "$update" "$unchanged" "$leave"
}

# zm_plan_command JSON ARGS...: the `plan` subcommand. Returns 2 with ZM_USAGE set for a
# usage error.
zm_plan_command() {
  local json=$1 r private _ create update unchanged leave
  zm_prepare "$ZM_ACTION" "$@" || return
  if ! zm_load_journal; then zm_refuse "$ZM_ACTION" "$json" "journal|$ZM_JOURNAL_ERROR"; return 1; fi
  zm_plan "$ZM_PLAN_PROFILE"
  if zm_only_problem; then zm_refuse "$ZM_ACTION" "$json" "only|$ZM_PROBLEM"; return 1; fi
  if ((json)); then zm_envelope "$ZM_ACTION" true "{$(zm_plan_data)}"; return 0; fi

  if [[ $ZM_ACTION == install ]]; then
    echo "zanmarchy install preview, profile $ZM_PLAN_PROFILE ($ZM_PLAN_PROFILE_SOURCE). This changes nothing."
    zm_install_text
  else
    echo "zanmarchy plan, profile $ZM_PLAN_PROFILE ($ZM_PLAN_PROFILE_SOURCE). This changes nothing; zanmarchy apply${ZM_ONLY:+ --only $ZM_ONLY} would do this:"
  fi
  for r in "${ZM_LINKS[@]}"; do
    printf '\nreplace    %s, a link, with a real copy of what it leads to. ~/dotfiles keeps its own\n' "$r"
  done
  for r in "${ZM_RECORDS[@]}"; do
    echo
    zm_plan_text "$r"
    IFS=$ZM_SEP read -r _ _ _ _ _ _ private _ <<<"$r"
    [[ $r != leave* && $private == 1 ]] && printf '           holds private values, so what changes is not shown\n'
    zm_plan_diff "$r"
  done
  read -r create update unchanged leave < <(zm_plan_counts)
  echo
  echo "$create to create, $update to update, $unchanged unchanged, $leave left alone."
  zm_private_text
  for r in "${ZM_PRIVATE_NOTES[@]}"; do echo "$r"; done
  [[ -z $ZM_PACKAGE_NOTE ]] || echo "$ZM_PACKAGE_NOTE"
  return 0
}
