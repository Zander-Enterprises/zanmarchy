# The decisions behind `zanmarchy plan`, and later `apply`: for one profile, what happens
# to each file the manifests name. Sourced after common.sh, never run. Reads; writes
# nothing, not even a temporary file. Rules: docs/apply.md
# shellcheck shell=bash

shopt -u patsub_replacement 2>/dev/null # '&' in a value is kept as it is

# The one edit to a file Omarchy seeds. The module lives in ~/.config/hypr/zanmarchy/
# (decided in docs/apply.md), never in the private folder.
ZM_HYPR_DEST='~/.config/hypr/hyprland.lua'
ZM_HYPR_ANCHOR='require("default.hypr.omarchy")'
ZM_HYPR_MARKER='-- zanmarchy:apply'
ZM_HYPR_LINE='require("hypr.zanmarchy.init") -- zanmarchy:apply'
# Where Omarchy's bootstrap finds the module that line loads.
ZM_INIT_DEST='~/.config/hypr/zanmarchy/init.lua'

ZM_SEP=$'\x1f'

# "~/a/b" as a path in $HOME.
zm_home_path() { printf '%s/%s' "$HOME" "${1#\~/}"; }

# Prints the first part of "~/..." below ~, the path itself included, that is a link.
zm_link_in() {
  local below=${1#\~/} path=$HOME part
  local -a parts
  IFS=/ read -r -a parts <<<"${below%/}"
  for part in "${parts[@]}"; do
    path+=/$part
    if [[ -L $path ]]; then printf '~%s' "${path#"$HOME"}"; return 0; fi
  done
  return 1
}

# The journal apply (#33) keeps. The first line is "# zanmarchy journal 1", then
# "sha256  private|-  ~/destination" per file; the last line for a destination counts.
# Plan only reads it. A missing journal means apply wrote nothing yet. Sets ZM_JOURNAL and
# ZM_JOURNAL_PRIVATE, or returns 1 with the problem in ZM_JOURNAL_ERROR.
ZM_JOURNAL_HEADER='# zanmarchy journal 1'
zm_load_journal() {
  local file=${XDG_STATE_HOME:-$HOME/.local/state}/zanmarchy/journal hash flag dest header="" bad=0
  ZM_JOURNAL=() ZM_JOURNAL_PRIVATE=() ZM_JOURNAL_ERROR=''
  [[ -e $file || -L $file ]] || return 0
  if [[ -L $file || ! -f $file ]]; then ZM_JOURNAL_ERROR="the journal $file is not a plain file"; return 1; fi
  if ! { IFS= read -r header || [[ -n $header ]]; } 2>/dev/null <"$file"; then
    ZM_JOURNAL_ERROR="the journal $file can't be read"
    return 1
  fi
  if [[ $header != "$ZM_JOURNAL_HEADER" ]]; then
    ZM_JOURNAL_ERROR="the journal $file does not start with '$ZM_JOURNAL_HEADER'"
    return 1
  fi
  while read -r hash flag dest || [[ -n $hash ]]; do
    [[ $hash == '#'* || -z $hash ]] && continue
    if [[ $hash =~ ^[0-9a-f]{64}$ && ($flag == private || $flag == -) && $dest == '~/'* ]]; then
      ZM_JOURNAL[$dest]=$hash ZM_JOURNAL_PRIVATE[$dest]=$flag
    else
      bad=$((bad + 1))
    fi
  done < <(tail -n +2 -- "$file")
  if ((bad)); then ZM_JOURNAL_ERROR="the journal $file has $bad lines that are not understood"; return 1; fi
}

# ~/.config/zanmarchy/values: name=value lines, never run as code.
zm_load_values() {
  local file=$HOME/.config/zanmarchy/values line
  ZM_VALUES=()
  [[ -f $file && -r $file ]] || return 0
  while IFS= read -r line || [[ -n $line ]]; do
    [[ $line =~ ^[[:space:]]*(#|$) || $line != *=* ]] && continue
    ZM_VALUES[$(zm_trim "${line%%=*}")]=${line#*=}
  done <"$file"
}

# zm_render SOURCE: sets ZM_RENDERED, or returns 1 with the missing names in ZM_MISSING.
# One pass, so a value is kept as it is even if it holds @@name@@ itself.
zm_render() {
  local rest name out='' re='@@([A-Za-z0-9_-]+)@@'
  ZM_RENDERED='' ZM_MISSING=''
  IFS= read -r -d '' rest <"$1"
  while [[ $rest =~ $re ]]; do
    name=${BASH_REMATCH[1]}
    out+=${rest%%"${BASH_REMATCH[0]}"*}
    rest=${rest#*"${BASH_REMATCH[0]}"}
    if [[ -n ${ZM_VALUES[$name]+set} ]]; then
      out+=${ZM_VALUES[$name]}
    else
      out+=${BASH_REMATCH[0]}
      [[ ", $ZM_MISSING, " == *", $name, "* ]] || ZM_MISSING+="${ZM_MISSING:+, }$name"
    fi
  done
  ZM_RENDERED=$out$rest
  [[ -z $ZM_MISSING ]]
}

# True if the file holds a NUL byte, which a rendered file can't keep.
zm_has_nul() { [[ $(tr -d '\0' <"$1" | wc -c) != "$(wc -c <"$1")" ]]; }

zm_mode_of() { printf '%04o' "$((8#$(stat -c %a -- "$1")))"; }

# zm_plan PROFILE: decides every file for that profile. Needs zm_load_never_list and
# zm_read_manifests to have run without errors. Sets ZM_PLAN, one record per file:
#   outcome class destination source mode method private skipped reason path
# joined by ZM_SEP. outcome is create, update, unchanged or leave. private is 1 for a
# rendered file or a machine override, whose content is never shown. skipped is 1 when
# the file could not be put in place (a link, a missing value, something else there).
# path is the file apply would read. ZM_LINE is the same record for the marked line.
zm_plan() {
  local p=$1 line idx target rank best i class source dest mode method profiles where
  local -a f
  local -A win=() winrank=()
  ZM_PLAN=()
  zm_load_values

  # Which entry decides each file: a file entry beats a folder entry, a deeper folder
  # beats a shallower one, and a profile entry beats one for `all`.
  for line in "${ZM_FILES[@]}"; do
    idx=${line%%|*} target=${line#*|}
    IFS='|' read -r -a f <<<"${ZM_ENTRIES[idx]}"
    zm_entry_profiles "${f[6]}" | grep -qx "$p" || continue
    [[ ${f[2]} == */ ]] && rank=0 || rank=1
    rank=$((rank * 100000 + ${#f[3]} * 10))
    [[ ${f[6]} == all ]] || rank=$((rank + 1))
    if [[ -z ${win[$target]:-} ]] || ((rank > winrank[$target])); then
      win[$target]=$idx winrank[$target]=$rank
    fi
  done

  for target in "${!win[@]}"; do
    IFS='|' read -r where class source dest mode method profiles <<<"${ZM_ENTRIES[${win[$target]}]}"
    [[ $source == */ ]] && source=$source${target#"$dest"}
    zm_decide "$class" "$target" "$source" "$mode" "$method"
  done
  for i in "${!ZM_ENTRIES[@]}"; do
    IFS='|' read -r where class source dest mode method profiles <<<"${ZM_ENTRIES[i]}"
    [[ $class == never ]] || continue
    zm_entry_profiles "$profiles" | grep -qx "$p" || continue
    ZM_PLAN+=("leave$ZM_SEP""never$ZM_SEP$dest$ZM_SEP-$ZM_SEP-$ZM_SEP-${ZM_SEP}0${ZM_SEP}0${ZM_SEP}never touched: Omarchy, a program or the user owns it$ZM_SEP")
  done
  ((${#ZM_PLAN[@]})) && mapfile -t ZM_PLAN < <(printf '%s\n' "${ZM_PLAN[@]}" | LC_ALL=C sort -t "$ZM_SEP" -k3,3)
  zm_decide_line
}

# zm_decide CLASS DEST SOURCE MODE METHOD: adds one record to ZM_PLAN.
zm_decide() {
  local class=$1 dest=$2 source=$3 mode=$4 method=$5 home link src private=0 now same
  local outcome reason skipped=0 override
  home=$(zm_home_path "$dest")
  src=$ZANMARCHY_REPO_DIR/$source
  # Rendered files, files apply journaled as private and, as a second guard (the manifest
  # check refuses them), anything in the private folder are never shown.
  [[ $method == render || ${ZM_JOURNAL_PRIVATE[$dest]:-} == private ]] && private=1
  [[ $dest == '~/.config/zanmarchy/'* ]] && private=1

  zm_record() { ZM_PLAN+=("$1$ZM_SEP$class$ZM_SEP$dest$ZM_SEP$source$ZM_SEP$mode$ZM_SEP$method$ZM_SEP$private$ZM_SEP$skipped$ZM_SEP$2$ZM_SEP$src"); }

  if link=$(zm_link_in "$dest"); then
    skipped=1
    zm_record leave "$link is a link; apply never writes through one"
    return
  fi
  # The machine's own copy wins over the repository's, whole and as it is. One that is a
  # link, or below one, or not a file, is never read, and neither copy is used.
  override="~/.config/zanmarchy/override/${dest#\~/}"
  if [[ -e $(zm_home_path "$override") || -L $(zm_home_path "$override") ]] || link=$(zm_link_in "$override"); then
    if link=$(zm_link_in "$override") || [[ ! -f $(zm_home_path "$override") || ! -r $(zm_home_path "$override") ]]; then
      private=1 skipped=1 source=$override
      if [[ -n ${link:-} ]]; then
        zm_record leave "the machine override $override can't be used: $link is a link. Replace it with a plain file or remove it"
      else
        zm_record leave "the machine override $override is not a plain file it can read. Replace it with one or remove it"
      fi
      return
    fi
    src=$(zm_home_path "$override") source=$override method=copy private=1
  fi

  if [[ -e $home && ! -f $home ]]; then
    skipped=1
    zm_record leave "something that is not a file is in its place"
    return
  fi
  if [[ -e $home && $class == seed ]]; then
    zm_record leave "seeded once and already present"
    return
  fi
  if [[ -e $home && ! -r $home ]]; then
    skipped=1
    zm_record leave "it can't be read, so it is not compared"
    return
  fi
  if [[ $method == render ]] && zm_has_nul "$src"; then
    skipped=1
    zm_record leave "$source holds a NUL byte, so it can't be rendered"
    return
  fi
  if [[ $method == render ]] && ! zm_render "$src"; then
    skipped=1
    zm_record leave "no value for $ZM_MISSING in ~/.config/zanmarchy/values"
    return
  fi
  if [[ ! -e $home ]]; then
    zm_record create ""
    return
  fi

  # An own file that exists.
  if [[ $method == render ]]; then
    cmp -s -- "$home" <(printf '%s' "$ZM_RENDERED") && same=1 || same=0
  else
    cmp -s -- "$home" "$src" && same=1 || same=0
  fi
  now=$(zm_mode_of "$home")
  if ((same)) && [[ $now == "$mode" ]]; then
    if [[ -n ${ZM_JOURNAL[$dest]:-} ]]; then reason=''; else reason="same as Zanmarchy's; apply will adopt it"; fi
    zm_record unchanged "$reason"
  elif [[ -n ${ZM_JOURNAL[$dest]:-} ]]; then
    if [[ $(sha256sum -- "$home") == "${ZM_JOURNAL[$dest]} "* ]]; then
      reason=''
      [[ $now == "$mode" ]] || reason="mode $now -> $mode"
      zm_record update "$reason"
    else
      zm_record leave "edited by the user since apply wrote it"
    fi
  else
    skipped=1
    if ((private)); then
      zm_record leave "edited by the user: apply didn't write it, so it is never replaced; move it first"
    elif ((same)); then
      zm_record leave "edited by the user: mode $now, Zanmarchy's is $mode"
    else
      zm_record leave "edited by the user: it differs from Zanmarchy's and apply didn't write it"
    fi
  fi
}

# The marked line in hyprland.lua. It comes last: only when the module it loads and every
# other Lua file apply installs will be in place. Sets ZM_LINE.
zm_decide_line() {
  local home link r outcome reason='' held='' init='' i
  local -a f
  home=$(zm_home_path "$ZM_HYPR_DEST")
  for r in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r -a f <<<"$r"
    [[ ${f[2]} == *.lua && ${f[1]} != never ]] || continue
    [[ ${f[2]} == "$ZM_INIT_DEST" && ${f[7]} == 0 ]] && init=1
    [[ ${f[7]} == 1 && -z $held ]] && held=${f[2]}
  done

  if link=$(zm_link_in "$ZM_HYPR_DEST"); then
    outcome=leave reason="$link is a link; apply never writes through one"
  elif [[ ! -f $home ]]; then
    outcome=leave reason="hyprland.lua is missing"
  elif grep -qF -- "$ZM_HYPR_MARKER" "$home"; then
    outcome=unchanged reason="the marked line is there"
    if [[ -n $held ]]; then
      # The line already loads these files: none changes until all can.
      for i in "${!ZM_PLAN[@]}"; do
        IFS=$ZM_SEP read -r -a f <<<"${ZM_PLAN[i]}"
        [[ ${f[2]} == *.lua && (${f[0]} == create || ${f[0]} == update) ]] || continue
        f[0]=leave f[8]="held: the marked line loads it, and $held can't be put in place"
        ZM_PLAN[i]=$(IFS=$ZM_SEP; printf '%s' "${f[*]}")
      done
    fi
  elif ! grep -qE '^[[:space:]]*require\("default\.hypr\.omarchy"\)' "$home"; then
    outcome=leave reason="no $ZM_HYPR_ANCHOR line to put it after"
  elif [[ -n $held ]]; then
    outcome=leave reason="$held can't be put in place, and the line comes last"
  elif [[ -z $init ]]; then
    outcome=leave reason="nothing installs the module it loads ($ZM_INIT_DEST)"
  else
    outcome=create
  fi
  ZM_LINE="$outcome${ZM_SEP}line$ZM_SEP$ZM_HYPR_DEST$ZM_SEP-$ZM_SEP-$ZM_SEP-${ZM_SEP}0${ZM_SEP}0$ZM_SEP$reason$ZM_SEP$home"
}

# zm_plan_diff RECORD: the diff for a record, or nothing. Never for private content, and
# never for a file apply leaves alone without having compared it.
zm_plan_diff() {
  local -a f
  local home now
  IFS=$ZM_SEP read -r -a f <<<"$1"
  home=$(zm_home_path "${f[2]}")
  if [[ ${f[1]} == line ]]; then
    [[ ${f[0]} == create ]] || return 0
    diff -u --label "${f[2]}" --label "${f[2]}" -- "$home" <(awk -v line="$ZM_HYPR_LINE" \
      '{ print } !done && /^[[:space:]]*require\("default\.hypr\.omarchy"\)/ { print line; done = 1 }' "$home")
    return 0
  fi
  [[ ${f[6]} == 0 ]] || return 0
  case ${f[0]} in
    create) diff -u --label /dev/null --label "${f[2]}" -- /dev/null "${f[9]}" ;;
    update | leave)
      [[ ${f[0]} == update || ${f[8]} == "edited by the user"* ]] || return 0
      diff -u --label "${f[2]}" --label "${f[3]}" -- "$home" "${f[9]}"
      now=$(zm_mode_of "$home")
      [[ $now == "${f[4]}" ]] || printf 'mode %s -> %s\n' "$now" "${f[4]}"
      ;;
  esac
  return 0
}

# zm_plan_command JSON ARGS...: the `plan` subcommand. Returns 2 with ZM_USAGE set for a
# usage error, before printing anything.
zm_plan_command() {
  local json=$1 profile='' repo r outcome n_create=0 n_update=0 n_unchanged=0 n_leave=0
  local -a f errors=()
  shift
  while (($#)); do
    case $1 in
      --profile) profile=${2:-}; shift 2 || { ZM_USAGE="--profile needs a value"; return 2; } ;;
      --profile=*) profile=${1#*=}; shift ;;
      *) ZM_USAGE="plan takes only --profile"; return 2 ;;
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
  declare -gA ZM_JOURNAL=() ZM_JOURNAL_PRIVATE=() ZM_VALUES=()
  if ((${#errors[@]} == 0)) && ! zm_load_journal; then errors+=("journal|$ZM_JOURNAL_ERROR"); fi
  if ((${#errors[@]})); then
    if ((json)); then zm_envelope plan false null "${errors[@]}"; else
      for r in "${errors[@]}"; do echo "zanmarchy plan: ${r#*|}"; done
      echo "Nothing was planned."
    fi
    return 1
  fi

  ZANMARCHY_REPO_DIR=$repo
  zm_plan "$profile"

  for r in "${ZM_PLAN[@]}"; do
    case ${r%%"$ZM_SEP"*} in
      create) n_create=$((n_create + 1)) ;; update) n_update=$((n_update + 1)) ;;
      unchanged) n_unchanged=$((n_unchanged + 1)) ;; leave) n_leave=$((n_leave + 1)) ;;
    esac
  done

  if ((json)); then
    local list='' sep='' data
    for r in "${ZM_PLAN[@]}"; do list+="$sep$(zm_plan_json "$r")"; sep=,; done
    data="{\"profile\":\"$profile\",\"profile_source\":\"$profile_source\",\"files\":[$list],\"line\":$(zm_plan_json "$ZM_LINE")"
    data+=",\"summary\":{\"create\":$n_create,\"update\":$n_update,\"unchanged\":$n_unchanged,\"leave\":$n_leave}}"
    zm_envelope plan true "$data"
    return 0
  fi

  echo "zanmarchy plan, profile $profile ($profile_source). This changes nothing; zanmarchy apply would do this:"
  for r in "${ZM_PLAN[@]}" "$ZM_LINE"; do
    IFS=$ZM_SEP read -r -a f <<<"$r"
    echo
    outcome=${f[0]}
    [[ $outcome == leave ]] && outcome="left alone"
    if [[ ${f[1]} == line ]]; then
      printf '%-10s %s: the line %s\n' "$outcome" "${f[2]}" "$ZM_HYPR_LINE"
    elif [[ ${f[1]} == never ]]; then
      printf '%-10s %s\n' "$outcome" "${f[2]}"
    else
      printf '%-10s %s  (%s, %s, from %s)\n' "$outcome" "${f[2]}" "${f[1]}" "${f[4]}" "${f[3]}"
    fi
    [[ -n ${f[8]} ]] && printf '           %s\n' "${f[8]}"
    [[ ${f[6]} == 1 && ${f[0]} != leave ]] && printf '           holds private values, so what changes is not shown\n'
    zm_plan_diff "$r"
  done
  echo
  echo "$n_create to create, $n_update to update, $n_unchanged unchanged, $n_leave left alone."
  return 0
}

zm_plan_json() {
  local -a f
  local diff
  IFS=$ZM_SEP read -r -a f <<<"$1"
  diff=$(zm_plan_diff "$1")
  printf '{"destination":%s,"class":"%s","source":%s,"mode":%s,"method":%s,"outcome":"%s","reason":%s,"private":%s,"diff":%s}' \
    "$(zm_json_str "${f[2]}")" "${f[1]}" "$( [[ ${f[3]} == - ]] && echo null || zm_json_str "${f[3]}")" \
    "$( [[ ${f[4]} == - ]] && echo null || echo "\"${f[4]}\"")" "$( [[ ${f[5]} == - ]] && echo null || echo "\"${f[5]}\"")" \
    "${f[0]}" "$(zm_json_str "${f[8]}")" "$( ((f[6])) && echo true || echo false)" \
    "$( [[ -n $diff ]] && zm_json_str "$diff" || echo null)"
}
