# Fresh Omarchy setup. Keep the same planner, backup and undo as apply.
# shellcheck shell=bash

zm_install_command() {
  local json=$1 ZM_PREVIEW=false
  local -a options=()
  shift
  while (($#)); do
    case $1 in
      --dry-run) ZM_PREVIEW=true ;;
      --profile) (($# > 1)) || { ZM_USAGE="--profile needs a value"; return 2; }
        options+=("$1" "$2"); shift ;;
      --profile=*) options+=("$1") ;;
      *) ZM_USAGE="install takes only --dry-run and --profile laptop|desktop"; return 2 ;;
    esac
    shift
  done
  if [[ $ZM_PREVIEW == true ]]; then
    zm_plan_command "$json" "${options[@]}"
  else
    zm_apply_command "$json" "${options[@]}"
  fi
}

# Run after profile selection and before opening the state directory.
zm_install_check() {
  local path link version
  local -a ZM_DOTFILES_LINKS
  version=$(omarchy-version 2>/dev/null) && [[ -n $version ]] ||
    { zm_problem "Cannot detect Omarchy. Install Omarchy first."; return; }
  [[ $ZM_PLAN_PROFILE == @(laptop|desktop) ]] ||
    { zm_problem "First install needs a laptop or desktop running Omarchy."; return; }
  zm_dotfiles_links || { zm_problem "Cannot check legacy links. Inspect them with zanmarchy doctor."; return; }
  if [[ -e $HOME/dotfiles || -L $HOME/dotfiles ]] || ((${#ZM_DOTFILES_LINKS[@]})) ||
    zm_link_in "$ZM_HYPR_DEST" >/dev/null; then
    zm_problem "This home has dotfiles or a linked Hyprland config. Keep it in place. Use zanmarchy plan to inspect migration."
    return
  fi
  # Parents come first. Existing folders keep their permissions and contents.
  for path in '~/Documents' '~/Documents/Projects' '~/Tools' '~/Games' '~/Games/Steam'; do
    if zm_off_limits "$path"; then zm_problem "$path is protected"; return; fi
    if link=$(zm_link_in "$path"); then zm_problem "$link is a link. Install won't write through it."; return; fi
    if [[ ! -e $(zm_home_path "$path") ]]; then
      ZM_INSTALL_DIRS+=("$path")
    elif [[ ! -d $(zm_home_path "$path") ]]; then
      zm_problem "$path exists and is not a directory"
      return
    fi
  done
  return 0
}

zm_install_data() {
  local path list=''
  for path in "${ZM_INSTALL_DIRS[@]}"; do list+="${list:+,}$(zm_json_str "$path")"; done
  printf '"dry_run":%s,"directories":[%s],' "$ZM_PREVIEW" "$list"
}

zm_install_text() {
  local path
  for path in "${ZM_INSTALL_DIRS[@]}"; do printf 'create     %s/\n' "$path"; done
  echo "Packages are separate. Review zanmarchy apps plan before choosing what to install."
  echo "Steam library target: ~/Games/Steam. Existing libraries and saves stay where they are."
}
