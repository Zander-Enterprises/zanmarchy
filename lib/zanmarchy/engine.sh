# The decisions behind `zanmarchy plan` and `zanmarchy apply`: for one profile, what happens
# to each file the manifests name. Sourced after common.sh, never run. Reads; writes
# nothing, not even a temporary file: plan.sh shows the decisions, apply.sh carries them
# out. Rules: docs/apply.md
# shellcheck shell=bash

shopt -u patsub_replacement 2>/dev/null # '&' in a value is kept as it is
# shellcheck source=swap.sh
source "${BASH_SOURCE[0]%/*}/swap.sh" || exit 1

ZM_HYPR_DEST='~/.config/hypr/hyprland.lua'
# Where Omarchy's bootstrap finds the module the marked line loads (docs/apply.md).
ZM_INIT_DEST=$ZM_FOLDER/init.lua
ZM_BASH_DEST='~/.bashrc'
ZM_EDITOR_DEST='~/.config/bash/zanmarchy/editor.bash'

# zm_mark DEST: the edit to a file Omarchy seeds, one marked line after a line of Omarchy's.
# The anchor must be the whole line, so what follows it is a statement of its own.
zm_mark() {
  if [[ $1 == "$ZM_HYPR_DEST" ]]; then
    ZM_MARK='-- zanmarchy:apply'
    ZM_MARK_LINE="require(\"hypr.zanmarchy.init\") $ZM_MARK"
    ZM_ANCHOR='require("default.hypr.omarchy")'
    ZM_ANCHOR_RE='^[[:space:]]*require\("default\.hypr\.omarchy"\)[[:space:]]*;?[[:space:]]*(--([^[].*)?)?$'
  else
    ZM_MARK='# zanmarchy:editor'
    ZM_MARK_LINE='[[ -r "$HOME/.config/bash/zanmarchy/editor.bash" ]] && source "$HOME/.config/bash/zanmarchy/editor.bash" || : '$ZM_MARK
    ZM_ANCHOR='source "$OMARCHY_PATH/default/bash/rc"'
    ZM_ANCHOR_RE='^[[:space:]]*source "\$OMARCHY_PATH/default/bash/rc"[[:space:]]*(#.*)?$'
  fi
}

# One decision, its fields joined by ZM_SEP. zm_record OUTCOME CLASS DEST SOURCE MODE METHOD
# PRIVATE SKIPPED REASON PATH sets ZM_RECORD. Read it back into names, in this order.
ZM_SEP=$'\x1f'
zm_record() { local IFS=$ZM_SEP; ZM_RECORD="$*"; }

# Links into ~/dotfiles. ZM_LINK_STATE remembers zm_check_link's answer for each link, and
# ZM_LINKS lists the links apply replaces with a real copy before it writes.
declare -gA ZM_LINK_STATE=()
ZM_LINKS=()

# zm_link_blocks DEST: true, with the reason in ZM_BLOCKED, if a link on the way keeps apply
# from writing DEST. With ZM_REPLACE_LINKS=1 a link that zm_check_link accepts doesn't.
zm_link_blocks() {
  local link nested
  ZM_BLOCKED=''
  link=$(zm_link_in "$1") || return 1
  # Login Guard requires real parent directories for its systemd user units.
  if [[ $link == '~/.config' && ( -e $HOME/.config/hypr || -L $HOME/.config/hypr ) ]]; then
    ZM_BLOCKED="Login Guard cannot install its units below a linked ~/.config. Keep the desktop linked"
    return 0
  fi
  if ((!${ZM_REPLACE_LINKS:-0})); then
    ZM_BLOCKED="$link is a link; apply never writes through one"
    if ! zm_into_dotfiles "$link" >/dev/null; then return 0; fi
    if [[ $link == '~/.config/hypr' ]]; then
      ZM_BLOCKED+=". Upgrade and verify Login Guard before using --replace-links. See docs/laptop-pilot.md"
    else
      ZM_BLOCKED+=". --replace-links first makes it a real copy"
    fi
    return 0
  fi
  if [[ -z ${ZM_LINK_STATE[$link]+set} ]]; then
    zm_check_link "$link"
    ZM_LINK_STATE[$link]=$ZM_LINK_PROBLEM
  fi
  if [[ -n ${ZM_LINK_STATE[$link]} ]]; then
    ZM_BLOCKED="$link is a link that can't be replaced: ${ZM_LINK_STATE[$link]}"
    return 0
  fi
  nested=$(zm_link_in "$1" "$link") || return 1
  ZM_BLOCKED="$nested is a link inside a linked folder; apply never writes through one"
}

# Prints where LINK ("~/...") leads, if that exists below ~/dotfiles.
zm_into_dotfiles() {
  local real dotfiles
  real=$(readlink -e -- "$(zm_home_path "$1")") && dotfiles=$(readlink -e -- "$HOME/dotfiles") || return 1
  [[ $real == "$dotfiles"/* ]] && printf '%s' "$real"
}

# zm_check_link LINK: sets ZM_LINK_PROBLEM to why a real copy can't take the link's place,
# or to nothing. Never opens a file: only names, types and link targets are read.
zm_check_link() {
  local link=$1 real type rel target
  ZM_LINK_PROBLEM=''
  if ! real=$(zm_into_dotfiles "$link"); then ZM_LINK_PROBLEM="it doesn't lead to something in ~/dotfiles"; return; fi
  if [[ $real$(readlink -- "$(zm_home_path "$link")") == *[[:cntrl:]]* ]]; then ZM_LINK_PROBLEM="its target has a control character"; return; fi
  if [[ ${real,,} == *login-guard* ]]; then ZM_LINK_PROBLEM="it leads to login-guard's emergency copy; repair ~/dotfiles first"; return; fi
  if zm_off_limits "$link" || zm_off_limits "~/${real##*/}"; then ZM_LINK_PROBLEM="it is on the never-manage list"; return; fi
  [[ -f $real ]] && return
  if [[ ! -d $real ]]; then ZM_LINK_PROBLEM="it leads to neither a file nor a folder"; return; fi
  while IFS= read -r -d '' type && IFS= read -r -d '' rel && IFS= read -r -d '' target; do
    if zm_private_folder "$link/$rel" || zm_off_limits "$link/$rel"; then
      ZM_LINK_PROBLEM="$link/$rel is on the never-manage list, so the folder can't be copied"
      return
    fi
    case $type in
      f | d) ;;
      l)
        # A relative link that leaves the folder would lead elsewhere from the copy.
        if [[ $target != /* && $(realpath -ms -- "$real/$rel/../$target")/ != "$real"/* ]]; then
          ZM_LINK_PROBLEM="$link/$rel is a relative link out of the folder"
          return
        fi
        ;;
      *) ZM_LINK_PROBLEM="$link/$rel is not a file, folder or link"; return ;;
    esac
  done < <(find "$real" -mindepth 1 -printf '%y\0%P\0%l\0' 2>/dev/null)
}

# The journal apply keeps. The first line is "# zanmarchy journal 1", then
# "sha256  private|-  ~/destination" per file; the last line for a destination counts.
# Other lines starting with # are notes; before each run's files is "# run <run> omarchy
# <version> profile <profile>". The version in the first line goes up when a line's fields
# change. The note "# seed ~/destination" is a seed apply wrote or found there, and "#
# removed ~/destination" one the owner had removed when a run was undone. A missing
# journal means apply wrote nothing yet. Sets ZM_JOURNAL, ZM_JOURNAL_PRIVATE and ZM_SEEDED,
# or returns 1 with the problem in ZM_JOURNAL_ERROR.
ZM_JOURNAL_HEADER='# zanmarchy journal 1'
zm_load_journal() {
  local file=${XDG_STATE_HOME:-$HOME/.local/state}/zanmarchy/journal hash flag dest header="" bad=0
  declare -gA ZM_JOURNAL=() ZM_JOURNAL_PRIVATE=() ZM_SEEDED=()
  ZM_JOURNAL_ERROR=''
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
    [[ $hash == '#' && $flag == @(seed|removed) && $dest == '~/'* ]] && ZM_SEEDED[$dest]=1
    [[ $hash == '#'* || -z $hash ]] && continue
    if [[ $hash =~ ^[0-9a-f]{64}$ && ($flag == private || $flag == -) && $dest == '~/'* ]]; then
      ZM_JOURNAL[$dest]=$hash ZM_JOURNAL_PRIVATE[$dest]=$flag
      # A seed's note follows its hash, so a later hash alone means it is no seed any more.
      unset 'ZM_SEEDED[$dest]'
    else
      bad=$((bad + 1))
    fi
  done < <(tail -n +2 -- "$file")
  if ((bad)); then ZM_JOURNAL_ERROR="the journal $file has $bad lines that are not understood"; return 1; fi
}

# ~/.config/zanmarchy/values: name=value lines, never run as code.
zm_load_values() {
  local file=$HOME/.config/zanmarchy/values line name value
  ZM_VALUES=()
  zm_link_in '~/.config/zanmarchy/values' >/dev/null && return 0
  [[ -f $file && -r $file ]] || return 0
  while IFS= read -r line || [[ -n $line ]]; do
    [[ $line =~ ^[[:space:]]*(#|$) || $line != *=* ]] && continue
    name=$(zm_trim "${line%%=*}") value=${line#*=}
    [[ $name =~ ^[A-Za-z0-9_-]+$ && $value =~ [^[:space:]] ]] || continue
    ZM_VALUES[$name]=$value
  done <"$file"
}

# Don't add a Git include that Git could follow into a link, block on, or fail to parse.
zm_identity_safe() {
  local file=$HOME/.config/zanmarchy/gitconfig
  zm_link_in '~/.config/zanmarchy/gitconfig' >/dev/null && return 1
  [[ -e $file ]] || return 0
  [[ -f $file && -r $file ]] &&
    git config --no-includes --file "$file" --list >/dev/null 2>&1 || return 1
  local rc=0
  git config --no-includes --file "$file" --get-regexp '^(include|includeif\..*)\.path$' >/dev/null 2>&1 || rc=$?
  [[ $rc == 1 ]]
}

# The private directory has no manifest children. Report paths only.
zm_private_setup() {
  local dir=$HOME/.config/zanmarchy gitfile=$HOME/.config/git/config
  local dest='~/.config/zanmarchy' include='~/.config/zanmarchy/gitconfig'
  if zm_link_in "$dest" >/dev/null || [[ -e $dir && ! -d $dir ]]; then
    ZM_PRIVATE_NOTES+=("$dest needs a real directory. Private setup skipped.")
    return 0
  fi
  if [[ ! -d $dir ]]; then
    if [[ ! -e $HOME/.config || -d $HOME/.config ]] && ! zm_off_limits "$dest"; then
      ZM_CREATE_PRIVATE=1
    fi
  elif [[ $(stat -c %a -- "$dir") != 700 ]]; then
    ZM_PRIVATE_NOTES+=("Check permissions on $dest. Recommended mode is 0700.")
  fi
  if ! zm_identity_safe; then
    ZM_PRIVATE_NOTES+=("Check $include. Expected a readable regular Git configuration without nested includes.")
    return 0
  fi
  if [[ ! -s $dir/gitconfig ]]; then
    ZM_PRIVATE_NOTES+=("Optional Git identity goes in $include. See profiles/examples/gitconfig.")
  fi
  if ! zm_link_in '~/.config/git/config' >/dev/null && [[ -f $gitfile ]] &&
    ! git config --file "$gitfile" --no-includes --get-all include.path 2>/dev/null |
      grep -Fx -e "$include" -e "$dir/gitconfig" >/dev/null; then
    ZM_PRIVATE_NOTES+=("For private identity, add once to ~/.config/git/config:"$'\n[include]\n    path = '"$include")
  fi
  return 0
}

# The hashes of the package's files, by their path below the checkout.
declare -gA ZM_PACKAGE_SUMS=()

# zm_check_package SOURCE...: what rook/package built is used whole or not at all. Every file
# in SHA256SUMS must have its hash, and every SOURCE must be listed there. Returns 1 with why
# in ZM_PACKAGE_PROBLEM.
zm_check_package() {
  local sums=$ZM_PACKAGE/SHA256SUMS hash file source
  ZM_PACKAGE_SUMS=() ZM_PACKAGE_PROBLEM=''
  [[ -e $ZANMARCHY_REPO_DIR/$sums ]] || { ZM_PACKAGE_PROBLEM="nothing is packaged"; return 1; }
  zm_real_source "$ZANMARCHY_REPO_DIR" "$sums" || { ZM_PACKAGE_PROBLEM="the package is damaged: SHA256SUMS is $ZM_SOURCE_PROBLEM"; return 1; }
  while read -r hash file; do
    [[ $hash =~ ^[0-9a-f]{64}$ && /$file/ != */../* ]] && zm_real_source "$ZANMARCHY_REPO_DIR" "$ZM_PACKAGE/$file" &&
      [[ $(zm_sha <"$ZANMARCHY_REPO_DIR/$ZM_PACKAGE/$file") == "$hash" ]] ||
      { ZM_PACKAGE_PROBLEM="the package is damaged: ${file//[[:cntrl:]]/ } is missing or not as it was built"; return 1; }
    ZM_PACKAGE_SUMS[$ZM_PACKAGE/$file]=$hash
  done <"$ZANMARCHY_REPO_DIR/$sums"
  for source; do
    [[ -n ${ZM_PACKAGE_SUMS[$source]:-} ]] ||
      { ZM_PACKAGE_PROBLEM="the package is damaged: ${source#"$ZM_PACKAGE/"} is not in SHA256SUMS"; return 1; }
  done
}

# Takes every packaged file out of the caller's `win` if the package can't be used, and
# says so in ZM_PACKAGE_NOTE.
zm_decide_package() {
  local target source method _
  local -a packaged=() sources=()
  ZM_PACKAGE_NOTE=''
  for target in "${!win[@]}"; do
    IFS='|' read -r _ _ source _ _ method _ <<<"${ZM_ENTRIES[${win[$target]}]}"
    [[ $method == package ]] && packaged+=("$target") sources+=("$source")
  done
  ((${#packaged[@]})) || return 0
  zm_check_package "${sources[@]}" && return
  ZM_PACKAGE_NOTE="Rook was not installed or updated: $ZM_PACKAGE_PROBLEM. Run rook/package in the checkout, then apply again."
  for target in "${packaged[@]}"; do unset 'win[$target]'; done
}

# Prints a source's content. "git:PATH" is a repository file, read from the git object the
# manifest check saw, never from the disk: a file swapped for a link after that check could
# leak a private one. "pkg:PATH" is a built file, whose hash zm_check_package has checked.
# Anything else is a machine override's path.
zm_content() {
  local file=${1#git:}
  if [[ $1 == pkg:* ]]; then cat -- "$ZANMARCHY_REPO_DIR/${1#pkg:}"; return; fi
  if [[ $1 != git:* ]]; then cat -- "$1"; return; fi
  # Run in the file's own folder, so a submodule's file is read from the submodule.
  git -C "$(dirname -- "$ZANMARCHY_REPO_DIR/$file")" --no-replace-objects cat-file blob "${ZM_BLOBS[$file]:-none}"
}

# zm_render SOURCE: sets ZM_RENDERED, or returns 1 with the missing names in ZM_MISSING.
# One pass, so a value is kept as it is even if it holds @@name@@ itself.
zm_render() {
  local rest name out='' re='@@([A-Za-z0-9_-]+)@@'
  ZM_RENDERED='' ZM_MISSING=''
  IFS= read -r -d '' rest < <(zm_content "$1")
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

# Prints what apply installs for a source: rendered, or as it is.
zm_new_content() {
  if [[ $2 == render ]]; then zm_render "$1" && printf '%s' "$ZM_RENDERED"; else zm_content "$1"; fi
}

# True if the source holds a NUL byte, which a rendered file can't keep.
zm_has_nul() { [[ $(zm_content "$1" | tr -d '\0' | wc -c) != "$(zm_content "$1" | wc -c)" ]]; }

zm_mode_of() { printf '%04o' "$((8#$(stat -L -c %a -- "$1")))"; }

# zm_kept_mode MODE NOW: MODE, but for group and others no read or write permission that NOW
# lacks, and nothing at all for a file private to its owner. So no file is made more open.
zm_kept_mode() {
  local allowed=$((8#700))
  ((!(8#$2 & 8#077))) || allowed=$((8#$2 | 8#711))
  printf '%04o' "$((8#$1 & allowed))"
}

# zm_held_back DEST MODE KEPT: what to say when a permission of Zanmarchy's is held back.
# Adds it to ZM_KEPT and sets ZM_HELD.
zm_held_back() {
  ZM_HELD="mode stays $3, Zanmarchy's is $2: apply makes no file that exists more open"
  ZM_KEPT+=("$1: $ZM_HELD")
}

# The hash of what stdin holds.
zm_sha() { sha256sum | cut -d' ' -f1; }

# zm_with_line FILE DEST: prints FILE with DEST's marked line added after its anchor.
zm_with_line() {
  local n
  zm_mark "$2"
  n=$(LC_ALL=C grep -anE -m1 -- "$ZM_ANCHOR_RE" "$1") || return 1
  n=${n%%:*}
  head -n "$n" -- "$1" || return 1
  # An anchor that is the last line may lack its newline.
  [[ $(head -n "$n" -- "$1" | wc -l) == "$n" ]] || echo
  printf '%s\n' "$ZM_MARK_LINE" && tail -n "+$((n + 1))" -- "$1"
}

# Prints FILE without DEST's marked line: zm_without_line FILE DEST.
zm_without_line() { zm_mark "$2"; grep -avF -- "$ZM_MARK" "$1"; }

# zm_plan PROFILE: decides every file for that profile. Needs zm_load_never_list and
# zm_read_manifests to have run without errors. Sets ZM_PLAN, one record (zm_record) per
# file. OUTCOME is create, update, unchanged or leave. PRIVATE is 1 for a rendered file or a
# machine override, whose content is never shown. SKIPPED is 1 when the file could not be
# put in place (a link, a missing value, something else there). PATH is the file apply
# would read. ZM_LINE is the same record for the marked line. The files in ZM_FOLDER have
# one record together, for the whole folder. ZM_RECORDS is ZM_PLAN and then the two lines.
#
# With ZM_ONLY, a manifest's name, only the files that manifest decides are looked at: no
# folder, no lines and no never entries.
ZM_ONLY=''
# True if the entry ZM_ENTRIES[INDEX] is in the manifest NAME: zm_from_manifest INDEX NAME.
zm_from_manifest() { [[ ${ZM_ENTRIES[$1]} == "config/apply.d/$2:"* ]]; }
zm_plan() {
  local link reason
  ZM_LINK_STATE=()
  zm_plan_files "$1"
  # Even a monitor seed can trigger the exchange.
  # Keep the legacy link if the new public module and loader cannot go in together.
  for link in "${ZM_LINKS[@]}"; do
    [[ $link == '~/.config/hypr' ]] || continue
    if zm_public_loader && [[ -z $ZM_FOLDER_PRIVATE ]]; then continue; fi
    IFS=$ZM_SEP read -r _ _ _ _ _ _ _ _ reason _ <<<"$ZM_LINE"
    if [[ $ZM_LINE == unchanged* ]]; then reason="Login Guard needs a marked loader in the apply journal"; fi
    [[ -z $ZM_FOLDER_PRIVATE ]] || reason="Login Guard cannot back up a private module"
    ZM_LINK_STATE[$link]="the desktop needs a public module and active loader. $reason"
    zm_plan_files "$1"
    break
  done
}

# A preexisting line alone cannot identify the version Login Guard should restore.
zm_public_loader() {
  [[ $ZM_LINE == create* ]] && return 0
  [[ $ZM_LINE == unchanged* && $ZM_FOLDER_OUTCOME == @(unchanged|update) ]] || return 1
  [[ ${ZM_JOURNAL_PRIVATE[$ZM_HYPR_DEST]:-} == - ]] || return 1
  zm_mark "$ZM_HYPR_DEST"
  grep -Fxq -- "$ZM_MARK_LINE" "$HOME/.config/hypr/hyprland.lua"
}

zm_plan_files() {
  local p=$1 line idx target rank best i class source dest mode method profiles where
  local -a f
  local -A win=() winrank=()
  local -a unit=()
  ZM_PLAN=() ZM_KEPT=()
  zm_load_values

  # Which entry decides each file: a file entry beats a folder entry, a deeper folder
  # beats a shallower one, and a profile entry beats one for `all`.
  for line in "${ZM_FILES[@]}"; do
    idx=${line%%|*} target=${line#*|}
    IFS='|' read -r -a f <<<"${ZM_ENTRIES[idx]}"
    zm_entry_applies "${f[6]}" "$p" || continue
    [[ ${f[2]} == */ ]] && rank=0 || rank=1
    rank=$((rank * 100000 + ${#f[3]} * 10))
    [[ ${f[6]} == all ]] || rank=$((rank + 1))
    if [[ -z ${win[$target]:-} ]] || ((rank > winrank[$target])); then
      win[$target]=$idx winrank[$target]=$rank
    fi
  done
  # What another manifest decides is dropped only now, so both kinds of run agree on a file.
  if [[ -n $ZM_ONLY ]]; then
    for target in "${!win[@]}"; do zm_from_manifest "${win[$target]}" "$ZM_ONLY" || unset 'win[$target]'; done
  fi
  if [[ $ZM_ONLY == skills ]]; then zm_preflight_skills; fi
  zm_decide_package
  ZM_PRIVATE_NOTES=() ZM_CREATE_PRIVATE=0
  local git_dest='~/.config/git/config'
  if [[ -z $ZM_ONLY && -n ${win[$git_dest]:-} ]] && zm_from_manifest "${win[$git_dest]}" private; then
    zm_private_setup
  fi

  for target in "${!win[@]}"; do
    IFS='|' read -r where class source dest mode method profiles <<<"${ZM_ENTRIES[${win[$target]}]}"
    [[ $source == */ ]] && source=$source${target#"$dest"}
    if [[ $target == "$ZM_FOLDER"/* ]]; then
      unit+=("$target$ZM_SEP$source$ZM_SEP$mode$ZM_SEP$method")
    else
      zm_decide "$class" "$target" "$source" "$mode" "$method"
    fi
  done
  ((${#unit[@]})) && mapfile -t unit < <(printf '%s\n' "${unit[@]}" | LC_ALL=C sort)
  zm_decide_folder "${unit[@]}"
  for i in "${!ZM_ENTRIES[@]}"; do
    IFS='|' read -r where class source dest mode method profiles <<<"${ZM_ENTRIES[i]}"
    [[ $class == never && -z $ZM_ONLY ]] || continue
    zm_entry_applies "$profiles" "$p" || continue
    zm_record leave never "$dest" - - - 0 0 "never touched: Omarchy, a program or the user owns it" ''
    ZM_PLAN+=("$ZM_RECORD")
  done
  ((${#ZM_PLAN[@]})) && mapfile -t ZM_PLAN < <(printf '%s\n' "${ZM_PLAN[@]}" | LC_ALL=C sort -t "$ZM_SEP" -k3,3)
  if [[ $ZM_ONLY == skills ]]; then zm_order_skills; fi
  ZM_LINE='' ZM_EDITOR_LINE='' ZM_FOLDER_STOP=''
  if [[ -z $ZM_ONLY ]]; then
    zm_decide_line
    zm_decide_editor_line
  fi
  ZM_RECORDS=("${ZM_PLAN[@]}" ${ZM_LINE:+"$ZM_LINE"} ${ZM_EDITOR_LINE:+"$ZM_EDITOR_LINE"})
  zm_decide_links
}

# The next three work on their caller's src, source, method and private. They return 1, with
# the reason in ZM_WHY, when what they look at can't be used.
#
# zm_override DEST: the machine's own copy wins over the repository's, whole and as it is.
# One that is a link, or below one, or not a file, is never read, and neither copy is used.
zm_override() {
  local override="~/.config/zanmarchy/override/${1#\~/}" path link
  path=$(zm_home_path "$override")
  link=$(zm_link_in "$override") || [[ -e $path ]] || return 0
  private=1 source=$override
  if [[ -n $link ]]; then
    ZM_WHY="the machine override $override can't be used: $link is a link. Replace it with a plain file or remove it"
    return 1
  elif [[ ! -f $path || ! -r $path ]]; then
    ZM_WHY="the machine override $override is not a plain file it can read. Replace it with one or remove it"
    return 1
  fi
  src=$path method=copy
}

# The source can be read and, if it is a template, rendered (into ZM_RENDERED).
zm_usable() {
  if ! zm_content "$src" >/dev/null 2>&1; then
    ZM_WHY="$source can't be read"
  elif [[ $method == render ]] && zm_has_nul "$src"; then
    ZM_WHY="$source holds a NUL byte, so it can't be rendered"
  elif [[ $method == render ]] && ! zm_render "$src"; then
    ZM_WHY="no value for $ZM_MISSING in ~/.config/zanmarchy/values"
  else
    return 0
  fi
  return 1
}

# zm_lua_ok DEST: the syntax of a Lua file. luac -p only reads; it runs nothing and writes
# nothing. Hyprland uses Lua 5.5, so that version is tried first. Sets ZM_LUA_NOTE when
# there is no luac.
zm_lua_ok() {
  local luac why
  [[ $1 == *.lua ]] || return 0
  if ! luac=$(command -v luac5.5 || command -v luac); then
    ZM_LUA_NOTE="The Lua files were NOT checked for syntax errors: this PC has no luac."
    return 0
  fi
  why=$(zm_new_content "$src" "$method" | "$luac" -p - 2>&1) && return
  # The message quotes the line's text.
  ((private)) && why="its content is private, so the error is not shown"
  ZM_WHY="Lua syntax error: ${why//[[:cntrl:]]/ }" # a record is one line
  return 1
}

# zm_in_the_way DEST: true, with the reason in ZM_BLOCKED, if something that is not a folder
# is where a folder above DEST belongs.
zm_in_the_way() {
  local parent=${1%/*}
  while [[ $parent != '~' && ! -e $(zm_home_path "$parent") ]]; do parent=${parent%/*}; done
  [[ $parent != '~' && ! -d $(zm_home_path "$parent") ]] || return 1
  ZM_BLOCKED="$parent is not a folder, and one belongs there. Move it away, then run zanmarchy apply again"
}

# zm_decide CLASS DEST SOURCE MODE METHOD: adds one record to ZM_PLAN.
zm_decide() {
  local class=$1 dest=$2 source=$3 mode=$4 method=$5 home src private=0 now same want
  local outcome reason skipped=0
  home=$(zm_home_path "$dest")
  src=git:$source
  [[ $method != package ]] || src=pkg:$source
  # Rendered files, files apply journaled as private and, as a second guard (the manifest
  # check refuses them), anything in the private folder are never shown.
  [[ $method == render || ${ZM_JOURNAL_PRIVATE[$dest]:-} == private ]] && private=1
  [[ $dest == '~/.config/zanmarchy/'* ]] && private=1

  zm_decided() { # OUTCOME REASON
    zm_record "$1" "$class" "$dest" "$source" "$mode" "$method" "$private" "$skipped" "$2" "$src"
    ZM_PLAN+=("$ZM_RECORD")
  }

  if [[ $ZM_ONLY == skills && -n ${ZM_SKILL_KEEP[$dest]:-} ]]; then
    skipped=1
    zm_decided leave "existing or previously seeded directory kept as a whole"
    return
  fi
  # Behind a link apply will replace, the reads below see what the copy will hold.
  if zm_link_blocks "$dest" || zm_in_the_way "$dest"; then
    skipped=1
    zm_decided leave "$ZM_BLOCKED"
    return
  fi
  if [[ $ZM_ONLY != skills ]] && ! zm_override "$dest"; then
    skipped=1
    zm_decided leave "$ZM_WHY"
    return
  fi

  if [[ -e $home && ! -f $home ]]; then
    skipped=1
    zm_decided leave "something that is not a file is in its place"
    return
  fi
  if [[ -e $home && $class == seed ]]; then
    zm_decided leave "seeded once and already present"
    return
  fi
  if [[ ! -e $home && $class == seed && -n ${ZM_JOURNAL[$dest]:-}${ZM_SEEDED[$dest]:-} ]]; then
    zm_decided leave "seeded once and removed since, so it is not written again"
    return
  fi
  if [[ -e $home && ! -r $home ]]; then
    skipped=1
    zm_decided leave "it can't be read, so it is not compared"
    return
  fi
  if [[ $dest == '~/.config/git/config' ]] && ! zm_identity_safe; then
    skipped=1
    zm_decided leave "check ~/.config/zanmarchy/gitconfig before enabling the identity include"
    return
  fi
  if ! zm_usable; then
    skipped=1
    zm_decided leave "$ZM_WHY"
    return
  fi
  if [[ ! -e $home ]]; then
    zm_decided create ""
    return
  fi

  # An own file that exists.
  if [[ $method == render ]]; then
    cmp -s -- "$home" <(printf '%s' "$ZM_RENDERED") && same=1 || same=0
  else
    cmp -s -- "$home" <(zm_content "$src") && same=1 || same=0
  fi
  now=$(zm_mode_of "$home")
  # The mode apply would give the file. It adopts only a file that has Zanmarchy's own.
  want=$mode
  [[ -z ${ZM_JOURNAL[$dest]:-} ]] || want=$(zm_kept_mode "$mode" "$now")
  if ((same)) && [[ $now == "$want" ]]; then
    reason=''
    [[ -n ${ZM_JOURNAL[$dest]:-} ]] || reason="same as Zanmarchy's; apply will adopt it"
    if [[ $want != "$mode" ]]; then
      zm_held_back "$dest" "$mode" "$want"
      reason=$ZM_HELD mode=$want
    fi
    zm_decided unchanged "$reason"
  elif [[ -n ${ZM_JOURNAL[$dest]:-} ]]; then
    if [[ $(sha256sum -- "$home") == "${ZM_JOURNAL[$dest]} "* ]]; then
      reason=''
      [[ $now == "$want" ]] || reason="mode $now -> $want"
      if [[ $want != "$mode" ]]; then
        zm_held_back "$dest" "$mode" "$want"
        reason+="${reason:+; }$ZM_HELD" mode=$want
      fi
      zm_decided update "$reason"
    else
      zm_decided leave "edited by the user since apply wrote it"
    fi
  else
    skipped=1
    if ((private)); then
      zm_decided leave "edited by the user: apply didn't write it, so it is never replaced; move it first"
    elif ((same)); then
      zm_decided leave "edited by the user: mode $now, Zanmarchy's is $mode"
    else
      zm_decided leave "edited by the user: it differs from Zanmarchy's and apply didn't write it"
    fi
  fi
}

# Prints how to start over with the folder: one command, on a line of its own, for a name that
# is still free, and with -T, which never moves into a folder. Never one that moves something
# in ~/dotfiles. In a record, which is one line, zm_one_line joins the two.
zm_one_line() { printf '%s' "${1//$'\n'  / }"; }
zm_start_over() {
  local name='~/.config/zanmarchy-hypr-old' n=1 command=zanmarchy link
  if link=$(zm_link_in "$ZM_FOLDER"); then printf '%s' "put a real folder in the place of the link $link first"; return; fi
  while [[ -e $(zm_home_path "$name") || -L $(zm_home_path "$name") ]]; do n=$((n + 1)) name="~/.config/zanmarchy-hypr-old-$n"; done
  command -v zanmarchy >/dev/null || printf -v command %q "${here:-.}/zanmarchy"
  command+=" apply"
  [[ ${ZM_PLAN_PROFILE_SOURCE:-} != given ]] || command+=" --profile $ZM_PLAN_PROFILE"
  printf 'run this (until it has finished, a login may show a Lua error and miss settings):\n  %s' "mv -T $ZM_FOLDER $name && $command"
}

# zm_decide_folder [DEST SOURCE MODE METHOD, joined by ZM_SEP]...: decides about ZM_FOLDER as
# one unit. It is swapped whole, or left alone whole. Adds one record to ZM_PLAN and sets:
#   ZM_FOLDER_OUTCOME, _REASON   that record's, or nothing if no file goes there
#   ZM_FOLDER_OLD, _NEW what it holds, and will hold (zm_folder_list); _NEW only when usable
#   ZM_FOLDER_FILES     what to write: source, method, mode and path in the folder
#   ZM_FOLDER_PRIVATE   the paths among them with private content, a line each
#   ZM_FOLDER_DIFFS     what is not as apply wrote it, if so
#   ZM_FOLDER_GONE      the files among those that are missing
zm_decide_folder() {
  local r dest source mode method src private rel hash home outcome=leave reason='' wait='' new='' flag=0 unread=''
  local journal=${ZM_JOURNAL[$ZM_FOLDER]:-} want untouched=0
  local -A dirs=()
  ZM_FOLDER_OUTCOME='' ZM_FOLDER_REASON='' ZM_FOLDER_OLD='' ZM_FOLDER_NEW='' ZM_FOLDER_FILES=() ZM_FOLDER_PRIVATE=''
  ZM_FOLDER_DIFFS='' ZM_FOLDER_GONE='' ZM_LUA_NOTE=''
  (($#)) || return 0
  [[ ${ZM_JOURNAL_PRIVATE[$ZM_FOLDER]:-} == private ]] && flag=1
  home=$(zm_home_path "$ZM_FOLDER")
  if [[ -d $home ]]; then
    ZM_FOLDER_OLD=$(zm_folder_list "$home") || unread=1
    # A mode the owner changed is an edit, and is left to the comparison below.
    [[ -n $unread || $(zm_sha <<<"$ZM_FOLDER_OLD") != "$journal" ]] || untouched=1
  fi
  for r in "$@"; do
    IFS=$ZM_SEP read -r dest source mode method <<<"$r"
    rel=${dest#"$ZM_FOLDER"/} src=git:$source private=0
    [[ $method == render ]] && private=1
    if ! zm_override "$dest" || ! zm_usable || ! zm_lua_ok "$dest"; then
      wait+="${wait:+; }$dest: $ZM_WHY"
      ((private)) && flag=1
      continue
    fi
    ((private)) && flag=1 ZM_FOLDER_PRIVATE+=$rel$'\n'
    if ((untouched)) && [[ -f $home/$rel ]]; then
      want=$(zm_kept_mode "$mode" "$(zm_mode_of "$home/$rel")")
      [[ $want == "$mode" ]] || zm_held_back "$dest" "$mode" "$want"
      mode=$want
    fi
    ZM_FOLDER_FILES+=("$src$ZM_SEP$method$ZM_SEP$mode$ZM_SEP$rel")
    hash=$(zm_new_content "$src" "$method" | zm_sha)
    printf -v mode %o "$((8#$mode))" # as find prints it
    new+=$hash$'\t'$mode$'\t'$rel$'\n'
    while [[ $rel == */* ]]; do rel=${rel%/*}; dirs[$rel]=1; done
  done
  for rel in "${!dirs[@]}"; do new+=d$'\t'755$'\t'$rel$'\n'; done
  new=$(LC_ALL=C sort <<<"${new%$'\n'}")

  if [[ -d $home ]]; then
    # While a source can't be used, $new lacks that file, and the folder may too.
    if [[ -z $unread && ($ZM_FOLDER_OLD != "$new" || -n $wait) && $(zm_sha <<<"$ZM_FOLDER_OLD") != "$journal" ]]; then
      zm_folder_compare "$new"
    fi
  fi
  [[ -n $wait ]] || ZM_FOLDER_NEW=$new
  if zm_link_blocks "$ZM_FOLDER" || zm_in_the_way "$ZM_FOLDER"; then
    reason=$ZM_BLOCKED
  elif [[ -n $wait ]]; then
    reason="the whole folder waits. $wait"
    [[ -z $journal || -z $ZM_FOLDER_DIFFS ]] || reason+=". It is also not as apply wrote it: $ZM_FOLDER_DIFFS"
  elif [[ $new$'\n' != *$'\tinit.lua\n'* ]]; then
    reason="the whole folder waits: this profile has no init.lua"
  elif [[ ! -e $home ]]; then
    outcome=create
  elif [[ ! -d $home ]]; then
    reason="something that is not a folder is in its place"
  elif [[ -n $unread ]]; then
    reason="it holds something that can't be read, or has a control character in its name"
  elif [[ -n $ZM_FOLDER_DIFFS ]]; then
    if [[ -n $journal ]]; then reason="not as apply wrote it"; else reason="apply didn't write it, and it differs"; fi
    reason+=": $ZM_FOLDER_DIFFS. Your own settings belong in ~/.config/zanmarchy/hypr.lua. To get Zanmarchy's files, $(zm_start_over)"
  elif [[ $ZM_FOLDER_OLD == "$new" ]]; then
    outcome=unchanged
    [[ -n $journal ]] || reason="same as Zanmarchy's; apply will adopt it"
  else
    outcome=update
  fi
  ZM_FOLDER_OUTCOME=$outcome ZM_FOLDER_REASON=$reason
  zm_record "$outcome" own "$ZM_FOLDER" - - - "$flag" "$([[ $outcome == leave ]] && echo 1 || echo 0)" "$(zm_one_line "$reason")" "$home"
  ZM_PLAN+=("$ZM_RECORD")
}

# zm_folder_compare NEW: names what differs, in ZM_FOLDER_DIFFS and ZM_FOLDER_GONE. It
# compares with the set the journal's hash is of or, if no backup has that one, with the
# closest set of an earlier run. A folder apply never wrote is compared with NEW, and
# nothing counts as gone from it, nor from one that is a whole set of any earlier run.
zm_folder_compare() {
  local file n best='' known='' hash mode path sum present whole='' exact=''
  local -A was=() is=()
  if [[ -n ${ZM_JOURNAL[$ZM_FOLDER]:-} ]]; then
    present=$(zm_sha <<<"$ZM_FOLDER_OLD")
    for file in "${XDG_STATE_HOME:-$HOME/.local/state}"/zanmarchy/backups/*/folder.new; do
      [[ -f $file ]] || continue
      sum=$(zm_sha <"$file")
      [[ $sum != "$present" ]] || whole=1
      [[ -z $exact ]] || continue
      if [[ $sum == "${ZM_JOURNAL[$ZM_FOLDER]}" ]]; then known=$(<"$file") exact=1; continue; fi
      n=$(LC_ALL=C comm -3 -- "$file" - <<<"$ZM_FOLDER_OLD" | wc -l)
      [[ -n $best ]] && ((n > best)) && continue
      best=$n known=$(<"$file")
    done
  fi
  while IFS=$'\t' read -r hash mode path; do [[ -z $path ]] || was[$path]="$hash $mode"; done <<<"${known:-$1}"
  while IFS=$'\t' read -r hash mode path; do [[ -z $path ]] || is[$path]="$hash $mode"; done <<<"$ZM_FOLDER_OLD"
  while IFS= read -r path; do
    if [[ -z ${is[$path]:-} ]]; then
      n=missing
      [[ -z $known || -n $whole ]] || ZM_FOLDER_GONE+="${ZM_FOLDER_GONE:+, }$ZM_FOLDER/$path"
    elif [[ -z ${was[$path]:-} ]]; then
      n=added
    elif [[ ${is[$path]} != "${was[$path]}" ]]; then
      n=edited
    else
      continue
    fi
    ZM_FOLDER_DIFFS+="${ZM_FOLDER_DIFFS:+, }$path ($n)"
  done < <(printf '%s\n' "${!was[@]}" "${!is[@]}" | LC_ALL=C sort -u | grep .)
  [[ -n $ZM_FOLDER_DIFFS ]] || ZM_FOLDER_DIFFS="it is another version than the one apply wrote last"
}

# Check local Lua as text only. Never follow a nested link or print private Lua.
ZM_HYPR_CONFLICT="legacy Hyprland settings or conflicting bindings detected. Reconcile bindings and autostart first. Use o.rebind with key names for intentional overrides"
zm_legacy_hypr() {
  local file dest
  local -a files=()
  for dest in '~/.config/hypr/'{hyprland,bindings,autostart,workspaces,input,looknfeel,monitors}.lua '~/.config/zanmarchy/hypr.lua'; do
    zm_link_in "$dest" "${1:-}" >/dev/null && return 0
    file=$(zm_home_path "$dest")
    [[ -e $file ]] || continue
    [[ -f $file && -r $file ]] || return 0
    files+=("$file")
  done
  ((${#files[@]})) || return 1
  ! LC_ALL=C awk -f "${BASH_SOURCE[0]%/*}/hypr-bindings.awk" "${files[@]}"
}

# On fresh setups, do not unbind the stock shortcuts if a required helper
# was skipped or will be installed without execute permission.
zm_missing_helper() {
  local record outcome class dest source mode rest path
  for record in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r outcome class dest source mode rest <<<"$record"
    if [[ $dest == '~/.config/default-apps/apps.conf' ]]; then
      [[ $outcome == leave ]] || continue
      path=$(zm_home_path "$dest")
      if ! zm_link_in "$dest" >/dev/null && [[ -f $path && -s $path && -r $path ]]; then continue; fi
    elif ! zm_hypr_command "$dest"; then continue
    elif [[ $outcome == leave ]]; then
      path=$(zm_home_path "$dest")
      if ! zm_link_in "$dest" >/dev/null && [[ -f $path && -s $path && -x $path ]]; then continue; fi
    elif ((8#$mode & 0100)); then continue
    fi
    printf '%s' "$dest"
    return 0
  done
  return 1
}

# The marked line in hyprland.lua. It comes last, once the folder it loads is whole and
# Zanmarchy's. If it is there but init.lua isn't, it comes out. A line counts as there when
# it loads the folder, also without the mark (zm_loads_folder). Sets ZM_LINE, and
# ZM_FOLDER_STOP to why apply can't run at all: the line loads something that is missing,
# and apply can neither bring that back nor take the line out.
zm_decide_line() {
  local home init outcome=leave reason='' loads='' marked='' helper
  ZM_FOLDER_STOP=''
  home=$(zm_home_path "$ZM_HYPR_DEST") init=$(zm_home_path "$ZM_INIT_DEST")
  zm_mark "$ZM_HYPR_DEST"
  if [[ -f $home ]]; then
    zm_loads_folder "$home" && loads=1
    grep -aqF -- "$ZM_MARK" "$home" && marked=1
  fi
  if [[ -n $loads && $ZM_FOLDER_OUTCOME != create && ! (-f $init && -r $init) ]]; then
    if zm_link_blocks "$ZM_HYPR_DEST"; then
      reason=$ZM_BLOCKED
    elif zm_loads_folder <(zm_without_line "$home" "$ZM_HYPR_DEST"); then
      reason="it doesn't end in '$ZM_MARK'"
    else
      outcome=remove reason="it loads $ZM_INIT_DEST, which is missing"
    fi
    [[ $outcome == remove ]] ||
      ZM_FOLDER_STOP="$ZM_INIT_DEST is missing, and a line in $ZM_HYPR_DEST loads that folder. Apply can't take the line out: $reason. Take out the line that names hypr.zanmarchy yourself, then run zanmarchy apply again"
  elif [[ -n $loads && -n $ZM_FOLDER_GONE ]]; then
    ZM_FOLDER_STOP="$ZM_FOLDER_GONE: missing, and hyprland.lua loads that folder. Put it back (a file that a newer version dropped needn't be)"
    # Starting over only helps when apply has a whole new folder to install, and may do so.
    if zm_link_in "$ZM_FOLDER" >/dev/null; then :
    elif [[ -n $ZM_FOLDER_NEW ]]; then ZM_FOLDER_STOP+=". Or start over: $(zm_start_over)"; else ZM_FOLDER_STOP+=". $ZM_FOLDER_REASON"; fi
  elif zm_link_blocks "$ZM_HYPR_DEST"; then
    reason=$ZM_BLOCKED
  elif [[ ! -f $home ]]; then
    reason="hyprland.lua is missing"
  elif [[ -n $loads ]]; then
    outcome=unchanged reason="the marked line is there"
    [[ -n $marked ]] || reason="a line without apply's mark loads the folder already"
  elif [[ -n $marked ]]; then
    outcome=unchanged reason="the marked line is there, but commented out, so it stays out"
  elif ! LC_ALL=C grep -aqE -- "$ZM_ANCHOR_RE" "$home"; then
    reason="no $ZM_ANCHOR line to put it after"
  elif [[ -z $ZM_FOLDER_OUTCOME ]]; then
    reason="nothing installs the module it loads ($ZM_INIT_DEST)"
  elif zm_legacy_hypr "$(zm_link_in '~/.config/hypr' || :)"; then
    reason=$ZM_HYPR_CONFLICT
  elif helper=$(zm_missing_helper); then
    reason="$helper is unavailable. Keep Omarchy's shortcuts until the helper can be installed"
  elif [[ $ZM_FOLDER_OUTCOME == leave ]]; then
    reason="$ZM_FOLDER can't be put in place, and the line comes last"
  else
    outcome=create
  fi
  [[ -z $ZM_FOLDER_STOP ]] || reason="apply stops here: $(zm_one_line "$ZM_FOLDER_STOP")"
  zm_record "$outcome" line "$ZM_HYPR_DEST" - - - 0 0 "$reason" "$home"
  ZM_LINE=$ZM_RECORD
}

# The marked line in ~/.bashrc, which loads editor.bash. Sets ZM_EDITOR_LINE.
zm_decide_editor_line() {
  local home r outcome=leave reason='' editor='' class dest skipped _
  home=$(zm_home_path "$ZM_BASH_DEST")
  zm_mark "$ZM_BASH_DEST"
  for r in "${ZM_PLAN[@]}"; do
    IFS=$ZM_SEP read -r _ class dest _ _ _ _ skipped _ <<<"$r"
    [[ $dest == "$ZM_EDITOR_DEST" && $class != never && $skipped == 0 ]] && editor=1
  done
  if zm_link_blocks "$ZM_BASH_DEST"; then
    reason=$ZM_BLOCKED
  elif [[ ! -f $home ]]; then
    reason=".bashrc is missing"
  elif grep -qF -- "$ZM_MARK" "$home"; then
    outcome=unchanged reason="the marked line is there"
  elif ! LC_ALL=C grep -aqE -- "$ZM_ANCHOR_RE" "$home"; then
    reason="no $ZM_ANCHOR line to put it after"
  elif [[ -z $editor ]]; then
    reason="the file it loads won't be in place ($ZM_EDITOR_DEST)"
  else
    outcome=create
  fi
  zm_record "$outcome" line "$ZM_BASH_DEST" - - - 0 0 "$reason" "$home"
  ZM_EDITOR_LINE=$ZM_RECORD
}

# From the final decisions: ZM_LINKS, the links to replace because a file behind them is
# written or adopted.
zm_decide_links() {
  local r link outcome class dest _
  local -A seen=()
  ZM_LINKS=()
  for r in "${ZM_RECORDS[@]}"; do
    IFS=$ZM_SEP read -r outcome class dest _ <<<"$r"
    [[ $outcome == leave || ($outcome == unchanged && $class == line) ]] && continue
    link=$(zm_link_in "$dest") || continue
    [[ -n ${seen[$link]:-} ]] || ZM_LINKS+=("$link")
    seen[$link]=1
  done
}
