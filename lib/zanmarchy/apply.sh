# The writing half of `zanmarchy apply`: carries out what engine.sh decided. Sourced after
# it and plan.sh, never run. Every file is swapped in whole by one rename, and only after every backup
# and every new file is complete, checked and on the disk. Rules: docs/apply.md
# shellcheck shell=bash

# A run's record, "actions" in its backup folder: this line, a "# run" line, then one line
# per step in the order it is taken, with the fields kind, old, new, mode, flag and
# ~/destination between tabs.
#   link    a link into ~/dotfiles becomes a real copy; old is its target, mode dir or file
#   adopt   already the same as Zanmarchy's; only journaled
#   seed    a seed, written by this run or found there; only noted in the journal
#   dir     an empty first-install folder or a parent of a new file
#   create, update   a file, with the hashes before and after; or, with mode dir, ZM_FOLDER
#   unline  the marked line is taken out of hyprland.lua, as init.lua is missing
#   line    a marked line is added
# flag is private or -, as in the journal. A run with a step for ZM_FOLDER also has
# folder.old and folder.new, what it held and holds (zm_folder_list), and folder.private,
# the paths in folder.new with private content. "kept" lists the files a permission was
# held back from, for verify. Beside those are files/ (the old files by
# their path below ~), journal.before, restore.sh and the swap.sh it uses. "done" marks a
# closed run, "undoing" a started undo, "restored" a finished one, and "swapped-update" and
# "swapped-restore" that ZM_FOLDER's swap was about to happen (zm_swap_folder).
ZM_RUN_HEADER='# zanmarchy run 1'
ZM_ROWS=()

zm_problem() { ZM_PROBLEM=$1; return 1; }

# --- before anything is written

# Apply runs only in the home folder the user database gives this user.
zm_check_home() {
  local entry want
  entry=$(getent passwd "$EUID") || { zm_problem "the user database has no entry for this user"; return; }
  IFS=: read -r _ _ _ _ _ want _ <<<"$entry"
  [[ $HOME == "$want" ]] || { zm_problem "HOME is $HOME, but this user's home folder is $want"; return; }
  [[ $HOME == /?* && -d $HOME && ! -L $HOME && -O $HOME && -w $HOME ]] ||
    zm_problem "HOME ($HOME) is not a plain folder this user owns and can write"
}

# Makes the state folder (0700) if needed and locks it, so one apply runs at a time.
# Sets ZM_STATE.
zm_open_state() {
  local below link old_umask
  ZM_STATE=${XDG_STATE_HOME:-$HOME/.local/state}/zanmarchy
  below="~${ZM_STATE#"$HOME"}"
  if [[ $ZM_STATE != "$HOME"/?* || $below == *//* || $below/ == */../* || $below/ == */./* || $below == *[[:cntrl:]]* ]]; then
    zm_problem "the state folder $ZM_STATE is not below HOME"
    return
  fi
  if zm_private_folder "$below"; then zm_problem "the state folder overlaps private configuration"; return; fi
  if link=$(zm_link_in "$below/backups"); then zm_problem "the state folder is behind a link, $link"; return; fi
  if zm_off_limits "$below"; then zm_problem "the state folder $ZM_STATE is on the never-manage list"; return; fi
  old_umask=$(umask)
  ZM_UMASK=$old_umask
  mkdir -p -- "${ZM_STATE%/*}" || { zm_problem "can't make ${ZM_STATE%/*}"; return; }
  umask 077 # backups and staged files are private from their first byte
  [[ -d $ZM_STATE ]] || mkdir -- "$ZM_STATE" || { zm_problem "can't make $ZM_STATE"; return; }
  [[ -O $ZM_STATE ]] || { zm_problem "$ZM_STATE belongs to another user"; return; }
  [[ $(zm_mode_of "$ZM_STATE") == 0700 ]] || chmod 0700 -- "$ZM_STATE" || { zm_problem "can't make $ZM_STATE private"; return; }
  [[ -d $ZM_STATE/backups ]] || mkdir -- "$ZM_STATE/backups" || { zm_problem "can't make $ZM_STATE/backups"; return; }
  [[ ! -L $ZM_STATE/lock ]] && exec {ZM_LOCK}>>"$ZM_STATE/lock" || { zm_problem "can't open $ZM_STATE/lock"; return; }
  flock -n "$ZM_LOCK" || zm_problem "another zanmarchy apply is running"
}

# --- the steps

# zm_add KIND OLD NEW MODE FLAG DEST [SOURCE METHOD]: one step, joined by ZM_SEP.
zm_add() { ZM_ROWS+=("$1$ZM_SEP$2$ZM_SEP$3$ZM_SEP$4$ZM_SEP$5$ZM_SEP$6$ZM_SEP${7:-}$ZM_SEP${8:-}"); }

# One hash for a folder's names, types, modes, sizes, times and link targets.
zm_tree() {
  find "$1" \( -type f -printf '%P/%y/%m/%s/%T@\0' \) -o -printf '%P/%y/%m/%l/%T@\0' | LC_ALL=C sort -z | zm_sha
}

# DEST's path now. Until its linked folder is replaced, that is in the folder's new copy.
zm_place() {
  local link home
  for link in "${ZM_LINKS[@]}"; do
    home=$(zm_home_path "$link")
    if [[ $1 == "$link"/* && -L $home ]]; then
      printf '%s/%s' "$(zm_temp "$home" link)" "${1#"$link"/}"
      return
    fi
  done
  zm_home_path "$1"
}

# The hash of a file, or of what a folder holds.
zm_hash() {
  if [[ -d $1 ]]; then zm_folder_hash "$1"; elif [[ -f $1 && -r $1 ]]; then zm_sha <"$1"; fi
}

zm_can_swap() {
  [[ $(mv --help) == *--exchange* ]] || zm_problem "this mv has no --exchange, so the folder $1 can't be replaced in one step"
}

# Turns the plan into ZM_ROWS, in the order they are carried out: folder links first, new
# files before changed ones, the marked lines last.
zm_collect() {
  local link home real target sha
  ZM_ROWS=()
  declare -gA ZM_NEW_DIRS=()
  for link in "${ZM_LINKS[@]}"; do
    home=$(zm_home_path "$link")
    target=$(readlink -- "$home") && real=$(zm_into_dotfiles "$link") || { zm_problem "$link changed while apply was deciding"; return; }
    if [[ -d $real ]]; then
      zm_can_swap "$link" || return
      sha=$(zm_tree "$real") || { zm_problem "$link can't be read whole"; return; }
      zm_add link "$target" "$sha" dir - "$link"
    else
      sha=$(zm_sha <"$real") || { zm_problem "$link can't be read"; return; }
      zm_add link "$target" "$sha" file - "$link"
    fi
  done
  zm_collect_files unchanged && zm_collect_dirs || return
  zm_collect_files create && zm_collect_files update && zm_collect_seeds || return
  if [[ $ZM_LINE == remove* ]]; then zm_collect_line unline "$ZM_HYPR_DEST" || return; fi
  if [[ $ZM_EDITOR_LINE == create* ]]; then zm_collect_line line "$ZM_BASH_DEST" || return; fi
  if [[ $ZM_LINE == create* ]]; then zm_collect_line line "$ZM_HYPR_DEST" || return; fi
}

# Adds the files, and ZM_FOLDER, with one outcome.
zm_collect_files() {
  local r kind old new flag outcome class dest source mode method private skipped reason path
  for r in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r outcome class dest source mode method private skipped reason path <<<"$r"
    [[ $outcome == "$1" ]] || continue
    kind=$outcome old=- flag=-
    ((private)) && flag=private
    if [[ $dest == "$ZM_FOLDER" ]]; then
      # The record's flag also covers the old files; the journal needs only the new ones.
      mode=dir flag=-
      [[ -z $ZM_FOLDER_PRIVATE ]] || flag=private
    fi
    if [[ $outcome == unchanged ]]; then
      kind=adopt
      new=$(zm_hash "$(zm_home_path "$dest")") && [[ -n $new ]] || { zm_problem "$dest can't be read"; return; }
      # One that was a seed is journaled again, which ends its note.
      [[ ${ZM_JOURNAL[$dest]:-} == "$new" && ${ZM_JOURNAL_PRIVATE[$dest]:-} == "$flag" && -z ${ZM_SEEDED[$dest]:-} ]] && continue
    elif [[ $dest == "$ZM_FOLDER" ]]; then
      new=$(zm_sha <<<"$ZM_FOLDER_NEW")
      [[ $outcome == create ]] || zm_can_swap "$dest" || return
    elif [[ $method == package ]]; then
      # The hash the package was checked against: a file that changed since is not installed.
      new=${ZM_PACKAGE_SUMS[$source]}
    else
      new=$(zm_new_content "$path" "$method" | zm_sha) || { zm_problem "$source can't be read"; return; }
    fi
    [[ $outcome != update ]] || old=${ZM_JOURNAL[$dest]}
    zm_add "$kind" "$old" "$new" "$mode" "$flag" "$dest" "$path" "$method"
  done
  return 0
}

# Notes each seed that is written now or was already there: it is the owner's from then on.
zm_collect_seeds() {
  local r outcome class dest source mode method private skipped _
  for r in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r outcome class dest source mode method private skipped _ <<<"$r"
    [[ $class == seed && $skipped == 0 && $outcome == @(create|leave) && -z ${ZM_SEEDED[$dest]:-} ]] || continue
    zm_add seed - - - - "$dest"
  done
  return 0
}

# Adds the folders the new files need.
zm_collect_dirs() {
  local r parent dir outcome class dest _
  for dir in "${ZM_INSTALL_DIRS[@]}"; do
    # Mode dir marks a requested directory, which may stay empty.
    zm_add dir - - dir - "$dir"
    ZM_NEW_DIRS[$dir]=1
  done
  local -a missing
  for r in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r outcome class dest _ <<<"$r"
    [[ $outcome == create ]] || continue
    parent=${dest%/*} missing=()
    while [[ $parent != '~' && ! -e $(zm_home_path "$parent") ]]; do
      missing=("$parent" "${missing[@]}") parent=${parent%/*}
    done
    for dir in "${missing[@]}"; do
      [[ -z ${ZM_NEW_DIRS[$dir]:-} ]] && zm_add dir - - - - "$dir"
      ZM_NEW_DIRS[$dir]=1
    done
  done
  if ((ZM_CREATE_PRIVATE)); then
    dir='~/.config'
    if [[ ! -d $HOME/.config && -z ${ZM_NEW_DIRS[$dir]:-} ]]; then
      zm_add dir - - - - "$dir"
    fi
    zm_add dir - - dir - '~/.config/zanmarchy'
  fi
  return 0
}

# Adds a step for a marked line.
zm_collect_line() {
  local kind=$1 dest=$2 home old new
  home=$(zm_home_path "$dest")
  zm_mark "$dest"
  old=$(zm_sha <"$home") || { zm_problem "$dest can't be read"; return; }
  if [[ $kind == line ]]; then
    # Without its one new line, the new file must be the old one.
    [[ $(zm_with_line "$home" "$dest" | grep -acF -- "$ZM_MARK") == 1 ]] &&
      cmp -s <(zm_with_line "$home" "$dest" | grep -avF -- "$ZM_MARK") <(grep -a '' "$home") &&
      new=$(zm_with_line "$home" "$dest" | zm_sha) || { zm_problem "the marked line can't be added to $dest"; return; }
  else
    new=$(zm_without_line "$home" "$dest" | zm_sha) || { zm_problem "the marked line can't be taken out of $dest"; return; }
  fi
  zm_add "$kind" "$old" "$new" "$(zm_mode_of "$home")" - "$dest"
}

# True if a step's file is still what it was when the step was decided. `before` is for the
# check of every step before the first one, when links that will be replaced are still there.
zm_still() {
  local when=$2 kind old new mode flag dest rest home link real
  IFS=$ZM_SEP read -r kind old new mode flag dest rest <<<"$1"
  home=$(zm_home_path "$dest")
  if [[ $kind == link ]]; then
    [[ -L $home && $(readlink -- "$home") == "$old" ]] && ! zm_link_in "$dest" "$dest" >/dev/null &&
      real=$(zm_into_dotfiles "$dest") || return 1
    if [[ $mode == dir ]]; then [[ $(zm_tree "$real") == "$new" ]]; else [[ $(zm_sha <"$real") == "$new" ]]; fi
    return
  fi
  if link=$(zm_link_in "$dest"); then
    [[ $when == before && ${ZM_LINK_STATE[$link]-no} == '' && $'\n'$(printf '%s\n' "${ZM_LINKS[@]}")$'\n' == *$'\n'"$link"$'\n'* ]] || return 1
  fi
  if [[ $kind == create && $dest == '~/.config/git/config' ]]; then
    zm_identity_safe || return 1
  fi
  case $kind in
    create) [[ ! -e $home && ! -L $home ]] ;;
    dir) home=$(zm_place "$dest") && [[ -d $home && ! -L $home ]] ;; # zm_stage made it
    adopt) [[ $(zm_hash "$home") == "$new" ]] ;;
    seed) ;; # only a note: whatever is there now is the owner's
    *)
      [[ $(zm_hash "$home") == "$old" ]] || return 1
      # A chmod since the decision must not be undone. A folder's hash holds its modes.
      [[ $mode == dir || $(zm_kept_mode "$mode" "$(zm_mode_of "$home")") == "$mode" ]]
      ;;
  esac
}

zm_all_still() {
  local r
  for r in "${ZM_ROWS[@]}"; do
    zm_still "$r" before || { zm_problem "$(cut -d "$ZM_SEP" -f6 <<<"$r") changed while apply was running"; return; }
  done
}

# --- the backup

# zm_private_paths HASH LISTING: the private files of a private ZM_FOLDER with that hash. The
# run that wrote it knows which; without it, all of them count.
zm_private_paths() {
  local file private='' known=''
  for file in "$ZM_STATE"/backups/*/folder.new; do
    [[ -f $file && $(zm_sha <"$file") == "$1" ]] || continue
    private+=$(<"${file%new}private")$'\n' && known=1 || return 1
  done
  [[ -n $known ]] || private=$(cut -f3- <<<"$2")
  printf '%s\n' "$private"
}

# zm_backup_folder RUN KIND: what ZM_FOLDER held and will hold and, for an update, a copy of
# its files. A private one is never copied.
zm_backup_folder() {
  local copy=$1/files/${ZM_FOLDER#\~/} home hash mode path file private=''
  home=$(zm_home_path "$ZM_FOLDER")
  if [[ $2 == update ]]; then
    if [[ ${ZM_JOURNAL_PRIVATE[$ZM_FOLDER]:-} == private ]]; then
      private=$(zm_private_paths "${ZM_JOURNAL[$ZM_FOLDER]}" "$ZM_FOLDER_OLD") || return
    fi
    printf '%s\n' "$ZM_FOLDER_OLD" >"$1/folder.old" && [[ $(<"$1/folder.old") == "$ZM_FOLDER_OLD" ]] || return
    mkdir -p -- "$copy" || return
    while IFS=$'\t' read -r hash mode path; do
      if [[ $hash == d ]]; then mkdir -p -- "$copy/$path" || return; continue; fi
      grep -qxF -- "$path" <<<"$private" && continue
      file=$copy/$path
      mkdir -p -- "${file%/*}" && cp -p -- "$home/$path" "$file" && [[ $(zm_sha <"$file") == "$hash" ]] || return
    done <<<"$ZM_FOLDER_OLD"
  fi
  printf '%s' "$ZM_FOLDER_PRIVATE" >"$1/folder.private" && [[ $(<"$1/folder.private") == "${ZM_FOLDER_PRIVATE%$'\n'}" ]] &&
    printf '%s\n' "$ZM_FOLDER_NEW" >"$1/folder.new" && [[ $(<"$1/folder.new") == "$ZM_FOLDER_NEW" ]]
}

# Copies every file a step changes into a new folder, checks each copy, and gives the folder
# its final name only when all of it is on the disk. A name ending in .partial never counts.
# Files with private content have no copy (docs/apply.md). Sets ZM_RUN.
zm_backup() {
  local id n=1 r partial text version kind old new mode flag dest rest copy temp
  id=$(TZ=UTC printf '%(%Y%m%dT%H%M%SZ)T' -1)
  while [[ -e $ZM_STATE/backups/$id || -e $ZM_STATE/backups/$id.partial ]]; do
    n=$((n + 1)) id=${id%%-*}-$n
  done
  version=$(omarchy-version 2>/dev/null) || version=''
  version=${version//[^A-Za-z0-9.:+_-]/_}
  ZM_VERSION=${version:-unknown}
  ZM_RUN=$ZM_STATE/backups/$id partial=$ZM_STATE/backups/$id.partial

  text="$ZM_RUN_HEADER"$'\n'"# run $id omarchy $ZM_VERSION profile $ZM_PLAN_PROFILE${ZM_ONLY:+ only $ZM_ONLY}"
  mkdir -- "$partial" "$partial/files" || { zm_problem "can't make the backup folder"; return; }
  for r in "${ZM_ROWS[@]}"; do
    IFS=$ZM_SEP read -r kind old new mode flag dest rest <<<"$r"
    text+=$'\n'"$kind"$'\t'"$old"$'\t'"$new"$'\t'"$mode"$'\t'"$flag"$'\t'"$dest"
    temp=$(zm_temp "$(zm_home_path "$dest")" "$kind")
    if [[ -e $temp || -L $temp ]]; then zm_problem "$temp is in the way; look at it, then move it"; return; fi
    if [[ $dest == "$ZM_FOLDER" && $kind != link ]]; then
      zm_backup_folder "$partial" "$kind" || { zm_problem "the backup of $dest is not complete"; return; }
      continue
    fi
    [[ $flag == - && ($kind == update || $kind == line || $kind == unline) ]] || continue
    copy=$partial/files/${dest#\~/}
    mkdir -p -- "${copy%/*}" && cp -p -- "$(zm_home_path "$dest")" "$copy" && [[ $(zm_sha <"$copy") == "$old" ]] ||
      { zm_problem "the backup of $dest is not complete"; return; }
  done
  if [[ -e $ZM_STATE/journal ]]; then
    cp -p -- "$ZM_STATE/journal" "$partial/journal.before" && cmp -s -- "$ZM_STATE/journal" "$partial/journal.before" ||
      { zm_problem "the backup of the journal is not complete"; return; }
  fi
  cp -- "$here/../lib/zanmarchy/restore.sh" "$partial/restore.sh" && cmp -s -- "$here/../lib/zanmarchy/restore.sh" "$partial/restore.sh" &&
    cp -- "$here/../lib/zanmarchy/swap.sh" "$partial/swap.sh" && cmp -s -- "$here/../lib/zanmarchy/swap.sh" "$partial/swap.sh" &&
    printf '%s\n' "$text" >"$partial/actions" && [[ $(<"$partial/actions") == "$text" ]] &&
    { ((!${#ZM_KEPT[@]})) || printf '%s\n' "${ZM_KEPT[@]%: mode stays *}" >"$partial/kept"; } ||
    { zm_problem "the record of this run is not complete"; return; }
  bash -n "$partial/restore.sh" 2>/dev/null || { zm_problem "the undo script of this version has a syntax error, so this run could not be undone"; return; }
  sync -f -- "$partial" && mv --no-copy -T -- "$partial" "$ZM_RUN" && sync -- "$ZM_STATE/backups" ||
    zm_problem "the backup could not be written to the disk"
}

# --- the new files, next to the ones they replace

# Prints what a step puts in place. A marked line is added to the checked backup copy.
zm_step_content() {
  local copy=$ZM_RUN/files/${2#\~/}
  case $1 in
    create | update) zm_new_content "$3" "$4" ;;
    line) zm_with_line "$copy" "$2" ;;
    unline) zm_without_line "$copy" "$2" ;;
  esac
}

# zm_stage_folder HOME TEMP: writes the whole new ZM_FOLDER beside the present one, if any.
zm_stage_folder() {
  local r src method mode path file hash
  mkdir -- "$2" || return
  if [[ -d $1 ]]; then chmod --reference="$1" -- "$2"; else chmod 0755 -- "$2"; fi || return
  while IFS=$'\t' read -r hash mode path; do
    [[ $hash == d ]] || continue
    mkdir -- "$2/$path" && chmod "$mode" -- "$2/$path" || return
  done <<<"$ZM_FOLDER_NEW"
  for r in "${ZM_FOLDER_FILES[@]}"; do
    IFS=$ZM_SEP read -r src method mode path <<<"$r"
    file=$2/$path
    zm_new_content "$src" "$method" >"$file" && chmod "$mode" -- "$file" || return
  done
  [[ $(zm_folder_list "$2") == "$ZM_FOLDER_NEW" ]] && sync -f -- "$2"
}

# Writes every new file and every real copy of a link. Nothing in use changes here: only
# new names that start with a dot and end in .zanmarchy-<kind>, and new empty folders.
zm_stage() {
  local r kind old new mode flag dest src method home temp real
  for r in "${ZM_ROWS[@]}"; do
    IFS=$ZM_SEP read -r kind old new mode flag dest src method <<<"$r"
    ((ZM_INTERRUPTED)) && { zm_problem "stopped"; return; }
    home=$(zm_place "$dest") temp=$(zm_temp "$(zm_place "$dest")" "$kind")
    if [[ $kind-$mode == @(create|update)-dir ]]; then
      zm_stage_folder "$home" "$temp" || { zm_problem "the new $dest is not complete"; return; }
      continue
    fi
    case $kind in
      adopt | seed) continue ;;
      dir)
        if [[ $dest == '~/.config/zanmarchy' ]]; then
          ! zm_link_in "$dest" >/dev/null && mkdir -m 0700 -- "$home"
        else
          (umask "$ZM_UMASK" && mkdir -- "$home")
        fi || { zm_problem "can't make $dest"; return; }
        ;;
      link)
        real=$(zm_into_dotfiles "$dest") || { zm_problem "$dest changed while apply was running"; return; }
        if [[ $mode == dir ]]; then
          cp -aT -- "$real" "$temp" && diff -rq --no-dereference -- "$real" "$temp" >/dev/null &&
            [[ $(zm_tree "$temp") == "$new" ]] && sync -f -- "$temp"
        else
          cp -p -- "$real" "$temp" && [[ $(zm_sha <"$temp") == "$new" ]] && sync -- "$temp"
        fi || { zm_problem "the real copy of $dest is not complete"; return; }
        ;;
      *)
        # noclobber: a file that is already there is an error, never overwritten.
        zm_step_content "$kind" "$dest" "$src" "$method" | (set -C && cat >"$temp") &&
          [[ $(zm_sha <"$temp") == "$new" ]] && chmod "$mode" -- "$temp" && sync -- "$temp" ||
          { zm_problem "the new $dest is not complete"; return; }
        ;;
    esac
  done
}

# --- putting them in place

# One step, by one rename. The old file or the new one is there at every moment.
zm_commit() {
  local kind old new mode flag dest rest home temp
  IFS=$ZM_SEP read -r kind old new mode flag dest rest <<<"$1"
  [[ $kind == @(adopt|seed|dir) ]] && return
  home=$(zm_home_path "$dest") temp=$(zm_temp "$(zm_home_path "$dest")" "$kind")
  zm_still "$1" after || { zm_problem "$dest changed while apply was running"; return; }
  case $kind-$mode in
    update-dir) zm_swap_folder trade "$temp" "$home" "$old" "$ZM_RUN" ;;
    # A folder can't be renamed over a link, so the two trade places.
    link-dir) mv --exchange --no-copy -T -- "$temp" "$home" ;;
    create-dir) mv --no-copy -T -- "$temp" "$home" ;; # fails if a folder with files has appeared there
    create-*) ln -T -- "$temp" "$home" ;; # fails if a file has appeared there
    *) mv -f --no-copy -T -- "$temp" "$home" ;;
  esac
  case $kind-$mode-$? in
    *-0) ;;
    update-dir-2) zm_problem "$dest changed while apply was running"; return ;;
    update-dir-3)
      ZM_STEPS=$((ZM_STEPS + 1))
      zm_problem "$dest changed while apply was running, and that edit is in $ZM_EDIT now"
      return
      ;;
    *) zm_problem "$dest could not be put in place"; return ;;
  esac
  ZM_STEPS=$((ZM_STEPS + 1)) ZM_DONE+="$kind "
  # The next step may rely on this one, so it has to be on the disk first.
  sync -- "${home%/*}" || { zm_problem "$dest is in place, but could not be written to the disk"; return; }
  if [[ $kind-$mode == update-dir ]]; then
    rm -rf -- "${temp:?}" || zm_problem "$dest is in place, but $temp could not be removed"
  elif [[ $kind == create && $mode != dir || ($kind == link && -L $temp && -d $home && ! -L $home) ]]; then
    rm -- "$temp" || zm_problem "$dest is in place, but $temp could not be removed"
  fi
}

# --- after a run, and after one that was cut short

# zm_clean_staged (swap.sh), with what it found put into words.
zm_clean() {
  zm_clean_staged "$@" || { zm_problem "$ZM_LEFTOVER, which the run ${1##*/} left, could not be removed; look at it, then move it away"; return; }
  [[ -z $ZM_EDIT ]] || ZM_NOTES+=("An edit made in $ZM_FOLDER while apply replaced it is in $ZM_EDIT now.")
}

# Sets ZM_RUN_INFO, the "# run" line of a run's record.
zm_read_record() {
  local header
  ZM_RUN_INFO=''
  { IFS= read -r header && IFS= read -r ZM_RUN_INFO; } 2>/dev/null <"$1/actions"
  [[ ${header:-} == "$ZM_RUN_HEADER" && $ZM_RUN_INFO == "# run ${1##*/} "* ]] ||
    zm_problem "$1/actions is not a record apply understands; look at that run, then move its folder away"
}

# Brings the journal in line with what a run really put in place, by the hashes, and closes
# the run. The same code finishes a complete run and one that was cut short.
zm_reconcile() {
  local run=$1 info kind old new mode flag dest lines=''
  zm_read_record "$run" || return
  info=$ZM_RUN_INFO
  zm_clean "$run" keep-install-dirs || return
  # What is journaled already. A damaged journal is reported where apply reads it next.
  zm_load_journal || :
  while IFS=$'\t' read -r kind old new mode flag dest; do
    case $kind in adopt | create | update | line | seed) ;; *) continue ;; esac
    zm_link_in "$dest" >/dev/null && continue
    if [[ $kind == seed ]]; then
      # Not one that the run was to write and never did.
      [[ -e $(zm_home_path "$dest") || -n ${ZM_JOURNAL[$dest]:-} ]] && lines+=$'\n'"# seed $dest"
    elif [[ $(zm_hash "$(zm_home_path "$dest")") == "$new" ]]; then
      lines+=$'\n'"$new  $flag  $dest"
    fi
  done <"$run/actions"
  if [[ -n $lines ]]; then zm_write_journal "$info$lines" || return; fi
  : >"$run/done" && sync -- "$run/done" "$run" || zm_problem "the run ${run##*/} could not be closed"
}

# Adds text to the journal, in a new file that then takes its place.
zm_write_journal() {
  local journal=$ZM_STATE/journal new=$ZM_STATE/journal.new size=0
  # Already there: the run was cut short right after this.
  [[ -f $journal ]] && grep -qxF -- "${1%%$'\n'*}" "$journal" && return
  rm -f -- "$new"
  if [[ -f $journal ]]; then
    cp -- "$journal" "$new" && size=$(wc -c <"$journal") || { zm_problem "the journal can't be copied"; return; }
    # A last line without a newline.
    [[ -z $(tail -c1 -- "$new") ]] || echo >>"$new" || { zm_problem "the journal can't be written"; return; }
  else
    printf '%s\n' "$ZM_JOURNAL_HEADER" >"$new" || { zm_problem "the journal can't be written"; return; }
  fi
  printf '%s\n' "$1" >>"$new" && [[ $(tail -n "$(wc -l <<<"$1")" -- "$new") == "$1" ]] &&
    { ((size == 0)) || cmp -s -n "$size" -- "$journal" "$new"; } &&
    sync -- "$new" && mv -f --no-copy -T -- "$new" "$journal" && sync -- "$ZM_STATE" ||
    zm_problem "the journal can't be written"
}

# Runs that were cut short, by a kill or a power cut, are finished before a new one starts.
zm_finish_interrupted() {
  local run
  for run in "$ZM_STATE"/backups/*; do
    [[ -d $run && ! -L $run ]] || continue
    # Apply would take what the undo hasn't reached for its own, and the undo would then stop.
    if [[ -e $run/undoing && ! -e $run/restored ]]; then
      zm_problem "the undo of the run ${run##*/} was cut short; finish it first: bash $(printf '%q' "$run/restore.sh")"
      return
    fi
    if [[ $run == *.partial ]]; then
      rm -rf -- "${run:?}" || { zm_problem "$run can't be removed"; return; }
    elif [[ ! -e $run/done ]]; then
      zm_may_finish "$run" && zm_reconcile "$run" || return
    fi
  done
}

# Finishing a run removes what it left beside its files. An --only run does that for no run
# but one of its own kind: another one's files are not its to touch.
zm_may_finish() {
  local info
  [[ -n $ZM_ONLY ]] || return 0
  info=$(sed -n 2p -- "$1/actions" 2>/dev/null)
  [[ $info == *" only $ZM_ONLY" ]] ||
    zm_problem "the run ${1##*/} did not finish, and it was not a run of only $ZM_ONLY. Finish it with $(printf '%q' "$ZANMARCHY_REPO_DIR/bin/zanmarchy") apply, or undo it: bash $(printf '%q' "$1/restore.sh")"
}

# Undoes a run that put nothing in place, so only what is on the disk now is left.
zm_abandon() {
  if [[ -d $ZM_RUN ]]; then
    zm_clean "$ZM_RUN" && mv --no-copy -T -- "$ZM_RUN" "$ZM_RUN.partial" || return
  fi
  [[ ! -d $ZM_RUN.partial ]] || rm -rf -- "${ZM_RUN:?}.partial"
}

# Backs up, stages, checks again and commits. Prints nothing: a closed pipe must not stop
# it halfway. ZM_STEPS counts the files and links that were put in place, and ZM_DONE has
# the kinds of the steps that were taken.
zm_carry_out() {
  local r why failed=0
  ZM_INTERRUPTED=0 ZM_STEPS=0 ZM_DONE=''
  trap 'ZM_INTERRUPTED=1' INT TERM HUP
  trap '' PIPE
  if zm_backup && zm_stage && zm_all_still; then
    ((ZM_INTERRUPTED)) && { zm_problem "stopped"; failed=1; }
  else
    failed=1
  fi
  if ((failed)); then
    why=$ZM_PROBLEM
    zm_abandon
    trap - INT TERM HUP PIPE
    zm_problem "$why"
    return
  fi
  # From here a Ctrl+C waits: the renames take moments, and stopping between them helps nobody.
  trap '' INT TERM HUP
  for r in "${ZM_ROWS[@]}"; do zm_commit "$r" || { failed=1; break; }; done
  why=$ZM_PROBLEM
  if ((failed && !ZM_STEPS)); then
    zm_abandon
  else
    zm_reconcile "$ZM_RUN" || { failed=1 why+="${why:+; }$ZM_PROBLEM"; }
  fi
  trap - INT TERM HUP PIPE
  ((!failed)) || zm_problem "$why"
}

# Where the installed command finds the checkout (docs/apply.md).
zm_save_repo() {
  local file=$ZM_STATE/repo
  [[ -f $file && ! -L $file && $(<"$file") == "$ZANMARCHY_REPO_DIR" ]] && return
  rm -f -- "$file.new" && printf '%s\n' "$ZANMARCHY_REPO_DIR" >"$file.new" && sync -- "$file.new" &&
    mv -f --no-copy -T -- "$file.new" "$file" || zm_problem "the checkout's path could not be saved in $file"
}

# --- the command

# True if the security audit that install-zempire copies to /usr/local/lib is missing there,
# or differs from the checkout's.
zm_audit_outdated() {
  local copy=${ZANMARCHY_ZEMPIRE_DIR:-/usr/local/lib/zempire} list
  [[ -f $ZANMARCHY_REPO_DIR/rook/security/bin/install-zempire ]] || return
  # The installed machines/ also holds the owner's private files, so only its template counts.
  diff -rq -x machines -- "$ZANMARCHY_REPO_DIR/rook/security" "$copy/rook/security" >/dev/null 2>&1 || return 0
  for list in apps/{packages,aur,ignore,manifest} rook/security/machines/_template.conf; do
    cmp -s -- "$ZANMARCHY_REPO_DIR/$list" "$copy/$list" || return 0
  done
  return 1
}

# zm_apply_refuse JSON ERROR: prints why apply didn't run, with every note, and returns 1.
zm_apply_refuse() { zm_refuse "$ZM_ACTION" "$1" "$2" "${ZM_NOTES[@]/#/note|}"; return 1; }

# zm_apply_command JSON ARGS...: the `apply` subcommand. Returns 2 with ZM_USAGE set for a
# usage error.
zm_apply_command() {
  local json=$1 data='' ok=true partial='' r undo='' message
  local -a errors=() next=()
  ZM_PROBLEM='' ZM_RUN='' ZM_STEPS=0 ZM_DONE='' ZM_VERSION='' ZM_NOTES=()
  zm_prepare "$ZM_ACTION" "$@" || return
  zm_check_home && zm_open_state && zm_finish_interrupted || { zm_apply_refuse "$json" "apply|$ZM_PROBLEM"; return; }
  zm_load_journal || { zm_apply_refuse "$json" "journal|$ZM_JOURNAL_ERROR"; return; }
  zm_plan "$ZM_PLAN_PROFILE"
  ! zm_only_problem || { zm_apply_refuse "$json" "only|$ZM_PROBLEM"; return; }
  [[ -z $ZM_FOLDER_STOP ]] || { zm_apply_refuse "$json" "hypr|$ZM_FOLDER_STOP"; return; }
  zm_collect || { zm_apply_refuse "$json" "apply|$ZM_PROBLEM"; return; }
  # Before the first write: the diffs compare with what is there now.
  ((json)) && data=$(zm_plan_data)

  if ((${#ZM_ROWS[@]})) && ! zm_carry_out; then
    message=$ZM_PROBLEM
    if [[ ! -d $ZM_RUN ]] || ((!ZM_STEPS)); then zm_apply_refuse "$json" "apply|$message"; return; fi
    # The checkout's own command: the installed one may now have library files of two versions.
    ok=false partial=1 errors+=("apply|$message. $ZM_STEPS changes were made before that, each file whole. To finish, run $(printf '%q' "$ZANMARCHY_REPO_DIR/bin/zanmarchy") apply with the same options, or undo them")
  fi
  # An --only run installs no zanmarchy command, so it records no checkout for one.
  if [[ $ok == true && -z $ZM_ONLY ]] && ! zm_save_repo; then ok=false errors+=("apply|$ZM_PROBLEM"); fi
  next=("${ZM_PRIVATE_NOTES[@]}" "${ZM_NOTES[@]}" "${ZM_KEPT[@]}")
  if [[ -d $ZM_RUN ]]; then
    undo="bash $(printf '%q' "$ZM_RUN/restore.sh")"
    [[ " $ZM_DONE" != *" unline "* ]] ||
      next+=("$ZM_INIT_DEST is missing, so the marked line that loads it was taken out of $ZM_HYPR_DEST. The desktop now starts with Omarchy's defaults and your own files. Once apply can install the folder, it adds the line again.")
    [[ -n $ZM_LUA_NOTE && $ZM_FOLDER_OUTCOME == @(create|update) ]] && next+=("$ZM_LUA_NOTE")
    [[ ${ZM_ROWS[*]} == *"$ZM_SEP~/.config/hypr"* ]] &&
      next+=("Check the desktop: login-guard status, then hyprctl configerrors. Apply reloads nothing, but Hyprland reloads its config itself when it sees a change.")
    [[ -z $ZM_ONLY ]] && zm_audit_outdated &&
      next+=("The installed security audit is missing or older than this checkout. Apply never uses sudo, so run this yourself: sudo $(printf '%q' "$ZANMARCHY_REPO_DIR/rook/security/bin/install-zempire")")
  fi
  [[ -z $ZM_PACKAGE_NOTE ]] || next+=("$ZM_PACKAGE_NOTE")
  [[ $ZM_FOLDER_OUTCOME != leave ]] || next+=("$ZM_FOLDER was NOT updated: $ZM_FOLDER_REASON")

  if ((json)); then
    local list=''
    for r in "${next[@]}"; do list+="${list:+,}$(zm_json_str "$r")"; done
    data="{$data,\"changed\":$( [[ -d $ZM_RUN ]] && echo true || echo false)"
    data+=",\"omarchy_version\":$( [[ -n $ZM_VERSION ]] && zm_json_str "$ZM_VERSION" || echo null)"
    data+=",\"backup\":$( [[ -d $ZM_RUN ]] && zm_json_str "$ZM_RUN" || echo null)"
    data+=",\"undo\":$( [[ -n $undo ]] && zm_json_str "$undo" || echo null),\"next_steps\":[$list]}"
    zm_envelope "$ZM_ACTION" "$ok" "$data" "${errors[@]}"
  else
    zm_apply_text "$undo" "$partial"
    for r in "${errors[@]}"; do echo "zanmarchy $ZM_ACTION: ${r#*|}"; done
    for r in "${next[@]}"; do echo "$r"; done
  fi
  [[ $ok == true ]]
}

# zm_apply_text UNDO PARTIAL: what was decided and, when something was written, how to undo
# it. PARTIAL is set when the run stopped before it had done all of that.
zm_apply_text() {
  local undo=$1 partial=$2 r
  echo "zanmarchy $ZM_ACTION${ZM_ONLY:+ --only $ZM_ONLY}, profile $ZM_PLAN_PROFILE ($ZM_PLAN_PROFILE_SOURCE)."
  if [[ $ZM_ACTION == install ]]; then zm_install_text; fi
  zm_private_text
  [[ -z $partial ]] || echo "Planned, but the run stopped partway, so not all of this was done:"
  for r in "${ZM_LINKS[@]}"; do
    printf 'replace    %s, a link, with a real copy. Edits in ~/dotfiles no longer reach it\n' "$r"
  done
  for r in "${ZM_RECORDS[@]}"; do
    # Why the folder is left alone is the last thing apply says.
    if [[ $r == "leave${ZM_SEP}own$ZM_SEP$ZM_FOLDER$ZM_SEP"* ]]; then echo "left alone; see below: $ZM_FOLDER  (the whole folder)"; continue; fi
    [[ $r == unchanged* || $r == "leave${ZM_SEP}never"* ]] || zm_plan_text "$r"
  done
  echo
  if [[ -n $undo ]]; then
    echo "Backup and record: $ZM_RUN"
    echo "To undo this run: $undo"
  elif [[ $ZM_FOLDER_OUTCOME == leave ]]; then
    echo "Nothing was changed."
  else
    echo "Nothing to do: everything apply can put in place is there."
  fi
}
