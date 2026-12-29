# Shared functions for `zanmarchy`. Sourced, never run. Reads; writes nothing.
# The manifest rules are in docs/apply.md; the JSON envelope is described there too.
# shellcheck shell=bash

ZM_SCHEMA_VERSION=1
ZM_PROFILES=(laptop desktop headless)

zm_trim() { local v=$1; v=${v#"${v%%[![:space:]]*}"}; printf '%s' "${v%"${v##*[![:space:]]}"}"; }

# A JSON string, quoted. Control characters other than newline, tab and CR are dropped.
zm_json_str() {
  local s=$1
  s=${s//\\/\\\\} s=${s//\"/\\\"}
  s=${s//$'\n'/\\n} s=${s//$'\t'/\\t} s=${s//$'\r'/\\r}
  s=$(LC_ALL=C; printf '%s' "${s//[$'\001'-$'\037']/}" | iconv -f UTF-8 -t UTF-8 -c)
  printf '"%s"' "$s"
}

# The checkout to read: $ZANMARCHY_REPO if set, else the checkout this command sits in,
# else the path recorded in ${XDG_STATE_HOME:-~/.local/state}/zanmarchy/repo. The first
# one found is used; if it has no config/apply.d, this fails and prints nothing.
zm_find_repo() {
  local here=$1 state=${XDG_STATE_HOME:-$HOME/.local/state}/zanmarchy/repo candidate
  if [[ -n ${ZANMARCHY_REPO:-} ]]; then
    candidate=$ZANMARCHY_REPO
  elif [[ -d $here/../config/apply.d && -e $here/../.git ]]; then
    candidate=$here/..
  elif [[ -f $state ]]; then
    IFS= read -r candidate <"$state" || true
  fi
  [[ -n ${candidate:-} && -d $candidate/config/apply.d ]] || return 1
  (CDPATH='' cd -- "$candidate" >/dev/null && pwd)
}

# Inspect old install locations, including retired commands and service aliases. Resolve
# indirect and dangling links without opening any target files.
zm_dotfiles_links() {
  local dotfiles item target
  local -a paths=(
    .config/{hypr,omarchy,alacritty,foot,ghostty,git,lazygit,default-apps,apps,mise,xdg-desktop-portal,fontconfig,starship.toml}
    .config/autostart/megasync.desktop
    .config/systemd/user/{claude-supervisor.service,claude-keep-sessions.service,claude-keep-sessions.timer}
    .config/systemd/user/{default.target.wants/claude-supervisor.service,timers.target.wants/claude-keep-sessions.timer}
    .config/systemd/user/xdg-desktop-portal.service.d/omarchy-wallpaper.conf
    .local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.omarchy.service
    .agents/AGENTS.md .claude/CLAUDE.md .codex/AGENTS.md .qwen/QWEN.md
  )
  # Include retired commands as well as today's helpers. Never run a link.
  for item in "$HOME"/.local/bin/*; do
    [[ -L $item ]] && paths+=("${item#"$HOME/"}")
  done
  ZM_DOTFILES_LINKS=()
  dotfiles=$(readlink -m -- "$HOME/dotfiles") || return 1
  for item in "${paths[@]}"; do
    [[ -L $HOME/$item ]] || continue
    target=$(readlink -m -- "$HOME/$item") || return 1
    if [[ $target == "$dotfiles" || $target == "$dotfiles"/* ]]; then
      ZM_DOTFILES_LINKS+=("~/$item")
    fi
  done
  return 0
}

# --- never-manage list. Sets ZM_NEVER from config/apply.d/never-manage.list.
zm_load_never_list() {
  local file=$1/config/apply.d/never-manage.list
  ZM_NEVER=()
  [[ -r $file ]] || return 1
  mapfile -t ZM_NEVER < <(grep -vE '^[[:space:]]*(#|$)' "$file" | while IFS= read -r l; do zm_trim "$l"; echo; done)
  ((${#ZM_NEVER[@]}))
}

# True if the path ("~/...") is on the never-manage list.
zm_off_limits() {
  local rule path=${1%/} part
  local -a parts
  IFS=/ read -r -a parts <<<"$path"
  for rule in "${ZM_NEVER[@]}"; do
    if [[ $rule == '~/'* ]]; then
      [[ $path == "$rule" || $path == "$rule"/* ]] && return 0
    else
      for part in "${parts[@]}"; do
        # shellcheck disable=SC2053 # the rule is a pattern
        [[ ${part,,} == ${rule,,} ]] && return 0
      done
    fi
  done
  return 1
}

# True if "~/..." is in ~/.config/zanmarchy, the private folder, where nothing is
# installed (docs/apply.md).
zm_private_folder() {
  [[ $1 == '~/.config/zanmarchy' || $1 == '~/.config/zanmarchy/'* ]]
}

# Zanmarchy's shared Hyprland settings. Apply swaps this folder whole (docs/apply.md).
ZM_FOLDER='~/.config/hypr/zanmarchy'

# Where rook/package leaves what it built, below the checkout.
ZM_PACKAGE=rook/app/target/rook-package

# True if Omarchy seeds the path ("~/..."): it is in /etc/skel or Omarchy's shipped config.
zm_omarchy_seeds() {
  local below=${1#\~/}
  local skel=${ZANMARCHY_SKEL_DIR:-/etc/skel} shipped=${ZANMARCHY_OMARCHY_CONFIG:-/usr/share/omarchy/config}
  [[ -e $skel/$below || ($below == .config/* && -e $shipped/${below#.config/}) ]]
}

# --- manifests
# zm_read_manifests REPO [DIR] checks manifests in DIR (default REPO/config/apply.d) against
# docs/apply.md. Sets:
#   ZM_MANIFESTS  manifest paths, relative to the repository when inside it
#   ZM_ENTRIES    one per entry: "where|class|source|destination|mode|method|profiles"
#   ZM_ERRORS     one per problem: "where: message", where is file:line
#   ZM_BLOBS      for each source file, the git object that holds its content
zm_read_manifests() {
  local repo=$1 file name n line pipes class source dest mode method profiles where
  local -a field
  ZM_MANIFESTS=() ZM_ENTRIES=() ZM_ERRORS=() ZM_FILES=()
  declare -gA ZM_BLOBS=()
  for file in "${2:-$repo/config/apply.d}"/*; do
    name=${file##*/}
    [[ -f $file && $name =~ ^[a-z0-9-]+$ ]] || continue
    name=${file#"$repo"/}
    ZM_MANIFESTS+=("$name")
    if [[ ! -r $file ]]; then ZM_ERRORS+=("$name: cannot be read"); continue; fi
    n=0
    while IFS= read -r line || [[ -n $line ]]; do
      n=$((n + 1))
      [[ $line =~ ^[[:space:]]*(#|$) ]] && continue
      where=$name:$n
      pipes=${line//[!|]/}
      if ((${#pipes} != 5)); then
        zm_err "$where" "expected six fields separated by '|', found $((${#pipes} + 1))"
        continue
      fi
      IFS='|' read -r -a field <<<"$line"
      class=$(zm_trim "${field[0]}") source=$(zm_trim "${field[1]}") dest=$(zm_trim "${field[2]}")
      mode=$(zm_trim "${field[3]}") method=$(zm_trim "${field[4]}") profiles=$(zm_trim "${field[5]:-}")
      zm_check_entry "$repo" "$where" "$class" "$source" "$dest" "$mode" "$method" "$profiles" &&
        ZM_ENTRIES+=("$where|$class|$source|$dest|$mode|$method|$profiles")
    done <"$file"
  done
  zm_check_overlaps
}

zm_err() { ZM_ERRORS+=("$1: $2"); }

# True if "~/..." has one spelling: no empty part (//), no . and no .. anywhere.
zm_plain_dest() { [[ $1 == '~/'?* && $1 != *//* && /$1/ != */../* && /$1/ != */./* ]]; }

# Checks one entry. For own and seed, adds "entry-index|file destination" to ZM_FILES.
zm_check_entry() {
  local repo=$1 where=$2 class=$3 source=$4 dest=$5 mode=$6 method=$7 profiles=$8
  local before=${#ZM_ERRORS[@]} file target count=0 sub status
  case $class in
    own | seed | never) ;;
    *) zm_err "$where" "unknown class '$class': use own, seed or never" ;;
  esac
  # One spelling per path, so the never-manage and private-folder checks can compare
  # strings: no empty part (//), no . and no .. anywhere.
  zm_plain_dest "$dest" ||
    zm_err "$where" "bad destination '$dest': it starts with ~/ and has no empty, . or .. parts"
  [[ $profiles =~ ^(all|(laptop|desktop|headless)(,(laptop|desktop|headless))*)$ ]] ||
    zm_err "$where" "bad profiles '$profiles': use all, or a comma-separated list of laptop, desktop, headless"
  if [[ $class == never ]]; then
    [[ $source == - && $mode == - && $method == - ]] ||
      zm_err "$where" "a never entry has '-' as source, mode and method"
    [[ $dest/ != "$ZM_FOLDER"/* ]] || zm_err "$where" "$dest is in $ZM_FOLDER, which apply swaps whole; only 'own' files go there"
    ((${#ZM_ERRORS[@]} == before))
    return
  fi
  [[ $mode =~ ^0[0-7]{3}$ ]] || zm_err "$where" "bad mode '$mode': use four octal digits starting with 0, such as 0644"
  [[ $method == @(copy|render|package) ]] || zm_err "$where" "unknown method '$method': use copy, render or package"
  # A built file is not tracked by git, so nothing outside the package may be one.
  [[ $method != package || ($class == own && $source == "$ZM_PACKAGE"/?* && $source != */ && $dest != "$ZM_FOLDER"/*) ]] ||
    zm_err "$where" "a package entry is 'own', its source is one file below $ZM_PACKAGE/, and it is not in $ZM_FOLDER"
  if [[ ($source == */ && $dest != */) || ($source != */ && $dest == */) ]]; then
    zm_err "$where" "the source and destination must both end in / or neither"
  fi
  if [[ -z $source || $source == /* || $source == *//* || /$source/ == */../* || /$source/ == */./* ]]; then
    zm_err "$where" "bad source '$source': a path from the repository root"
  fi
  ((${#ZM_ERRORS[@]} == before)) || return 1

  # Submodules must be checked out at the recorded commit.
  while IFS= read -r line; do
    status=${line:0:1} sub=${line:1} sub=${sub#* } sub=${sub%% (*}
    if [[ $source == "$sub"/* || $sub/ == "$source"* ]] && [[ $status != ' ' ]]; then
      zm_err "$where" "submodule $sub is not checked out at the commit this repository records"
    fi
  done < <(git -C "$repo" submodule status 2>/dev/null)
  ((${#ZM_ERRORS[@]} == before)) || return 1

  while IFS= read -r -d '' line; do
    file=${line#*$'\t'}
    count=$((count + 1))
    case ${line%% *} in
      120000) zm_err "$where" "$file is a link; a source must be a real file"; continue ;;
      160000) zm_err "$where" "submodule $file is not checked out"; continue ;;
    esac
    # The index can't see what is on disk: every part of the path in the checkout must
    # be a real folder or file, never a link, or a link to a private file could be read.
    # A packaged file is checked against the package's own hashes instead (engine.sh).
    if [[ $method != package ]] && ! zm_real_source "$repo" "$file"; then
      zm_err "$where" "$file is $ZM_SOURCE_PROBLEM in the checkout; a source must be a real file"
      continue
    fi
    if [[ $source == */ ]]; then
      target=$dest${file#"$source"}
    elif [[ $file == "$source" ]]; then
      target=$dest
    else
      zm_err "$where" "$source is a folder; end the source and destination with /"
      break
    fi
    # The journal, the backups and the engine's records are one line per path.
    [[ $target == *[[:cntrl:]]* ]] && zm_err "$where" "$(zm_json_str "$target") has a control character in its name"
    zm_off_limits "$target" && zm_err "$where" "$target is on the never-manage list"
    zm_private_folder "$target" && zm_err "$where" "$target is in ~/.config/zanmarchy, which holds private values; nothing is installed there"
    [[ $target == "$ZM_FOLDER" || ($class != own && $target == "$ZM_FOLDER"/*) ]] &&
      zm_err "$where" "$target is in $ZM_FOLDER, which apply swaps whole; only 'own' files go there"
    [[ $class == own ]] && zm_omarchy_seeds "$target" && zm_err "$where" "$target is 'own', but Omarchy seeds it; use seed or never"
    ZM_FILES+=("${#ZM_ENTRIES[@]}|$target")
    # The line starts "mode object stage".
    sub=${line#* } ZM_BLOBS[$file]=${sub%% *}
  done < <(zm_listed "$repo" "$method" "$source")
  ((count)) || zm_err "$where" "source $source matches no file tracked by git"
  # What is read must be what git tracks.
  if ((count)) && ((${#ZM_ERRORS[@]} == before)) && ! GIT_LITERAL_PATHSPECS=1 git -C "$repo" diff --quiet -- "$source" 2>/dev/null; then
    zm_err "$where" "$source differs from what git tracks; add or undo the change first"
  fi
  if ((${#ZM_ERRORS[@]} != before)); then
    # Drop this entry's files; it is not added.
    local -a keep=()
    for line in "${ZM_FILES[@]}"; do [[ ${line%%|*} == "${#ZM_ENTRIES[@]}" ]] || keep+=("$line"); done
    ZM_FILES=("${keep[@]}")
    return 1
  fi
}

# zm_listed REPO METHOD SOURCE: the files of a source, as `git ls-files -s -z` prints them.
# A packaged one is listed whether or not it has been built.
zm_listed() {
  if [[ $2 == package ]]; then printf '100644 - 0\t%s\0' "$3"; return; fi
  GIT_LITERAL_PATHSPECS=1 git -C "$1" ls-files -s -z --recurse-submodules -- "$3" 2>/dev/null
}

# zm_real_source REPO FILE: true if every part of FILE below REPO is a real folder or
# file, not a link. Otherwise sets ZM_SOURCE_PROBLEM.
zm_real_source() {
  local path=$1 part
  local -a parts
  IFS=/ read -r -a parts <<<"$2"
  for part in "${parts[@]}"; do
    path+=/$part
    if [[ -L $path ]]; then ZM_SOURCE_PROBLEM="a link (at ${path#"$1"/})"; return 1; fi
  done
  [[ -f $path ]] || { ZM_SOURCE_PROBLEM="not a file"; return 1; }
}

# Match complete profile names from an already validated manifest row.
zm_entry_applies() {
  # Pinned skills expand into many entries. Avoid a subprocess per profile and file.
  if [[ $1 == all ]]; then [[ " ${ZM_PROFILES[*]} " == *" $2 "* ]]; return; fi
  [[ ,$1, == *",$2,"* ]]
}

# Profiles an entry applies to, one per line.
zm_entry_profiles() {
  [[ $1 == all ]] && printf '%s\n' "${ZM_PROFILES[@]}" || tr , '\n' <<<"$1"
}

# The overlap rules of docs/apply.md, for each profile in turn.
zm_check_overlaps() {
  local p i j where class dest profiles key line idx target never_dest never_where
  local -a f e nevers
  local -A said=() by_dest=()
  for p in "${ZM_PROFILES[@]}"; do
    by_dest=() nevers=()
    for i in "${!ZM_ENTRIES[@]}"; do
      IFS='|' read -r -a f <<<"${ZM_ENTRIES[i]}"
      where=${f[0]} class=${f[1]} dest=${f[3]} profiles=${f[6]}
      zm_entry_applies "$profiles" "$p" || continue
      [[ $class == never ]] && nevers+=("$i")
      if [[ -n ${by_dest[$dest]:-} ]]; then
        j=${by_dest[$dest]}
        IFS='|' read -r -a e <<<"${ZM_ENTRIES[j]}"
        # A profile entry beats an `all` entry, but only between own and seed.
        if [[ $class != never && ${e[1]} != never ]] && { [[ $profiles == all ]] || [[ ${e[6]} == all ]]; } &&
          ! { [[ $profiles == all ]] && [[ ${e[6]} == all ]]; }; then
          [[ $profiles == all ]] || by_dest[$dest]=$i
        else
          key="two $dest ${e[0]} $where"
          [[ -n ${said[$key]:-} ]] || zm_err "$where" "$dest also has an entry at ${e[0]} for the same profile"
          said[$key]=1
        fi
      else
        by_dest[$dest]=$i
      fi
    done
    for line in "${ZM_FILES[@]}"; do
      idx=${line%%|*} target=${line#*|}
      IFS='|' read -r -a f <<<"${ZM_ENTRIES[idx]}"
      zm_entry_applies "${f[6]}" "$p" || continue
      for j in "${nevers[@]}"; do
        IFS='|' read -r -a e <<<"${ZM_ENTRIES[j]}"
        never_dest=${e[3]} never_where=${e[0]}
        if [[ $target == "$never_dest" || ($never_dest == */ && $target == "$never_dest"*) ]]; then
          key="never $target ${f[0]} $never_where"
          [[ -n ${said[$key]:-} ]] || zm_err "${f[0]}" "$target is 'never' at $never_where"
          said[$key]=1
        fi
      done
    done
  done
}

# --- output. Checks are "id|status|message", status ok, warn or fail.
zm_print_checks() {
  local c id status message
  for c in "$@"; do
    IFS='|' read -r id status message <<<"$c"
    printf '%-5s %-13s %s\n' "${status^^}" "$id" "$message"
  done
}

# The envelope: zm_envelope COMMAND OK DATA-JSON ERROR...  (each error "id|message").
zm_envelope() {
  local command=$1 ok=$2 data=$3 sep='' e
  shift 3
  printf '{"schema_version":%d,"command":%s,"ok":%s,"data":%s,"errors":[' \
    "$ZM_SCHEMA_VERSION" "$(zm_json_str "$command")" "$ok" "$data"
  for e in "$@"; do
    printf '%s{"id":%s,"message":%s}' "$sep" "$(zm_json_str "${e%%|*}")" "$(zm_json_str "${e#*|}")"
    sep=,
  done
  printf ']}\n'
}
