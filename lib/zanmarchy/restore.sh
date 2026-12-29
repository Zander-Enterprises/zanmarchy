#!/bin/bash
# Undoes one run of `zanmarchy apply`, by hand. Apply puts a copy of this in every backup
# folder, so it works without the checkout and from a console (Ctrl+Alt+F3) when the
# desktop doesn't start:
#
#   bash ~/.local/state/zanmarchy/backups/<run>/restore.sh
#
# It goes through the run's record backwards. A file that was edited since is named and
# kept. Cut short at any point, it is finished by running it again. ~/dotfiles, login-guard
# and running programs are never touched. Docs: docs/apply.md
#
# With --put-back-hyprland it undoes nothing: it puts back only the old hyprland.lua, also
# over an edited one, which it keeps beside it.

set -uo pipefail
umask 077
run=$(CDPATH='' cd -- "$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")" >/dev/null && pwd) || exit 1
state=${run%/backups/*} id=${run##*/}
stop() { echo "restore: $*. Nothing was changed." >&2; exit 1; }
[[ $# == 0 || $* == --put-back-hyprland ]] || stop "it takes no argument but --put-back-hyprland"
again="bash $(printf '%q' "$run/restore.sh")" put_back="bash $(printf '%q' "$run/restore.sh") --put-back-hyprland"
(($# == 0)) || again=$put_back

((EUID != 0)) || stop "run it as yourself, not as root"
# $run is a real path, and a folder above HOME can be a link, so HOME's real path counts.
real_home=$(readlink -e -- "$HOME") && [[ $run == "$real_home"/*/backups/"$id" && $id != *.partial ]] ||
  stop "it only runs from a backup folder in your own home"
{ IFS= read -r header && IFS= read -r info; } 2>/dev/null <"$run/actions" || stop "$run/actions can't be read"
[[ $header == '# zanmarchy run 1' && $info == "# run $id "* ]] || stop "$run/actions is not a record it understands"
# shellcheck source=swap.sh
source "$run/swap.sh" || stop "$run/swap.sh can't be read"
exec 9>>"$state/lock" && flock -n 9 || stop "zanmarchy apply is running"
# What the run did to hyprland.lua: nothing, line or unline, and the old file's hash.
hypr=$HOME/.config/hypr/hyprland.lua hypr_kind='' hypr_old='' hypr_new='' hypr_mode='' needs_helpers=''
mapfile -t rows <"$run/actions"
for row in "${rows[@]}"; do
  IFS=$'\t' read -r kind old new mode flag dest <<<"$row"
  if [[ $kind == @(line|unline) && $dest == '~/.config/hypr/hyprland.lua' ]]; then
    hypr_kind=$kind hypr_old=$old hypr_new=$new hypr_mode=$mode
  fi
  if [[ $kind == create ]] && { zm_hypr_command "$dest" ||
    [[ $dest == '~/.config/default-apps/apps.conf' || $dest == '~/.local/lib/zanmarchy/'@(super-space.lua|launcher-foot.ini) ]]; }; then
    needs_helpers=1
  fi
done
if [[ $# == 0 && -e $run/restored ]]; then
  echo "Run $id is already undone, and a file it kept stays as it is. The old files are in $run/files."
  [[ $hypr_kind != line ]] || zm_link_in '~/.config/hypr/hyprland.lua' >/dev/null || printf '%s\n' "To put the old hyprland.lua back, and keep yours beside it:" "  $put_back"
  exit 0
fi
# Undone out of order, an older file would come back under a newer one.
for other in "$state"/backups/*; do
  [[ -d $other && $other != *.partial && ${other##*/} > $id && ! -e $other/restored ]] && stop "undo the newer run first: bash $(printf '%q' "$other/restore.sh")"
done

kept=0
keep() { echo "kept  $1: $2"; kept=1; return 1; }
# A step that failed ends the script at once, at a point where a login works.
trouble() { echo "restore: $1: $2. This is not finished; run it again: $again" >&2; exit 1; }
sha() { sha256sum <"$1" | cut -d' ' -f1; }
is() { [[ -f $1 && ! -L $1 && $(sha "$1") == "$2" ]]; }
same_mode() { [[ $(stat -c %a -- "$1") == "$(stat -c %a -- "$2")" ]]; }
# A later chmod is the owner's edit too. Why such a file is kept, by the record's mode.
mode_why() {
  if [[ $1 == 0[0-7][0-7][0-7] ]]; then echo "its mode was changed since apply wrote it"
  else echo "the record holds no mode for it, so a later chmod can't be ruled out"; fi
}
# copy_to FROM HASH TEMP TO: a checked copy takes TO's place, by one rename.
copy_to() {
  rm -f -- "$3" && cp -p -- "$1" "$3" && is "$3" "$2" && sync -- "$3" &&
    mv -f --no-copy -T -- "$3" "$4" && sync -- "${4%/*}"
}

# --put-back-hyprland: the old hyprland.lua takes the place of the one that is there, which
# is first copied to a free name.
put_back_hyprland() {
  local copy=$run/files/.config/hypr/hyprland.lua dir=${hypr%/*} link now saved n=1
  [[ $hypr_kind != unline ]] || stop "that run took the marked line out of hyprland.lua, because init.lua was missing, and the old file loads it"
  [[ -n $hypr_kind ]] || stop "that run didn't change hyprland.lua, so it has no old one"
  if link=$(zm_link_in '~/.config/hypr/hyprland.lua'); then stop "$link is a link, and nothing is written through one"; fi
  is "$copy" "$hypr_old" || stop "$copy is missing, or is not what was saved"
  [[ -d $dir ]] || stop "the folder $dir is missing"
  if [[ -e $hypr ]]; then
    [[ -f $hypr ]] && now=$(sha "$hypr") || stop "$hypr is not a file that can be read"
    if [[ $now == "$hypr_old" ]] && same_mode "$hypr" "$copy"; then echo "The old hyprland.lua is back already."; return; fi
    # A copy that an earlier try made will do.
    saved=$hypr.zanmarchy-$id
    while [[ -e $saved || -L $saved ]] && ! is "$saved" "$now"; do n=$((n + 1)) saved=$hypr.zanmarchy-$id-$n; done
    [[ -e $saved ]] || copy_to "$hypr" "$now" "$dir/.hyprland.lua.zanmarchy-keep" "$saved" || trouble "$hypr" "it could not be kept"
    is "$hypr" "$now" || trouble "$hypr" "it was edited just now"
  fi
  copy_to "$copy" "$hypr_old" "$dir/.hyprland.lua.zanmarchy-restore" "$hypr" || trouble "$hypr" "it could not be written"
  echo "back  ~/.config/hypr/hyprland.lua${saved:+. Yours is now $saved}"
}
if (($#)); then put_back_hyprland; exit 0; fi
# If the loader was rebuilt or edited, normal undo would keep the module but
# remove the programs bound to its keys. Leave this run intact until resolved.
check_loader() {
  [[ -n $needs_helpers && -e $hypr ]] || return 0
  zm_loads_folder "$hypr"
  (($? != 1)) || return 0
  if zm_link_in '~/.config/hypr/hyprland.lua' >/dev/null; then
    stop "hyprland.lua is behind a link. Check its target before removing any shortcut helpers"
  fi
  [[ $hypr_kind == line ]] || stop "hyprland.lua still needs shortcuts from this run. Review the active module before rollback"
  if ! is "$hypr" "$hypr_new" || ! zm_mode_was "$hypr" "$hypr_mode" ||
    ! is "$run/files/.config/hypr/hyprland.lua" "$hypr_old"; then
    stop "hyprland.lua still needs shortcuts from this run. Review its backup. To restore it and keep the current file beside it, run $put_back then retry rollback"
  fi
}
check_loader


# While this is there without "restored", apply refuses to run.
: >"$run/undoing" && sync -- "$run/undoing" "$run" || stop "$run can't be written"
# True if a folder above "~/..." is a link: nothing is written through one.
behind_link() { zm_link_in "${1%/*}" >/dev/null; }
# True if "~/..." is, or is behind, a link of this run that is there. Either the link is
# back, so what is behind it is done, or the run never replaced it.
links=()
linked() {
  local link
  for link in "${links[@]}"; do [[ $1 == "$link" || $1 == "$link"/* ]] && return; done
  return 1
}

# put DEST OLD NEW MODE: the backup goes back, if DEST is still as apply wrote it or is missing.
put() {
  local home=$HOME/${1#\~/} copy=$run/files/${1#\~/} hint=''
  behind_link "$1" && { keep "$1" "a folder above it is a link"; return; }
  # The mode counts too: a run may have changed nothing else.
  is "$home" "$2" && { [[ ! -f $copy ]] || same_mode "$home" "$copy"; } && return
  [[ -f $copy ]] || { keep "$1" "its content is private, so apply kept no backup"; return; }
  is "$copy" "$2" || { keep "$1" "its backup $copy is not what was saved"; return; }
  if [[ -e $home || -L $home ]]; then
    [[ $home != "$hypr" || -L $home ]] || hint=". To put that one back, and keep yours beside it:"$'\n'"  $put_back"
    is "$home" "$3" || { keep "$1" "edited since apply wrote it. The old one is $copy$hint"; return; }
    zm_mode_was "$home" "$4" || { keep "$1" "$(mode_why "$4"). The old one is $copy$hint"; return; }
  elif [[ ! -d ${home%/*} ]]; then
    keep "$1" "its folder is missing. The old one is $copy"
    return
  fi
  copy_to "$copy" "$2" "${home%/*}/.${home##*/}.zanmarchy-restore" "$home" || trouble "$1" "it could not be written"
  echo "back  $1"
}

# A file apply created goes, if nobody edited it.
take_away() {
  local home=$HOME/${1#\~/}
  behind_link "$1" && { keep "$1" "a folder above it is a link"; return; }
  [[ -e $home || -L $home ]] || return 0
  is "$home" "$2" || { keep "$1" "edited since apply created it"; return; }
  zm_mode_was "$home" "$3" || { keep "$1" "$(mode_why "$3")"; return; }
  rm -- "$home" && sync -- "${home%/*}" || trouble "$1" "it could not be removed"
  echo "gone  $1"
}

# --- ~/.config/hypr/zanmarchy, which goes back, or stays, as a whole

kept_folder=''
keep_folder() { kept_folder=$1; keep "$1" "$2, so the whole folder stays"; }
# drop DEST TEMP WRITTEN: removes what an earlier try left at TEMP, but never an edit.
drop() {
  ZM_EDIT=''
  zm_drop_folder "$2" "$HOME/${1#\~/}" "$3" "$run" || trouble "$1" "$2 could not be removed; look at it, then move it away"
  [[ -z $ZM_EDIT ]] || keep "$1" "an edit made during an earlier try is in $ZM_EDIT now"
}
# swap trade|take DEST TEMP WRITTEN: zm_swap_folder, with what comes of it put into words.
swap() {
  local home=$HOME/${2#\~/}
  zm_swap_folder "$1" "$3" "$home" "$4" "$run"
  case $? in
    0) return 0 ;;
    1) trouble "$2" "the folder could not be moved" ;;
    3) trouble "$2" "it was edited during the undo, and that edit is in $ZM_EDIT now" ;;
  esac
  [[ $1 == take ]] || drop "$2" "$3" "$4"
  keep_folder "$2" "it was edited during the undo"
}

# True if DEST is a real folder that still holds what apply wrote; else it is kept.
folder_is_ours() {
  local home=$HOME/${1#\~/}
  if behind_link "$1" || [[ -L $home ]]; then keep_folder "$1" "it is a link or behind one"; return; fi
  [[ -d $home && $(zm_folder_hash "$home") == "$2" ]] ||
    keep_folder "$1" "something in it was edited, added or deleted since apply wrote it, or can't be read"
}

# put_folder DEST OLD NEW: the old folder is built beside the present one, checked, and the
# two trade places.
put_folder() {
  local home=$HOME/${1#\~/} files=$run/files/${1#\~/} temp hash mode path from
  temp=$(zm_temp "$home" restore)
  if ! behind_link "$1" && [[ -d $home && ! -L $home ]]; then
    drop "$1" "$temp" "$3"
    [[ $(zm_folder_hash "$home") != "$2" ]] || return 0
  fi
  folder_is_ours "$1" "$3" || return
  mkdir -- "$temp" && chmod --reference="$home" -- "$temp" || trouble "$1" "$temp could not be made"
  while IFS=$'\t' read -r hash mode path; do
    [[ $hash != d ]] || { mkdir -- "$temp/$path" && chmod "$mode" -- "$temp/$path"; } || trouble "$1" "the old folder could not be written"
  done <"$run/folder.old"
  while IFS=$'\t' read -r hash mode path; do
    [[ -n $path && $hash != d ]] || continue
    from=$files/$path
    # A private file has no backup. The present one will do if it is the same.
    if [[ ! -f $from ]]; then
      from=$home/$path
      if ! is "$from" "$hash"; then
        rm -rf -- "${temp:?}" || trouble "$1" "$temp could not be removed"
        keep_folder "$1" "$path in the old folder was private, so apply kept no backup of it and it can't be brought back"
        return
      fi
    fi
    cp -- "$from" "$temp/$path" && chmod "$mode" -- "$temp/$path" || trouble "$1" "the old folder could not be written"
  done <"$run/folder.old"
  [[ $(zm_folder_hash "$temp") == "$2" ]] && sync -f -- "$temp" || trouble "$1" "the old folder is not complete"
  swap trade "$1" "$temp" "$3" || return
  sync -- "${home%/*}" && rm -rf -- "${temp:?}" || trouble "$1" "it is back, but $temp could not be removed"
  echo "back  $1"
}

# The folder apply created goes, once nothing loads it.
take_folder_away() {
  local home=$HOME/${1#\~/} temp
  temp=$(zm_temp "$home" restore)
  behind_link "$1" || [[ -L $home ]] || drop "$1" "$temp" "$2"
  [[ -e $home || -L $home ]] || return 0
  if [[ -e $hypr ]]; then
    zm_loads_folder "$hypr"
    # 1: it was read, and nothing in it loads the folder.
    (($? == 1)) || { keep_folder "$1" "hyprland.lua still loads it, or can't be read"; return; }
  fi
  folder_is_ours "$1" "$2" || return
  swap take "$1" "$temp" "$2" || return
  sync -- "${home%/*}" && rm -rf -- "${temp:?}" || trouble "$1" "$temp could not be removed"
  echo "gone  $1"
}

# --- links

# The link comes back, if what it leads to is still there. The real folder is never
# deleted: it moves beside the link, with this run's name.
relink() {
  local home=$HOME/${1#\~/} temp saved
  behind_link "$1" && { keep "$1" "a folder above it is a link"; return; }
  temp=${home%/*}/.${home##*/}.zanmarchy-restore saved=$home.zanmarchy-$id
  if [[ -L $home ]]; then
    # Cut short after the two traded places: the real folder still has the waiting name.
    if [[ $(readlink -- "$home") == "$2" && -d $temp && ! -L $temp && ! -e $saved ]]; then
      mv --no-copy -T -- "$temp" "$saved" && sync -- "${home%/*}" || trouble "$1" "the real folder is still $temp"
      echo "back  $1, a link again. The real folder is now $saved"
    fi
    return 0
  fi
  # Cut short before that: the waiting link is this script's own.
  if [[ -L $temp && $(readlink -- "$temp") == "$2" ]]; then rm -- "$temp" || trouble "$1" "$temp could not be removed"; fi
  if [[ -e $temp || -L $temp || -e $saved || -L $saved ]]; then keep "$1" "$temp or $saved is in the way"; return; fi
  ln -sT -- "$2" "$temp" || trouble "$1" "the link could not be made"
  if [[ $3 == dir && -d $temp && -d $home ]]; then
    mv --exchange --no-copy -T -- "$temp" "$home" && sync -- "${home%/*}" &&
      mv --no-copy -T -- "$temp" "$saved" && sync -- "${home%/*}" || trouble "$1" "the link could not be put back whole"
    echo "back  $1, a link again. The real folder is now $saved"
  elif [[ $3 == file && -f $temp ]] && is "$home" "$4" && same_mode "$home" "$(readlink -e -- "$temp")"; then
    mv -f --no-copy -T -- "$temp" "$home" && sync -- "${home%/*}" || trouble "$1" "the link could not be put back"
    echo "back  $1, a link again"
  else
    rm -- "$temp" || trouble "$1" "$temp could not be removed"
    keep "$1" "it was edited since, or the link to $2 would lead nowhere"
  fi
}

# --- the undo

for row in "${rows[@]}"; do
  IFS=$'\t' read -r kind old new mode flag dest <<<"$row"
  [[ $kind == link && $dest == '~/'?* ]] && ! behind_link "$dest" && [[ $(readlink -- "$HOME/${dest#\~/}") == "$old" ]] && links+=("$dest")
done
# What a run that was cut short left waiting beside the files.
zm_clean_staged "$run" || trouble "$ZM_LEFTOVER" "it could not be removed; look at it, then move it away"
[[ -z $ZM_EDIT ]] || keep "~/.config/hypr/zanmarchy" "an edit made while apply replaced it is in $ZM_EDIT now"

# A seed the owner removed stays removed after the undo. They are listed before anything is
# undone, so that a second try doesn't count the files that the undo itself took away.
if [[ ! -f $run/removed ]]; then
  : >"$run/removed.new" || trouble "$run" "it can't be written"
  while read -r mark what dest; do
    [[ $mark == '#' && $what == @(seed|removed) && $dest == '~/'?* && ! -e $HOME/${dest#\~/} ]] || continue
    printf '%s\n' "$dest" >>"$run/removed.new" || trouble "$run" "it can't be written"
  done < <(cat -- "$state/journal" 2>/dev/null)
  sync -- "$run/removed.new" && mv -f --no-copy -T -- "$run/removed.new" "$run/removed" || trouble "$run" "it can't be written"
fi

for ((i = ${#rows[@]} - 1; i >= 0; i--)); do
  IFS=$'\t' read -r kind old new mode flag dest <<<"${rows[i]}"
  [[ $kind != '#'* && $dest == '~/'?* && /$dest/ != */../* ]] || continue
  [[ $kind != link ]] && linked "$dest" && continue
  case $kind-$mode in
    create-dir) take_folder_away "$dest" "$new" ;;
    update-dir) put_folder "$dest" "$old" "$new" ;;
    line-* | update-*) put "$dest" "$old" "$new" "$mode" ;;
    create-*) take_away "$dest" "$new" "$mode" ;;
    unline-*)
      # Before the run it loaded a file that was missing.
      zm_loads_folder "$HOME/${dest#\~/}" ||
        keep "$dest" "the marked line stays out, because init.lua was missing. zanmarchy apply adds it again with the folder"
      ;;
    dir-*)
      # One that holds something else stays.
      if [[ -d $HOME/${dest#\~/} ]] && ! behind_link "$dest"; then
        rmdir -- "$HOME/${dest#\~/}" 2>/dev/null || [[ -n $(ls -A -- "$HOME/${dest#\~/}") ]] || trouble "$dest" "it could not be removed"
      fi
      ;;
    link-*)
      if [[ $dest == "$kept_folder" ]]; then keep "$dest" "it stays a real folder"; else relink "$dest" "$old" "$mode" "$new"; fi
      ;;
  esac
done

# The journal goes back too, so the next apply knows what is there.
if grep -qxF -- "$info" "$state/journal" 2>/dev/null; then
  if [[ -f $run/journal.before ]]; then
    cp -p -- "$run/journal.before" "$state/journal.new" && cmp -s -- "$run/journal.before" "$state/journal.new" &&
      sync -- "$state/journal.new" && mv -f --no-copy -T -- "$state/journal.new" "$state/journal"
  else
    rm -- "$state/journal"
  fi || trouble "the journal" "it could not be put back"
fi
# The older journal may not know of them.
if [[ -s $run/removed ]]; then
  if [[ -f $state/journal ]]; then cp -p -- "$state/journal" "$state/journal.new"; else echo '# zanmarchy journal 1' >"$state/journal.new"; fi ||
    trouble "the journal" "it can't be written"
  while IFS= read -r dest; do
    grep -qxF -- "# removed $dest" "$state/journal.new" || printf '# removed %s\n' "$dest" >>"$state/journal.new" ||
      trouble "the journal" "it can't be written"
  done <"$run/removed"
  sync -- "$state/journal.new" && mv -f --no-copy -T -- "$state/journal.new" "$state/journal" || trouble "the journal" "it can't be written"
fi
sync -- "$state" && : >"$run/restored" || trouble "$run" "it could not be marked as undone"
if ((kept)); then echo "Undone, except for what is listed as kept."; exit 1; fi
echo "Undone: run $id."
