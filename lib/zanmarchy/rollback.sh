# `zanmarchy verify` and `zanmarchy rollback`. Sourced after engine.sh, plan.sh and apply.sh.
# The undo itself is restore.sh, from the run's backup folder. Rules: docs/apply.md
# shellcheck shell=bash disable=SC2088,SC2154

# Where apply keeps its journal and backups.
zm_state_dir() { printf '%s/zanmarchy' "${XDG_STATE_HOME:-$HOME/.local/state}"; }

# Both commands need the never-manage list before they look at a recorded path.
zm_need_never_list() {
  local repo
  repo=$(zm_find_repo "$here") && zm_load_never_list "$repo" ||
    zm_problem "the never-manage list can't be read; set ZANMARCHY_REPO to the checkout"
}

# True if a recorded "~/..." is a path apply could have written.
zm_recorded_dest() {
  zm_plain_dest "$1" && [[ $1 != */ && $1 != *[[:cntrl:]]* ]] && ! zm_off_limits "$1" && ! zm_private_folder "$1"
}

# --- verify. Reads only.

# Sets ZM_MODE, the mode of each journaled file, from the records of the runs not undone.
# The journal holds none. ZM_SAME is what to call a file that is as its run left it:
# kept-stricter if that run held a permission back from it, or from a file in the folder.
zm_recorded_modes() {
  local run kind new mode dest held
  declare -gA ZM_MODE=() ZM_SAME=()
  for run in "$(zm_state_dir)"/backups/*; do
    [[ $run != *.partial && -f $run/actions && ! -e $run/restored ]] || continue
    held=''
    [[ ! -f $run/kept ]] || held=$'\n'$(<"$run/kept")$'\n'
    while IFS=$'\t' read -r kind _ new mode _ dest; do
      [[ $kind == @(adopt|create|update|line) && -n $dest && $mode == @(0*|dir) && ${ZM_JOURNAL[$dest]:-} == "$new" ]] ||
        continue
      ZM_MODE[$dest]=$mode ZM_SAME[$dest]=unchanged
      [[ $held != *$'\n'"$dest"$'\n'* && ($mode != dir || $held != *$'\n'"$dest/"*) ]] || ZM_SAME[$dest]=kept-stricter
    done <"$run/actions"
  done
}

# True if apply, asked to give FILE the recorded MODE, would leave the mode it has.
zm_apply_keeps() {
  local now
  now=$(zm_mode_of "$1")
  [[ $(zm_kept_mode "$2" "$now") == "$now" ]]
}

# Sets ZM_STATUS for one journaled path.
zm_verify_file() {
  local dest=$1 home got
  home=$(zm_home_path "$dest")
  if zm_link_in "$dest" >/dev/null; then ZM_STATUS=not-a-file
  elif [[ ! -e $home ]]; then ZM_STATUS=missing
  elif [[ $dest == "$ZM_FOLDER" && ! -d $home || $dest != "$ZM_FOLDER" && ! -f $home ]]; then ZM_STATUS=not-a-file
  else
    got=$(zm_hash "$home" 2>/dev/null)
    if [[ -z $got ]]; then ZM_STATUS=unreadable
    elif [[ $got != "${ZM_JOURNAL[$dest]}" ]]; then ZM_STATUS=changed
    # The folder's hash holds its files' modes.
    elif [[ $dest == "$ZM_FOLDER" ]]; then ZM_STATUS=${ZM_SAME[$dest]:-unchanged}
    elif [[ -z ${ZM_MODE[$dest]:-} ]]; then ZM_STATUS=no-mode
    elif zm_mode_was "$home" "${ZM_MODE[$dest]}"; then ZM_STATUS=${ZM_SAME[$dest]}
    elif zm_apply_keeps "$home" "${ZM_MODE[$dest]}"; then ZM_STATUS=kept-stricter
    else ZM_STATUS=mode; fi
  fi
}

# Sets ZM_UNFINISHED: runs of apply or of an undo that were cut short.
zm_unfinished_runs() {
  local run
  ZM_UNFINISHED=()
  for run in "$(zm_state_dir)"/backups/*; do
    [[ -d $run && $run != *.partial && ! -e $run/restored ]] || continue
    [[ -e $run/done && ! -e $run/undoing ]] || ZM_UNFINISHED+=("${run##*/}")
  done
}

# Sets ZM_PANE_RULES, "command:text" for each editor command that editor.bash swaps in
# Omarchy's layout functions. Read from the installed file: the list is written only there.
zm_pane_rules() {
  local line
  ZM_PANE_RULES=()
  line=$(grep -D skip -F ') arg=n' -- "$(zm_home_path "$ZM_EDITOR_DEST")" 2>/dev/null)
  while [[ $line =~ \"([a-z]+):([^\"]+)\"(.*) ]]; do
    ZM_PANE_RULES+=("${BASH_REMATCH[1]}:${BASH_REMATCH[2]}")
    line=${BASH_REMATCH[3]}
  done
  ((${#ZM_PANE_RULES[@]}))
}

# Sets ZM_BODY, the last definition of NAME in Omarchy's fns/ files, which is the one a
# shell keeps. The files are read, never run. Fails with ZM_LAYOUT saying why.
zm_omarchy_function() {
  local dir=${OMARCHY_PATH:-/usr/share/omarchy}/default/bash/fns
  ZM_BODY='' ZM_LAYOUT=missing
  [[ -e $dir ]] || return 1
  ZM_BODY=$(awk -v head="$1() {" '
    $0 == head { inside = 1; body = "" }
    inside { body = body $0 "\n" }
    $0 == "}" { inside = 0 }
    END { printf "%s", body }' "$dir"/* 2>/dev/null) || { ZM_LAYOUT=unreadable; return 1; }
  [[ -n $ZM_BODY ]]
}

# Sets ZM_LAYOUT for one "command:text" rule: does that command still type the text?
zm_check_layout() {
  local name=${1%%:*} text=${1#*:} tool=herdr line
  [[ $name != td* ]] || tool=tmux
  ZM_LAYOUT=not-checked
  type -P "$tool" >/dev/null || return 0
  zm_omarchy_function "$name" || return 0
  ZM_LAYOUT=matches
  while IFS= read -r line; do
    [[ $(zm_trim "$line") != "$tool "*"\"$text\""* ]] || return 0
  done <<<"$ZM_BODY"
  ZM_LAYOUT=drifted
}

# Sets ZM_LAYOUTS (JSON, null if they could not be checked), ZM_LAYOUT_TEXT and
# ZM_LAYOUT_ERRORS. A PC without editor.bash in its journal has nothing to check.
zm_verify_layouts() {
  local rule name why list=''
  ZM_LAYOUTS='[]' ZM_LAYOUT_TEXT='' ZM_LAYOUT_ERRORS=()
  [[ -n ${ZM_JOURNAL[$ZM_EDITOR_DEST]:-} ]] || return 0
  zm_pane_rules || {
    ZM_LAYOUTS=null
    ZM_LAYOUT_TEXT="not checked  Omarchy's layout commands: $ZM_EDITOR_DEST can't be read, or has no list of them"$'\n'
    return 0
  }
  for rule in "${ZM_PANE_RULES[@]}"; do
    name=${rule%%:*}
    zm_check_layout "$rule"
    list+="${list:+,}{\"command\":\"$name\",\"status\":\"$ZM_LAYOUT\"}"
    case $ZM_LAYOUT in
      matches) continue ;;
      not-checked) why="its tmux or herdr is not installed" ;;
      drifted) why="Omarchy's no longer types \"${rule#*:}\", so its pane gets Omarchy's editor" ;;
      missing) why="Omarchy has no such function that verify can read" ;;
      unreadable) why="Omarchy's shell functions can't be read" ;;
    esac
    ZM_LAYOUT_TEXT+="$(printf '%-12s %s: %s' "${ZM_LAYOUT/-/ }" "$name" "$why")"$'\n'
    [[ $ZM_LAYOUT == not-checked ]] || ZM_LAYOUT_ERRORS+=("$ZM_LAYOUT|$name: $why")
  done
  ZM_LAYOUTS="[$list]"
}

# zm_verify_command JSON ARGS...: returns 2 with ZM_USAGE set for a usage error.
zm_verify_command() {
  local json=$1 dest run id total=0 differ=0 stricter=0 yours=0 files='' runs='' text=''
  local -a errors=()
  shift
  (($# == 0)) || { ZM_USAGE="verify takes no arguments"; return 2; }
  zm_need_never_list || { zm_refuse verify "$json" "verify|$ZM_PROBLEM"; return 1; }
  zm_load_journal || { zm_refuse verify "$json" "journal|$ZM_JOURNAL_ERROR"; return 1; }
  zm_unfinished_runs
  [[ -f $(zm_state_dir)/journal ]] || {
    zm_refuse verify "$json" "journal|there is no journal: apply has written nothing here, or its journal is gone${ZM_UNFINISHED:+. Cut short: the run ${ZM_UNFINISHED[*]}}"
    return 1
  }
  zm_recorded_modes

  while IFS= read -r dest; do
    [[ -n $dest ]] || continue
    zm_recorded_dest "$dest" || { zm_refuse verify "$json" "journal|the journal names $dest, which apply never writes"; return 1; }
    zm_verify_file "$dest"
    total=$((total + 1))
    # A seed is the owner's: what they did with it is named, never a fault.
    [[ -z ${ZM_SEEDED[$dest]:-} || $ZM_STATUS == @(unchanged|kept-stricter) ]] || ZM_STATUS=yours
    files+="${files:+,}{\"destination\":$(zm_json_str "$dest"),\"status\":\"$ZM_STATUS\"}"
    [[ $ZM_STATUS != unchanged ]] || continue
    # Named, but not a difference.
    if [[ $ZM_STATUS == kept-stricter ]]; then
      stricter=$((stricter + 1))
      text+="kept stricter  $dest"$'\n'
      continue
    fi
    if [[ $ZM_STATUS == yours ]]; then
      yours=$((yours + 1))
      text+="yours       $dest"$'\n'
      continue
    fi
    differ=$((differ + 1))
    errors+=("$ZM_STATUS|$dest")
    text+=$(printf '%-11s %s' "$ZM_STATUS" "$dest")
    [[ $ZM_STATUS != no-mode ]] || text+="  (no record holds its mode, so a later chmod can't be ruled out)"
    text+=$'\n'
  done < <(printf '%s\n' "${!ZM_JOURNAL[@]}" | LC_ALL=C sort)

  for id in "${ZM_UNFINISHED[@]}"; do
    runs+="${runs:+,}$(zm_json_str "$id")"
    errors+=("unfinished|the run $id was cut short")
    text+="unfinished  the run $id was cut short: finish it with apply, or undo it with rollback"$'\n'
  done

  zm_verify_layouts
  errors+=("${ZM_LAYOUT_ERRORS[@]}")

  if ((json)); then
    zm_envelope verify "$( ((${#errors[@]})) && echo false || echo true)" "{\"files\":[$files],\"unfinished\":[$runs],\"layouts\":$ZM_LAYOUTS}" "${errors[@]}"
  else
    printf '%s' "$text$ZM_LAYOUT_TEXT"
    local seeds=''
    ((!yours)) || seeds="$yours yours, "
    echo "$total recorded, $((total - differ - stricter - yours)) unchanged, $stricter kept stricter, $seeds$differ differ."
  fi
  ((${#errors[@]} == 0))
}

# --- rollback: nothing is written until the record and every backup have passed

# Sets ZM_RUN to the newest run that isn't undone. Whatever is wrong with it, an older
# one is never taken instead.
zm_last_run() {
  local run
  ZM_RUN=''
  for run in "$ZM_STATE"/backups/*; do
    [[ $run == *.partial || (! -e $run && ! -L $run) || -e $run/restored ]] || ZM_RUN=$run
  done
  [[ -n $ZM_RUN ]]
}

# The record and the scripts are whole.
zm_check_scripts() {
  local file
  for file in actions restore.sh swap.sh; do
    [[ -f $ZM_RUN/$file && ! -L $ZM_RUN/$file && -r $ZM_RUN/$file ]] || { zm_problem "$file is missing or not a plain file"; return; }
  done
  [[ -z $(tail -c1 -- "$ZM_RUN/actions") ]] || { zm_problem "the record is half written"; return; }
  bash -n "$ZM_RUN/restore.sh" 2>/dev/null && [[ $(tail -n1 -- "$ZM_RUN/restore.sh") == 'echo "Undone: run $id."' ]] &&
    bash -c 'source "$1" && declare -F zm_clean_staged' _ "$ZM_RUN/swap.sh" >/dev/null 2>&1 ||
    zm_problem "restore.sh or swap.sh is damaged"
}

# zm_row_is_sound KIND OLD NEW MODE FLAG: the fields fit the kind of step.
zm_row_is_sound() {
  local hash='^[0-9a-f]{64}$'
  [[ $4 =~ ^(-|file|dir|0[0-7]{3})$ && $5 == @(private|-) ]] || return 1
  case $1 in
    link) [[ $2 != - && $3 =~ $hash && $4 == @(file|dir) ]] ;;
    dir) [[ $2$3 == -- ]] ;;
    adopt | create) [[ $2 == - && $3 =~ $hash ]] ;;
    update | line | unline) [[ $2 =~ $hash && $3 =~ $hash ]] ;;
    seed) [[ $2$3$4$5 == ---- ]] ;;
    *) return 1 ;;
  esac
}

# zm_saved_list NAME HASH: a folder listing of the run is what the record says.
zm_saved_list() {
  [[ -f $ZM_RUN/$1 && ! -L $ZM_RUN/$1 && $(zm_sha <"$ZM_RUN/$1") == "$2" ]] || zm_problem "$1 is missing or damaged"
}

# zm_saved_copy PATH-BELOW-HOME HASH: the backup is a real file with the old content.
zm_saved_copy() {
  zm_real_source "$ZM_RUN/files" "$1" && [[ $(zm_sha <"$ZM_RUN/files/$1") == "$2" ]] ||
    zm_problem "the backup of ~/$1 is missing or damaged"
}

# zm_saved_folder HASH: every file of the old folder has its copy, the private ones apart.
zm_saved_folder() {
  local hash mode path private=''
  # The folder's last line counts, as when apply reads the journal.
  if [[ $(grep -F -- "  $ZM_FOLDER" "$ZM_RUN/journal.before" 2>/dev/null | tail -n1) == *"  private  "* ]]; then
    private=$(zm_private_paths "$1" "$(<"$ZM_RUN/folder.old")") || { zm_problem "folder.private is missing"; return; }
  fi
  while IFS=$'\t' read -r hash mode path; do
    [[ -n $path && $hash != d ]] || continue
    [[ /$path/ != */../* ]] || { zm_problem "folder.old leads out of the folder"; return; }
    grep -qxF -- "$path" <<<"$private" && continue
    zm_saved_copy "${ZM_FOLDER#\~/}/$path" "$hash" || return
  done <"$ZM_RUN/folder.old"
}

# zm_check_saved KIND MODE FLAG OLD NEW DEST: what undoing this step needs is there.
zm_check_saved() {
  case $1-$2 in
    create-dir) zm_saved_list folder.new "$5" ;;
    update-dir) zm_saved_list folder.old "$4" && zm_saved_list folder.new "$5" && zm_saved_folder "$4" ;;
    update-* | line-* | unline-*) [[ $3 == private ]] || zm_saved_copy "${6#\~/}" "$4" ;;
  esac
}

# A restore.sh from before modes counted would undo a later chmod without a word.
# zm_check_mode KIND NEW MODE DEST
zm_check_mode() {
  local home
  home=$(zm_home_path "$4")
  [[ $1 == @(create|update|line|unline) && $3 != dir && -f $home ]] || return 0
  grep -q zm_mode_was "$ZM_RUN/restore.sh" && return
  [[ $(zm_hash "$home") != "$2" ]] || zm_mode_was "$home" "$3" ||
    zm_problem "the mode of $4 is not the recorded one ($3), and this run's restore.sh is too old to keep it"
}

# Every line of the record, and what it needs. Sets ZM_ROW_NEW, the new hash by path.
zm_check_rows() {
  local row tabs kind old new mode flag dest
  declare -gA ZM_ROW_NEW=()
  while IFS= read -r row; do
    tabs=${row//[!$'\t']/}
    IFS=$'\t' read -r kind old new mode flag dest <<<"$row"
    ((${#tabs} == 5)) && zm_row_is_sound "$kind" "$old" "$new" "$mode" "$flag" &&
      { zm_recorded_dest "$dest" ||
        [[ $kind == dir && $mode == dir && $flag == - && $dest == '~/.config/zanmarchy' ]] && ! zm_off_limits "$dest"; } ||
      { zm_problem "the record has a line that can't be trusted: ${dest:-$row}"; return; }
    zm_check_saved "$kind" "$mode" "$flag" "$old" "$new" "$dest" && zm_check_mode "$kind" "$new" "$mode" "$dest" || return
    # A seed's note writes nothing, so it names no hash and vouches for no backup.
    [[ $kind == seed ]] || ZM_ROW_NEW[$dest]=$new
  done < <(tail -n +3 -- "$ZM_RUN/actions")
}

# A backup that no line names means lines were lost.
zm_check_backup_extras() {
  local file dest
  [[ -d $ZM_RUN/files && ! -L $ZM_RUN/files ]] || { zm_problem "the backup folder files/ is missing or a link"; return; }
  while IFS= read -r -d '' file; do
    dest='~/'${file#"$ZM_RUN/files/"}
    [[ -n ${ZM_ROW_NEW[$dest]:-} || ($dest == "$ZM_FOLDER"/* && -n ${ZM_ROW_NEW[$ZM_FOLDER]:-}) ]] ||
      { zm_problem "there is a backup of $dest that the record does not name"; return; }
  done < <(find "$ZM_RUN/files" ! -type d -print0)
}

# The journal without the notes that rollback leaves.
zm_journal_history() { [[ ! -f $1 ]] || grep -Ev '^# (rollback|removed) ' -- "$1"; }

# True if a file the run wrote or adopted holds what its record gives it, so it was journaled.
zm_landed() {
  local kind new dest
  while IFS=$'\t' read -r kind _ new _ _ dest; do
    [[ $kind == @(adopt|create|update|line) && $(zm_hash "$(zm_home_path "$dest")") == "$new" ]] && return
  done <"$ZM_RUN/actions"
  return 1
}

# The journal and the run's copy of the one before it fit the record.
zm_check_journal() {
  local journal before id hash flag dest
  zm_load_journal || { zm_problem "$ZM_JOURNAL_ERROR"; return; }
  journal=$(zm_journal_history "$ZM_STATE/journal") before=$(zm_journal_history "$ZM_RUN/journal.before")
  while read -r _ _ id _; do
    [[ ! $id > ${ZM_RUN##*/} ]] || { zm_problem "the record of the newer run $id is missing"; return; }
  done < <(grep '^# run ' <<<"$journal")
  # A finished run that put a file in place left a journal.
  [[ -f $ZM_STATE/journal || ! -e $ZM_RUN/done || -e $ZM_RUN/undoing ]] || ! zm_landed ||
    { zm_problem "the journal is missing"; return; }
  # A run that was cut short may not be in the journal yet.
  if ! grep -qxF -- "$ZM_RUN_INFO" <<<"$journal"; then
    # A stopped undo of a first run leaves a journal with only the header and its notes.
    [[ ! -f $ZM_STATE/journal ]] || before=${before:-$ZM_JOURNAL_HEADER}
    [[ $journal == "$before" ]] || zm_problem "the journal or journal.before is missing or damaged"
    return
  fi
  [[ ${journal%%$'\n'"$ZM_RUN_INFO"*} == "${before:-$ZM_JOURNAL_HEADER}" ]] ||
    { zm_problem "the journal or journal.before is missing or damaged"; return; }
  while read -r hash flag dest; do
    [[ $hash$flag != '#seed' ]] || continue
    [[ $hash != '#' ]] || break
    [[ ${ZM_ROW_NEW[$dest]:-} == "$hash" ]] || { zm_problem "the journal names $dest, and the record does not"; return; }
  done <<<"${journal#*$'\n'"$ZM_RUN_INFO"$'\n'}"
}

zm_check_run() {
  [[ -d $ZM_RUN && ! -L $ZM_RUN ]] || { zm_problem "it is not a folder"; return; }
  zm_check_scripts && zm_read_record "$ZM_RUN" && zm_check_rows && zm_check_backup_extras && zm_check_journal
}

# Prints the run's restore.sh output as JSON data.
zm_rollback_data() {
  local run=$1 finished=$2 line back='' gone='' kept=''
  while IFS= read -r line; do
    case $line in
      'back  '*) back+="${back:+,}$(zm_json_str "${line#back  }")" ;;
      'gone  '*) gone+="${gone:+,}$(zm_json_str "${line#gone  }")" ;;
      'kept  '*) kept+="${kept:+,}$(zm_json_str "${line#kept  }")" ;;
    esac
  done <<<"$3"
  printf '{"run":%s,"finished":%s,"restored":[%s],"removed":[%s],"kept":[%s],"output":%s}' \
    "$(zm_json_str "$run")" "$finished" "$back" "$gone" "$kept" "$(zm_json_str "$3")"
}

# zm_rollback_command JSON ARGS...: returns 2 with ZM_USAGE set for a usage error.
zm_rollback_command() {
  local json=$1 run out='' rc finished=false none="there is no apply to roll back"
  local -a errors=()
  shift
  (($# == 0)) || { ZM_USAGE="rollback takes no arguments"; return 2; }
  ZM_PROBLEM=''
  zm_need_never_list && zm_check_home || { zm_refuse rollback "$json" "rollback|$ZM_PROBLEM"; return 1; }
  [[ -d $(zm_state_dir)/backups ]] || { zm_refuse rollback "$json" "rollback|$none"; return 1; }
  zm_open_state || { zm_refuse rollback "$json" "rollback|$ZM_PROBLEM"; return 1; }
  zm_last_run || { zm_refuse rollback "$json" "rollback|$none"; return 1; }
  run=$ZM_RUN
  zm_check_run || { zm_refuse rollback "$json" "record|the run ${run##*/} in $run can't be rolled back: $ZM_PROBLEM"; return 1; }

  # restore.sh takes the lock itself, and looks again for a newer run.
  exec {ZM_LOCK}>&-
  trap '' PIPE # a closed pipe must not stop the undo halfway
  if ((json)); then
    out=$(bash "$run/restore.sh" 2>&1)
  else
    echo "zanmarchy rollback of the run ${run##*/}."
    bash "$run/restore.sh"
  fi
  rc=$?
  ((rc == 0)) || errors+=("rollback|not everything was rolled back; see what is listed as kept or not finished")
  if [[ -e $run/restored ]]; then
    finished=true
    zm_open_state && zm_write_journal "# rollback ${run##*/}" ||
      errors+=("journal|the files are rolled back, but the journal could not note it: $ZM_PROBLEM")
  fi

  if ((json)); then
    zm_envelope rollback "$( ((${#errors[@]})) && echo false || echo true)" "$(zm_rollback_data "$run" "$finished" "$out")" "${errors[@]}"
  else
    ((${#errors[@]} == 0)) || printf 'zanmarchy rollback: %s\n' "${errors[@]#*|}"
    ((rc == 0)) || echo "A kept file is yours to merge by hand. The old files are in $run/files."
  fi
  ((${#errors[@]} == 0))
}
