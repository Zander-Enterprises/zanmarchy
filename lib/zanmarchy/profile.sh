# shellcheck shell=bash
zm_probe() {
  type -P "$1" >/dev/null && "$@" >/dev/null 2>&1
}

# One of Omarchy's checks on this PC's PCI devices.
zm_pci() {
  OMARCHY_PCI_DEVICES_PATH="${ZANMARCHY_SYSFS:-/sys}/bus/pci/devices" zm_probe "$@"
}

# Whether a graphics card of this PCI vendor is in the PC.
zm_has_card() { zm_pci omarchy-hw-pci --class 03 "$1:*"; }

# Prints the Ollama add-on for this PC's card, or nothing. With two cards NVIDIA
# goes first, then AMD. CUDA 13 needs a card with GSP firmware (Turing or newer).
zm_ollama_addon() {
  if zm_pci omarchy-hw-nvidia-gsp; then echo ollama-cuda
  elif zm_has_card 10de; then echo ollama-vulkan
  elif zm_pci omarchy-hw-amd-gfx6-8; then echo ollama-vulkan # Too old for ROCm.
  elif zm_has_card 1002; then echo ollama-rocm
  elif zm_has_card 8086; then echo ollama-vulkan
  fi
}

# Whether a package suits this PC's card: of Ollama's add-ons only one does.
zm_fits_card() {
  [[ $1 != ollama-@(cuda|rocm|vulkan) || $1 == "$(zm_ollama_addon)" ]]
}

# zm_resolve_profile [touchpad]: sets ZM_PROFILE and ZM_REASONS. Only `touchpad` looks for one:
# Omarchy's tool asks Hyprland, which can hang, and the answer never decides the profile.
zm_resolve_profile() {
  local sys=${ZANMARCHY_SYSFS:-/sys} share=${ZANMARCHY_SESSION_DIR:-/usr/share}
  local battery=no touchpad=no display=no connector=no gpu='' path name vendor
  local override=$HOME/.config/zanmarchy/profile lines=()
  ZM_PROFILE='' ZM_REASONS=()

  if OMARCHY_POWER_SUPPLY_PATH="$sys/class/power_supply" zm_probe omarchy-battery-present; then
    battery=yes
  else
    for path in "$sys"/class/power_supply/*; do
      [[ -r $path/type && $(<"$path/type") == Battery ]] || continue
      [[ -r $path/scope && $(<"$path/scope") == Device ]] && continue
      [[ -r $path/present && $(<"$path/present") == 0 ]] && continue
      battery=yes
      break
    done
  fi

  if [[ ${1:-} != touchpad ]]; then
    touchpad='not checked'
  elif OMARCHY_INPUT_CLASS_PATH="$sys/class/input" zm_probe omarchy-hw-touchpad; then
    touchpad=yes
  else
    for path in "$sys"/class/input/{input*/name,event*/device/name}; do
      [[ -r $path ]] || continue
      name=$(<"$path")
      if [[ ${name,,} =~ (touchpad|trackpad) ]]; then touchpad=yes; break; fi
    done
  fi

  zm_pci omarchy-hw-nvidia && gpu=NVIDIA
  for path in "$sys"/class/drm/card[0-9]*; do
    [[ -d $path ]] || continue
    if [[ ${path##*/} =~ ^card[0-9]+- ]]; then
      connector=yes
      continue
    fi
    [[ ${path##*/} =~ ^card[0-9]+$ ]] || continue
    vendor=unknown
    if [[ -r $path/device/vendor ]]; then
      case $(<"$path/device/vendor") in
        0x10de) vendor=NVIDIA ;;
        0x1002) vendor=AMD ;;
        0x8086) vendor=Intel ;;
      esac
    fi
    [[ ,$gpu, == *",$vendor,"* ]] || gpu+=${gpu:+,}$vendor
  done
  for path in "$share"/{wayland-sessions,xsessions}/*.desktop; do
    if [[ -f $path ]]; then display='installed graphical session'; break; fi
  done

  if [[ $display == no ]]; then ZM_PROFILE=headless
  elif [[ $battery == yes ]]; then ZM_PROFILE=laptop
  else ZM_PROFILE=desktop
  fi
  ZM_REASONS=("display: $display" "DRM connector: $connector" "battery: $battery" "touchpad: $touchpad" "GPU: ${gpu:-none detected}")
  if [[ -e $override || -L $override ]]; then
    [[ ! -L $override && -f $override && -r $override ]] && mapfile -t lines <"$override" || return 1
    ((${#lines[@]} == 1)) && [[ ${lines[0]} =~ ^(desktop|laptop|headless)$ ]] || return 1
    ZM_REASONS+=("machine override replaces detected $ZM_PROFILE with ${lines[0]}")
    ZM_PROFILE=${lines[0]}
  fi
}

ZM_PROFILE_ERROR='Expected one profile name in a readable regular file at ~/.config/zanmarchy/profile (no symlinks)'

zm_detect_profile() {
  if ! zm_resolve_profile; then
    echo "zanmarchy: $ZM_PROFILE_ERROR" >&2
    return 1
  fi
  printf '%s\n' "$ZM_PROFILE"
}

zm_profile() {
  local reason list='' message=$ZM_PROFILE_ERROR
  if ! zm_resolve_profile touchpad; then
    if (($1)); then zm_envelope profile false null "profile|$message"
    else echo "zanmarchy: $message" >&2
    fi
    return 1
  fi
  if (($1)); then
    for reason in "${ZM_REASONS[@]}"; do
      list+="${list:+,}$(zm_json_str "$reason")"
    done
    zm_envelope profile true "{\"profile\":\"$ZM_PROFILE\",\"reasons\":[$list]}"
  else
    printf 'Profile: %s\n' "$ZM_PROFILE"
    printf '  %s\n' "${ZM_REASONS[@]}"
  fi
}
