# Plan reads local inventories. Only explicit install can run per-user installers.
# Package and service changes are always owner steps.
# shellcheck shell=bash
source "$here/../lib/zanmarchy/tools.sh" || exit 1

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
  [[ $kind =~ ^(system|user)$ ]] || return 1
  case $source in
    repo|aur|excluded) ;;
    mise|rustup|godot|cargo|npm|venv) zm_tool_valid "$source" "$name" || return 1 ;;
    *) return 1 ;;
  esac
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
  else usage_error "apps $verb takes only --profile, not: $*"
  fi
  [[ $profile =~ ^(desktop|laptop|headless)$ ]] || usage_error "invalid profile: $profile"
}

# Sets manifest, ignored and present. Refuses an incomplete checkout or failed query.
zm_apps_load() {
  local repo installed name
  repo=$(zm_find_repo "$here") || { zm_apps_error "no checkout found"; return 1; }
  manifest=$repo/apps/manifest
  [[ -f $manifest && ! -L $manifest && -s $manifest && -r $manifest ]] ||
    { zm_apps_error "missing or empty apps/manifest"; return 1; }
  [[ -f $repo/apps/ignore && ! -L $repo/apps/ignore && -r $repo/apps/ignore ]] ||
    { zm_apps_error "missing or empty apps/ignore"; return 1; }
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

# Suggested home for files a person works with. Never move package or account data.
zm_apps_folder() {
  local name=$1 kind=$2
  name=${name%@*}
  case $name in
    godot) ZM_APP_FOLDER='~/Tools/Godot' ;;
    steam) ZM_APP_FOLDER='~/Games/Steam' ;;
    curseforge) ZM_APP_FOLDER='~/Games/CurseForge' ;;
    moonlight-qt) ZM_APP_FOLDER='~/Games/Moonlight' ;;
    sunshine) ZM_APP_FOLDER='~/Games/Sunshine' ;;
    claude-code) ZM_APP_FOLDER='~/Tools/Claude' ;;
    davinci-resolve) ZM_APP_FOLDER='~/Documents/DaVinci Resolve' ;;
    obs-studio) ZM_APP_FOLDER='~/Documents/OBS Studio' ;;
    sublime-text-4) ZM_APP_FOLDER='~/Documents/Sublime Text' ;;
    openai-codex-desktop) ZM_APP_FOLDER='~/Documents/Codex' ;;
    claude-desktop) ZM_APP_FOLDER='~/Documents/Claude' ;;
    *)
      name=${name%-bin}
      if [[ $kind == system ]]; then ZM_APP_FOLDER="~/Tools/${name^}"
      else ZM_APP_FOLDER="~/Documents/${name^}"; fi
      ;;
  esac
}

# Adds one row's status to rows (text) or list (JSON), and a missing name to its source.
zm_apps_add() {
  local name=$1 kind=$2 source=$3 reason=$4 status=missing
  case $source in
    excluded) status=excluded ;;
    repo|aur)
      if [[ -v present[$name] ]]; then status=present
      elif [[ $source == repo ]]; then from_repo+=("$name")
      else from_aur+=("$name"); fi
      ;;
    *)
      if zm_tool_present "$source" "$name"; then status=present
      else tools+=("$source $name"); fi
      ;;
  esac
  if (( ! json )); then
    rows+="$status $kind $name${reason:+ — $reason}"$'\n'
    return
  fi
  # Folder names use only checked package names and literal strings.
  local ZM_APP_FOLDER folder=null
  if [[ $status != excluded ]]; then
    zm_apps_folder "$name" "$kind"
    folder="\"$ZM_APP_FOLDER\""
  fi
  [[ -z $reason ]] && reason=null || reason=$(zm_json_str "$reason")
  list+="${list:+,}{\"package\":\"$name\",\"class\":\"$kind\",\"source\":\"$source\",\"status\":\"$status\",\"reason\":$reason,\"folder\":$folder}"
}

# Checks every manifest row and adds those this profile wants.
zm_apps_compare() {
  local name kind source profiles reason
  local -A seen=()
  while read -r name kind source profiles reason || [[ -n $name ]]; do
    [[ -z $name || $name == '#'* ]] && continue
    if ! zm_apps_row_ok "$name" "$kind" "$source" "$profiles" "$reason" || [[ -v seen[$name] ]]; then
      zm_apps_error "invalid or duplicate apps/manifest entry: $name"
      return 1
    fi
    seen[$name]=1
    zm_apps_wanted "$name" "$profiles" || continue
    zm_apps_add "$name" "$kind" "$source" "$reason"
  done <"$manifest"
  ((${#seen[@]})) || { zm_apps_error "empty apps/manifest"; return 1; }
}

# A headless machine must never be handed a desktop package set.
zm_apps_screen() {
  local detected
  detected=$(zm_detect_profile) || { zm_apps_error "can't tell what kind of PC this is"; return 1; }
  [[ $profile == headless || $detected != headless ]] ||
    { zm_apps_error "This PC's profile is headless, and these lists are for PCs with a screen."; return 1; }
}

# The cards omarchy-install-gaming-gpu-lib32 has a driver for.
zm_apps_known_card() {
  zm_has_card 8086 || zm_has_card 1002 || zm_pci omarchy-hw-nvidia-gsp || zm_pci omarchy-hw-nvidia-without-gsp
}

# A line the owner reads, and a command the owner runs. zm_apps_install holds the arrays.
zm_apps_say() { lines+=("$1") notes+=("$1"); }
zm_apps_run() { lines+=("  $1") commands+=("$1"); }

zm_apps_quoted() {
  local item quoted=''
  for item in "$@"; do quoted+="${quoted:+,}$(zm_json_str "$item")"; done
  printf '[%s]' "$quoted"
}

# What the owner runs to add what is missing. No command refreshes, upgrades or removes by itself,
# and the manifest rules keep a name from being read as an option or as shell.
zm_apps_install() {
  local lines=() notes=() commands=() repo=() aur=() name login=false no_card=false
  for name in "${from_repo[@]}"; do
    if [[ $name == steam ]] && ! zm_apps_known_card; then no_card=true
    else repo+=("$name"); fi
  done
  # Resolve can't be built without its zip, so it never shares a command.
  for name in "${from_aur[@]}"; do
    [[ $name == davinci-resolve ]] || aur+=("$name")
  done
  # These can change graphics, input or sign-in.
  for name in "${repo[@]}" "${from_aur[@]}"; do
    [[ $name != @(hypr*|sddm*|uwsm*|xdg-desktop-portal-hyprland|steam|sunshine|davinci-resolve) ]] || login=true
  done

  # No installer runs until the entire manifest and inventory have passed.
  local tool_error='' ok=true errors=()
  if ((${#tools[@]})) && ! zm_install_tools; then
    ok=false
    errors+=("apps|$tool_error")
    zm_apps_say "$tool_error"
  fi
  [[ " ${repo[*]} " != *" sunshine "* ]] ||
    zm_apps_say "Installing Sunshine reloads the input device rules and re-triggers your keyboard and mouse while you work. From then on, programs you run can create a virtual keyboard. Save your work first."
  [[ $login == false ]] || zm_apps_say "First: login-guard status"
  if [[ " ${repo[*]} " == *" steam "* ]]; then
    zm_apps_say "Steam needs the 32-bit driver for this PC's graphics card, so that comes first."
    zm_apps_run omarchy-install-gaming-gpu-lib32
    zm_apps_say "In Steam Storage, use ~/Games/Steam as the default game library."
  fi
  [[ $no_card == false ]] ||
    zm_apps_say "Left out: steam. No known graphics card was found; install the right 32-bit driver first."
  ((${#repo[@]})) && zm_apps_run "sudo pacman -S --needed -- ${repo[*]}"
  ((${#aur[@]})) && zm_apps_run "yay -S --aur --needed -- ${aur[*]}"
  if [[ " ${from_aur[*]} " == *" davinci-resolve "* ]]; then
    zm_apps_say "DaVinci Resolve first needs its free Linux zip in ~/Downloads, from https://www.blackmagicdesign.com/support/family/davinci-resolve-and-fusion (same version as https://aur.archlinux.org/packages/davinci-resolve)."
    zm_apps_say "It also needs the OpenCL driver for this PC's card: opencl-nvidia, intel-compute-runtime or rocm-opencl-runtime (AMD). Then:"
    # shellcheck disable=SC2016 # The owner's shell expands HOME.
    zm_apps_run 'SRCDEST="$HOME/Downloads" yay -S --aur --needed -- davinci-resolve'
  fi
  [[ $login == false ]] || zm_apps_say "Afterwards: hyprctl configerrors"

  if ((json)); then
    zm_envelope apps "$ok" "{\"profile\":\"$profile\",\"commands\":$(zm_apps_quoted "${commands[@]}"),\"notes\":$(zm_apps_quoted "${notes[@]}"),\"login_checks\":$login}" "${errors[@]}"
    [[ $ok == true ]]
    return
  fi
  echo "Profile: $profile"
  ((${#lines[@]})) || { echo "Nothing is missing."; return; }
  if ((${#tools[@]})); then echo "Development tools and remaining owner steps:"
  else echo "Nothing was installed. To add what is missing, run these yourself:"; fi
  printf '%s\n' "${lines[@]}"
  [[ $ok == true ]]
}

zm_apps() {
  local profile manifest rows='' list='' ignored=() from_repo=() from_aur=() verb=${1:-}
  local -A present=()
  local -a tools=()
  [[ $verb == @(plan|install) ]] || usage_error "expected apps plan or apps install"
  shift
  zm_apps_profile "$@" || return 1
  [[ $verb == plan ]] || zm_apps_screen || return 1
  zm_apps_load || return 1
  zm_apps_compare || return 1
  if [[ $verb == install ]]; then zm_apps_install
  elif ((json)); then zm_envelope apps true "{\"profile\":\"$profile\",\"apps\":[$list]}"
  else printf 'Profile: %s\n%s' "$profile" "$rows"
  fi
}
