# What apply and its undo script both need to put things in place safely: links, waiting
# names, folder hashes, the checked swap of a folder, and the clean-up after a cut. Every
# backup folder gets a copy. Sourced, never run.
# shellcheck shell=bash

# Where an edit from the last moment before a swap is now, if it couldn't go back.
ZM_EDIT=''

# "~/a/b" as a path in $HOME.
zm_home_path() { printf '%s/%s' "$HOME" "${1#\~/}"; }

# Prints the first part of "~/..." below ~, the path itself included, that is a link.
# A second argument names one link to pass over.
zm_link_in() {
  local below=${1#\~/} path=$HOME part
  local -a parts
  IFS=/ read -r -a parts <<<"${below%/}"
  for part in "${parts[@]}"; do
    path+=/$part
    [[ "~${path#"$HOME"}" == "${2:-}" ]] && continue
    if [[ -L $path ]]; then printf '~%s' "${path#"$HOME"}"; return 0; fi
  done
  return 1
}

# Commands that the shared Hyprland bindings and autostart need.
zm_hypr_command() {
  case $1 in
    '~/.local/bin/default-app' | '~/.local/bin/close-app' | '~/.local/bin/hypr-errors-ai' | \
    '~/.local/lib/zanmarchy/emergency-launcher') return 0 ;;
    *) return 1 ;;
  esac
}

# Where a step's new content waits: next to the file it replaces, so a rename is enough.
zm_temp() { printf '%s/.%s.zanmarchy-%s' "${1%/*}" "${1##*/}" "$2"; }

# True (0) if a line of hyprland.lua that isn't a comment names the module hypr.zanmarchy,
# also as a path; 1 if none does, 2 if the file can't be read. A block comment counts as
# code, so in doubt the folder is loaded.
zm_loads_folder() {
  LC_ALL=C grep -aqE '^[[:space:]]*(([^-[:space:]]|-[^-]|--\[).*)?hypr.zanmarchy' -- "$1" 2>/dev/null
}

# Prints a line per thing in the folder, sorted: hash, mode and path between tabs, without
# file times. For anything but a file, find's letter for its type stands for the hash. Fails
# if something can't be read, or has a control character in its name.
zm_folder_list() {
  local type mode path hash list='' whole=''
  while IFS= read -r -d '' type && IFS= read -r -d '' mode && IFS= read -r -d '' path; do
    if [[ $type == end ]]; then whole=1; break; fi
    [[ $path != *[[:cntrl:]]* ]] || return 1
    hash=$type
    if [[ $type == f ]]; then
      hash=$(sha256sum 2>/dev/null <"$1/$path") || return 1
      hash=${hash%% *}
    fi
    list+=$hash$'\t'$mode$'\t'$path$'\n'
  done < <(find "$1/" -mindepth 1 -printf '%y\0%m\0%P\0' 2>/dev/null && printf 'end\0\0\0')
  [[ -n $whole ]] && LC_ALL=C sort <<<"${list%$'\n'}"
}

zm_folder_hash() {
  local list
  list=$(zm_folder_list "$1") && sha256sum <<<"$list" | cut -d' ' -f1
}

# zm_swap_folder trade|take TEMP HOME WANT RUN: the folder at HOME trades places with the
# one at TEMP or, with `take`, moves there. If it then turns out not to have the hash WANT,
# it was edited in the last moment, and goes back. Returns 0 when done, 1 when nothing moved,
# 2 when it went back, and 3 when it couldn't: then ZM_EDIT is where it is. Before it moves
# anything it leaves a mark in RUN: from then on TEMP may hold an edit.
zm_swap_folder() {
  local mark=$5/swapped-${2##*-} saved=$3.zanmarchy-${5##*/}
  local -a how=(--no-copy -T)
  : >"$mark" && sync -- "$mark" "$5" || return 1
  if [[ $1 == trade ]]; then
    how+=(--exchange)
    mv "${how[@]}" -- "$2" "$3" || return 1
  else
    mv "${how[@]}" -- "$3" "$2" || return 1
  fi
  [[ $(zm_folder_hash "$2") != "$4" ]] || return 0
  mv "${how[@]}" -- "$2" "$3" && return 2
  ZM_EDIT=$2
  [[ ! -e $saved && ! -L $saved ]] && mv --no-copy -T -- "$2" "$saved" && ZM_EDIT=$saved
  return 3
}

# zm_drop_folder TEMP HOME BEFORE RUN: removes a folder that waits at TEMP. BEFORE is HOME's
# hash before the swap, or nothing if it was absent. After a swap, TEMP is the folder that
# was swapped out. If that holds anything RUN has not listed, the owner edited it in the last
# moment: it moves to a name of its own, in ZM_EDIT, and is never deleted.
zm_drop_folder() {
  local temp=$1 now='' list saved=$2.zanmarchy-${4##*/}
  [[ -d $1 && ! -L $1 ]] || return 0
  if [[ -e $2 ]]; then now=$(zm_folder_hash "$2") || now='?'; fi
  if [[ -e $4/swapped-${1##*-} && $now != "$3" ]]; then
    list=$(zm_folder_list "$1") || list='?'
    LC_ALL=C grep -vxFf <(cat -- "$4/folder.old" "$4/folder.new" 2>/dev/null) <<<"$list" >/dev/null
    # 1: every line is in a listing.
    if (($? != 1)) && [[ -n $list ]]; then
      ZM_EDIT=$1
      [[ ! -e $saved && ! -L $saved ]] && mv --no-copy -T -- "$1" "$saved" && ZM_EDIT=$saved
      return
    fi
  fi
  rm -rf -- "${temp:?}"
}

# zm_mode_was FILE MODE: the mode is still the one a run's record says apply gave the file.
# False for a record without one, because a later chmod can't be ruled out then.
zm_mode_was() { [[ $2 == 0[0-7][0-7][0-7] ]] && ((8#$(stat -c %a -- "$1") == 8#$2)); }

# zm_clean_staged RUN: removes what a run left waiting beside the files, and its empty
# folders. Returns 1, with one of the names in ZM_LEFTOVER, if something can't be removed.
zm_clean_staged() {
  local kind old new mode flag dest home temp i
  local -a dirs=()
  ZM_LEFTOVER='' ZM_EDIT=''
  while IFS=$'\t' read -r kind old new mode flag dest; do
    [[ $kind != '#'* && $dest == '~/'?* && /$dest/ != */../* ]] || continue
    # Behind a link that wasn't replaced, nothing was staged and nothing is ours.
    zm_link_in "${dest%/*}" >/dev/null && continue
    home=$(zm_home_path "$dest") temp=$(zm_temp "$(zm_home_path "$dest")" "$kind")
    if [[ $kind == dir ]]; then
      # A first install requests some empty directories. Undo and failed staging
      # still remove them when empty, just like other new directories.
      [[ $mode == dir && ${2:-} == keep-install-dirs ]] || dirs+=("$home")
    elif [[ $kind == link && -L $temp ]]; then
      # The old link, after the folder took its place, or after an undo put the link back.
      if [[ $(readlink -- "$temp") == "$old" ]] && [[ (! -L $home && -d $home) || $(readlink -- "$home") == "$old" ]]; then
        rm -- "$temp" || ZM_LEFTOVER=$temp
      fi
    elif [[ $kind == link && -d $temp ]]; then
      # The copy that never took the link's place.
      [[ -L $home ]] && { rm -rf -- "${temp:?}" || ZM_LEFTOVER=$temp; }
    elif [[ $kind-$mode == @(create|update)-dir ]]; then
      zm_drop_folder "$temp" "$home" "${old#-}" "$1" || ZM_LEFTOVER=$temp
    elif [[ -f $temp && ! -L $temp ]]; then
      rm -f -- "$temp" || ZM_LEFTOVER=$temp
    fi
  done <"$1/actions"
  for ((i = ${#dirs[@]} - 1; i >= 0; i--)); do
    [[ -d ${dirs[i]} && ! -L ${dirs[i]} ]] && rmdir -- "${dirs[i]}" 2>/dev/null
  done
  [[ -z $ZM_LEFTOVER ]]
}
