# shellcheck shell=bash
# Sourced by bin/zanmarchy. Only `install --all` downloads; everything else only reads.
zm_models() {
  local action=${1:-} repo data
  case $action in
    status | verify) (($# == 1)) || usage_error "models $action takes no arguments" ;;
    install)
      [[ $# == 2 && $2 == --all ||
        $# == 3 && ( $2 == --all && $3 == --dry-run || $2 == --dry-run && $3 == --all ) ]] ||
        usage_error "only models install --all [--dry-run] is supported"
      ;;
    *) usage_error "expected models status, verify or install --all [--dry-run]" ;;
  esac

  if ! repo=$(zm_find_repo "$here"); then
    zm_models_fail "no checkout found"
  elif [[ $action == install && $# == 2 ]]; then
    # shellcheck source=models-install.sh
    source "$here/../lib/zanmarchy/models-install.sh" && zm_model_install "$repo"
  elif ! data=$(zm_model_inventory "$repo/models" "$action"); then
    zm_models_fail "cannot read model inventory"
  else
    local ok=true errors=()
    if ! jq -e '.action as $action | all(.models[]; if $action == "verify" then .state == "ok" else (.state == "missing" or .state == "installed") end)' <<<"$data" >/dev/null; then
      ok=false
      errors+=("models|model check failed, see individual states")
    fi
    if ((json)); then
      zm_envelope models "$ok" "$data" "${errors[@]}"
    else
      jq -r '"Estimated download and memory fit (RAM and GPU)", (.models[] | "\(.name): \(.download_gib) GiB, needs \(.memory_gib) GiB, \(.fit), \(.message // .state)"), "Total for missing models: \(.total_download_gib) GiB"' <<<"$data"
    fi
    [[ $ok == true ]]
  fi
}

zm_models_fail() {
  echo "zanmarchy: $1" >&2
  ((json)) && zm_envelope models false null "models|$1"
  return 1
}

zm_comfy_root() { echo "${COMFYUI_MODELS:-${ROOK_COMFYUI_DIR:-$HOME/Tools/ComfyUI}/models}"; }

zm_ollama_root() {
  local settings user home path item
  if [[ -n ${OLLAMA_MODELS:-} ]]; then
    echo "$OLLAMA_MODELS"
    return
  fi
  settings=$(systemctl show ollama.service -p Environment --value 2>/dev/null) || settings=
  # Parse quoted assignments as data. Never evaluate unit contents.
  path=$(jq -Rrs '[scan("\"[^\"]*\"|[^\\s\"]+") | sub("^\"";"") | sub("\"$";"")
    | select(startswith("OLLAMA_MODELS=/")) | ltrimstr("OLLAMA_MODELS=")] | last // empty' <<<"$settings")
  if [[ -n $path ]]; then
    echo "$path"
    return
  fi
  if user=$(systemctl show ollama.service -p User --value 2>/dev/null) && [[ -n $user ]] &&
    item=$(getent passwd "$user"); then
    IFS=: read -r _ _ _ _ _ home _ <<<"$item"
    if [[ $home == /* ]]; then
      echo "$home/.ollama/models"
      return
    fi
  fi
  for path in /var/lib/ollama/.ollama/models /var/lib/ollama/models /var/lib/ollama /usr/share/ollama/.ollama/models; do
    if [[ -d $path/manifests ]] || [[ -d $path && ( ! -r $path || ! -x $path ) ]]; then
      echo "$path"
      return
    fi
  done
  echo /var/lib/ollama
}

zm_model_cloud() {
  jq -e 'any(..; if type == "object" then
    any(to_entries[]; (.key | ascii_downcase | gsub("[_-]";"") | IN("remotehost","remotemodel"))
      and (.value | IN(null,false,0,"",[],{}) | not))
    elif type == "string" then test("[:-]cloud\\b";"i") else false end)' >/dev/null
}

zm_model_hash() {
  local sum
  sum=$(sha256sum <"$1") && [[ sha256:${sum%% *} == "$2" ]]
}

# Check parents too, since a failed glob cannot distinguish EACCES from ENOENT.
zm_model_blocked() {
  local dir=$1
  while [[ -n $dir && $dir != / ]]; do
    [[ -d $dir && ( ! -r $dir || ! -x $dir ) ]] && return 0
    [[ $dir == */* ]] || break
    dir=${dir%/*}
  done
  return 1
}

zm_model_state() {
  local entry=$1 pins=$2 root=$3 action=$4 source pin path name tag tree registry dir file manifest digests expected metadata
  local matches=()
  if zm_model_cloud <<<"$entry"; then echo rejected_cloud; return; fi
  source=$(jq -er '.source | select(type=="string" and length>0 and (test("[[:cntrl:]]")|not))' <<<"$entry") || return 1
  pin=$(jq -er --arg key "$source" '.[$key] | select(type=="string" and test("^(unpinned|sha256:[0-9a-f]{64})\\z"))' <<<"$pins") || return 1
  case $(jq -r .runner <<<"$entry") in
    ollama)
      [[ $source =~ ^[[:alnum:]_-][[:alnum:]_.-]*:[[:alnum:]_-][[:alnum:]_.-]*$ ]] || return 1
      name=${source,,}
      tag=${name#*:}
      name=${name%:*}
      # Ollama 0.40 and later keep the registry's bytes under manifests-v2 and leave
      # a rewritten copy under manifests for downgrades. Read manifests only when
      # manifests-v2 has no match, as older Ollama writes nothing there.
      for tree in manifests-v2 manifests; do
        if zm_model_blocked "$root/$tree"; then echo unreadable; return; fi
        for registry in "$root/$tree"/*; do
          dir=$registry/library/$name
          if zm_model_blocked "$dir"; then echo unreadable; return; fi
          for file in "$dir"/*; do
            [[ -e $file ]] || continue
            path=${file##*/}
            [[ ${path,,} == "$tag" ]] && matches+=("$file")
          done
        done
        (( ${#matches[@]} )) && break
      done
      if (( ! ${#matches[@]} )); then echo missing; return; fi
      if (( ${#matches[@]} > 1 )); then echo ambiguous; return; fi
      path=${matches[0]}
      [[ -f $path ]] || return 1
      if [[ ! -r $path ]] || zm_model_blocked "$root/blobs"; then echo unreadable; return; fi
      manifest=$(jq -ces 'select(length==1) | .[0]' "$path") || return 1
      if zm_model_cloud <<<"$manifest"; then echo rejected_cloud; return; fi
      digests=$(jq -er 'select(.layers | type=="array" and length>0)
        | [.config.digest,.layers[].digest]
        | select(all(.[]; type=="string" and test("^sha256:[0-9a-f]{64}\\z")))[]' <<<"$manifest") || return 1
      local first=true
      while read -r expected; do
        file=$root/blobs/${expected/:/-}
        [[ -f $file ]] || return 1
        if [[ ! -r $file ]]; then echo unreadable; return; fi
        if $first; then
          first=false
          metadata=$(jq -ces 'select(length==1) | .[0] | objects' "$file") || return 1
          if zm_model_cloud <<<"$metadata"; then echo rejected_cloud; return; fi
        fi
        if [[ $action == verify ]]; then zm_model_hash "$file" "$expected" || return 1; fi
      done <<<"$digests"
      ;;
    comfyui)
      [[ $source != /* && /$source/ != */../* ]] || return 1
      path=$(zm_comfy_root)/$source
      if zm_model_blocked "${path%/*}"; then echo unreadable; return; fi
      if [[ ! -f $path ]]; then echo missing; return; fi
      if [[ ! -r $path ]]; then echo unreadable; return; fi
      ;;
    *) return 1 ;;
  esac
  if [[ $action != verify ]]; then echo installed
  elif [[ $pin == unpinned ]]; then echo unpinned
  elif zm_model_hash "$path" "$pin"; then echo ok
  elif [[ -n ${manifest:-} ]]; then echo wrong_version
  else echo damaged
  fi
}

zm_model_gpus() {
  local card dev vendor bytes mib output index=0
  local nvidia=()
  for card in "${ZANMARCHY_SYSFS:-/sys}"/class/drm/card[0-9]*; do
    dev=$card/device
    [[ ${card##*/} =~ ^card[0-9]+$ && -d $dev ]] || continue
    vendor=unknown
    [[ -r $dev/vendor ]] && vendor=$(<"$dev/vendor")
    mib=null
    case $vendor in
      0x10de) nvidia+=("${card##*/}"); continue ;;
      0x8086) vendor=Intel ;;
      0x1002)
        vendor=AMD
        # Treat a boot GPU without a board identifier as a possible APU.
        if [[ -r $dev/mem_info_vram_total ]] &&
          { [[ -r $dev/boot_vga && $(<"$dev/boot_vga") == 0 ]] ||
            [[ -r $dev/board_name && -n $(<"$dev/board_name") ]]; }; then
          bytes=$(<"$dev/mem_info_vram_total")
          [[ $bytes =~ ^[1-9][0-9]{0,17}$ ]] && mib=$((bytes / 1048576))
        fi ;;
    esac
    jq -cn --arg name "${card##*/}" --arg vendor "$vendor" --argjson mib "$mib" '{ $name,$vendor,$mib,source:"drm" }'
  done
  if command -v nvidia-smi >/dev/null &&
    output=$(timeout 2 nvidia-smi --query-gpu=memory.total --format=csv,noheader,nounits 2>/dev/null); then
    while read -r mib; do
      [[ $mib =~ ^[1-9][0-9]*$ ]] || continue
      jq -cn --arg name "GPU $index" --argjson mib "$mib" '{ $name,vendor:"NVIDIA",$mib,source:"nvidia-smi" }'
      ((index+=1))
    done <<<"$output"
  fi
  # Keep DRM devices visible when the NVIDIA driver query is unavailable.
  if ((index == 0)); then
    for card in "${nvidia[@]}"; do
      jq -cn --arg name "$card" '{ $name,vendor:"NVIDIA",mib:null,source:"drm" }'
    done
  fi
  return 0
}

zm_model_inventory() {
  local folder=$1 action=$2 entries pins root entry state ram gpus rows=
  entries=$(jq -ces 'select(length==1) | .[0] | arrays | select(length>0 and all(.[]; type=="object"))[]' "$folder/manifest.json") || return 1
  pins=$(jq -ces 'select(length==1) | .[0] | objects' "$folder/lock.json") || return 1
  root=$(zm_ollama_root) || return 1
  ram=$(awk '/^MemTotal:/ {print $2; exit}' "${ZANMARCHY_MEMINFO:-/proc/meminfo}" 2>/dev/null) || ram=
  [[ $ram =~ ^[1-9][0-9]*$ ]] || ram=null
  gpus=$(zm_model_gpus | jq -cs .) || return 1
  while read -r entry; do
    state=$(zm_model_state "$entry" "$pins" "$root" "$action") || state=damaged
    rows+=$(jq -c --arg state "$state" '{name,purpose,runner,source,download_gib,memory_gib,$state}' <<<"$entry") || return 1
    rows+=$'\n'
  done <<<"$entries"
  jq -cs --arg action "$action" --argjson ram "$ram" --argjson gpus "$gpus" \
    --arg override "${ZANMARCHY_GPU_MIB-}" --arg supplied "${ZANMARCHY_GPU_MIB+yes}" '
    (if $supplied == "" then $gpus | map(select(.mib != null)) | max_by(.mib)
     elif $override | test("^[0-9]+\\z") then {mib:($override|tonumber),source:"override"}
     else null end) as $gpu |
    ($ram | if . then . / 1048576 else null end) as $ram_gib |
    ($gpu.mib | if . then . / 1024 else null end) as $gpu_gib |
    { $action, estimates:true, $ram_gib, $gpu_gib, $gpus, gpu_source:$gpu.source,
      total_download_gib:([.[] | select(.state=="missing").download_gib] | add // 0),
      models:map(.fit = (
        if $ram_gib == null or $gpu_gib == null then "unknown"
        elif .memory_gib > $ram_gib then "too_big"
        elif .memory_gib <= $gpu_gib then "fits"
        elif .runner == "ollama" then "fits_with_offload"
        else "too_big" end)
        | if .state=="unpinned" then .message="unpinned, can\u0027t verify" else . end)
    }' <<<"$rows"
}
