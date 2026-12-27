# shellcheck shell=bash
# The queue behind `zanmarchy models install --all`: one model at a time, checked
# before it counts. Rules are in models/README.md.

# download_gib is an estimate: each download may run this far over it.
ZM_MODEL_SPARE_GIB=1
# This much stays free on a disk even if every download on it runs that far.
ZM_MODEL_RESERVE_GIB=10

# Always the local daemon, so a remote OLLAMA_HOST never receives a pull.
zm_ollama() { OLLAMA_HOST=127.0.0.1:11434 ollama "$@"; }

# curl with the queue's fixed rules; ~/.curlrc is ignored (-q must come first).
zm_model_fetch() {
  local url=$1 scheme=${1%%:*}
  shift
  # --proto binds redirects too: https never becomes http. The pin decides what counts.
  curl -q --fail --location --show-error --proto "=$scheme" \
    --connect-timeout 30 --speed-limit 1 --speed-time 60 "$@" -- "$url"
}

# What to do with one model, as "result|message"; the result is done, skip, fail or get.
zm_model_plan() {
  local runner=$1 source=$2 state=$3 fit=$4 pin=$5 url=$6 kib=$7 target
  case $state in
    ok) echo "done|already installed, checksum matches"; return ;;
    missing) ;;
    rejected_cloud) echo "fail|cloud model refused"; return ;;
    *) echo "fail|$state: left as it is, nothing is downloaded over it"; return ;;
  esac
  if [[ $fit == too_big ]]; then echo "skip|does not fit this machine"; return; fi
  if [[ $pin != sha256:* ]]; then echo "fail|no checksum is pinned, so it cannot be checked"; return; fi
  if [[ $fit == unknown ]]; then
    echo "fail|cannot tell whether it fits; set ZANMARCHY_GPU_MIB to the graphics memory in MiB"
    return
  fi
  if [[ $url != https://?* && ! $url =~ ^http://127\.0\.0\.1:[0-9]+/ ]]; then echo "fail|no https download address"; return; fi
  if ((kib == 0)); then echo "fail|no download size is listed"; return; fi
  if [[ $runner == ollama ]]; then
    zm_ollama list >/dev/null 2>&1 ||
      { echo "fail|Ollama does not answer; start it with: sudo systemctl start ollama"; return; }
    echo "get|"
    return
  fi
  if [[ ! -d $(zm_comfy_root) ]]; then echo "skip|waiting for ComfyUI: no folder $(zm_comfy_root)"; return; fi
  target=$(zm_comfy_root)/$source
  if [[ -e $target || -L $target ]]; then echo "fail|something is already at $target"; return; fi
  if [[ -L $target.part || ( -e $target.part && ! -f $target.part ) ]]; then
    echo "fail|$target.part is not a plain file"
    return
  fi
  echo "get|"
}

# Every download must fit on its disk before the first one starts. Arguments are
# pairs of folder and KiB that may still be written there. Says what is short and fails.
zm_model_space() {
  local dir line device free mount unknown=0 all=0 lowest='' lowest_mount=''
  local -A needed=() available=() mounted=()
  while (($#)); do
    dir=$1
    while [[ ! -e $dir && $dir == */?* ]]; do dir=${dir%/*}; done
    line=$(df -Pk -- "$dir" | awk 'NR == 2') || line=
    read -r device _ _ free _ mount <<<"$line"
    if [[ ! $free =~ ^[0-9]+$ || -z $mount ]]; then
      echo "cannot read the free space of $dir"
      return 1
    fi
    # Counted by device, not mount point: btrfs subvolumes share one disk.
    [[ $device == /dev/* ]] || unknown=1
    needed[$device]=$((${needed[$device]:-0} + $2))
    available[$device]=$free
    mounted[$device]=$mount
    all=$((all + $2))
    if [[ -z $lowest ]] || ((free < lowest)); then lowest=$free lowest_mount=$mount; fi
    shift 2
  done
  # A source that is no block device does not say which disk it is on: count all as one.
  if ((unknown)); then needed=([one]=$all) available=([one]=$lowest) mounted=([one]=$lowest_mount); fi
  for device in "${!needed[@]}"; do
    free=${available[$device]}
    all=$((needed[$device] + ZM_MODEL_RESERVE_GIB * 1048576))
    ((free >= all)) && continue
    echo "not enough free space on ${mounted[$device]}: $(((all + 1048575) / 1048576)) GiB needed, $((free / 1048576)) GiB free"
    return 1
  done
}

# A pull would replace a tag the daemon already has, so ask it just before.
zm_model_ollama_lacks() {
  local listing
  if ! listing=$(zm_ollama list 2>/dev/null) || [[ $listing != NAME* ]]; then
    echo "cannot tell whether Ollama already has this tag; nothing was pulled"
    return 1
  fi
  awk -v tag="${1,,}" 'NR > 1 && tolower($1) == tag { exit 1 }' <<<"$listing" && return 0
  echo "Ollama already has this tag; left as it is, nothing was pulled"
  return 1
}

# Pull one tag. The registry is asked first, so a moved tag is never pulled.
zm_model_get_ollama() {
  local source=$1 pin=$2 url=$3 pins=$4 root=$5 sum entry state
  if ! sum=$(zm_model_fetch "$url" --silent --max-filesize 1048576 | sha256sum); then
    echo "cannot read the registry's manifest; nothing was pulled"
    return 1
  fi
  if [[ sha256:${sum%% *} != "$pin" ]]; then
    echo "the registry's manifest no longer matches the pinned checksum; nothing was pulled"
    return 1
  fi
  zm_model_ollama_lacks "$source" || return 1
  if ! zm_ollama pull -- "$source" >&2; then
    echo "ollama pull failed; run the same command to go on"
    return 1
  fi
  entry=$(jq -cn --arg source "$source" '{runner:"ollama",$source}')
  state=$(zm_model_state "$entry" "$pins" "$root" verify) || state=damaged
  [[ $state == ok ]] && return 0
  echo "pulled, but the check in $root says $state: not counted as installed (nothing was removed;" \
    "to discard it: ollama rm $source)"
  return 1
}

# Download one ComfyUI file to <name>.part, and give it its name only once it checks out.
zm_model_get_comfy() {
  local source=$1 pin=$2 url=$3 cap=$4 target part have=0 rc=0
  local options=(--progress-bar --continue-at -)
  target=$(zm_comfy_root)/$source
  part=$target.part
  if ! mkdir -p -- "${target%/*}"; then echo "cannot create ${target%/*}"; return 1; fi
  # A run stopped between the last byte and the rename needs no second download.
  if [[ ! -f $part ]] || ! zm_model_hash "$part" "$pin"; then
    [[ -f $part ]] && have=$(stat -c %s -- "$part")
    # --max-filesize counts one request, so allow only what the part lacks; 0 would mean no limit.
    if ((have >= cap)); then echo "refused: $part is larger than allowed; delete it to start over"; return 1; fi
    zm_model_fetch "$url" "${options[@]}" --max-filesize $((cap - have)) -o "$part" || rc=$?
    # 33: this source can't resume, so start the file again.
    if ((rc == 33)); then
      rc=0
      : >"$part"
      zm_model_fetch "$url" "${options[@]}" --max-filesize "$cap" -o "$part" || rc=$?
    fi
  fi
  if ((rc == 63)); then echo "refused: the file is far larger than the listed size"; return 1; fi
  if ((rc)); then
    echo "the download stopped (curl exit $rc); run the same command to go on, or delete $part to start over"
    return 1
  fi
  if ! zm_model_hash "$part" "$pin"; then
    rm -f -- "$part"
    echo "wrong checksum: the download was deleted and nothing installed"
    return 1
  fi
  mv -n -T -- "$part" "$target"
  [[ ! -e $part ]] && return 0
  echo "could not be put at $target; nothing there was overwritten, and $part is kept"
  return 1
}

zm_model_get() {
  local runner=$1 source=$2 pin=$3 url=$4 kib=$5
  if [[ $runner == ollama ]]; then
    zm_model_get_ollama "$source" "$pin" "$url" "$pins" "$root"
  else
    zm_model_get_comfy "$source" "$pin" "$url" $(((kib + ZM_MODEL_SPARE_GIB * 1048576) * 1024))
  fi
}

zm_model_install() {
  local repo=$1 state=${XDG_STATE_HOME:-$HOME/.local/state}/zanmarchy
  local lock data pins root rows source runner model_state fit pin url kib name plan note i
  local sources=() runners=() pinned=() urls=() sizes=() names=() results=() notes=() space=()

  # One run at a time. The lock goes when this process and its downloads end.
  if ! mkdir -p -- "$state" || ! exec {lock}>>"$state/models.lock"; then
    zm_models_fail "cannot open the lock in $state"
    return
  fi
  if ! flock -n "$lock"; then zm_models_fail "another models install is running; nothing was started"; return; fi

  if ! data=$(zm_model_inventory "$repo/models" verify) || ! pins=$(<"$repo/models/lock.json") ||
    ! root=$(zm_ollama_root) ||
    ! rows=$(jq -r --argjson pins "$pins" --slurpfile manifest "$repo/models/manifest.json" '
      .models[] | .source as $source |
      [ $source, .runner, .state, .fit, ($pins[$source] // "-"),
        (first($manifest[0][] | select(.source == $source) | .url) // "-"),
        (.download_gib | if type == "number" and . > 0 then . * 1048576 | floor else 0 end),
        .name ] | @tsv' <<<"$data"); then
    zm_models_fail "cannot read model inventory"
    return
  fi

  # Decide everything before the first byte.
  while IFS=$'\t' read -r source runner model_state fit pin url kib name; do
    plan=$(zm_model_plan "$runner" "$source" "$model_state" "$fit" "$pin" "$url" "$kib")
    sources+=("$source") runners+=("$runner") pinned+=("$pin") urls+=("$url") sizes+=("$kib") names+=("$name")
    results+=("${plan%%|*}") notes+=("${plan#*|}")
  done <<<"$rows"

  local total=0 partial folder left
  for i in "${!sources[@]}"; do
    [[ ${results[i]} == get ]] || continue
    folder=$root partial=0
    if [[ ${runners[i]} == comfyui ]]; then
      folder=$(zm_comfy_root)/${sources[i]}
      [[ -f $folder.part ]] && partial=$(($(stat -c %s -- "$folder.part") / 1024))
      # The file's own folder: a subfolder may link to another disk.
      folder=${folder%/*}
    fi
    total=$((total + sizes[i]))
    left=$((sizes[i] + ZM_MODEL_SPARE_GIB * 1048576 - partial))
    space+=("$folder" $((left > 0 ? left : 0)))
  done
  local total_gib=$(((total + 1048575) / 1048576))
  echo "To download: about $total_gib GiB" >&2
  if ! note=$(zm_model_space "${space[@]}"); then
    zm_models_fail "$note; nothing was downloaded"
    return
  fi

  # One after another, in the manifest's order. A failure does not stop the rest.
  for i in "${!sources[@]}"; do
    [[ ${results[i]} == get ]] || continue
    echo "Downloading ${names[i]}" >&2
    if note=$(zm_model_get "${runners[i]}" "${sources[i]}" "${pinned[i]}" "${urls[i]}" "${sizes[i]}"); then
      results[i]=installed notes[i]="installed, checksum matches"
    else
      results[i]=fail notes[i]=$note
    fi
  done

  zm_model_report "$total_gib"
}

# Say what happened to each model, and what is still missing. Reads the caller's arrays.
zm_model_report() {
  local i missing=() errors=() list=
  for i in "${!sources[@]}"; do
    list+=$(jq -cn --arg name "${names[i]}" --arg source "${sources[i]}" --arg result "${results[i]}" \
      --arg message "${notes[i]}" '{$name,$source,$result,$message}')$'\n'
    [[ ${results[i]} == fail ]] || continue
    missing+=("${names[i]}")
    errors+=("models|${names[i]}: ${notes[i]}")
  done
  if ((json)); then
    zm_envelope models "$( ((${#errors[@]})) && echo false || echo true)" \
      "$(jq -cs --argjson total "$1" '{action:"install",total_download_gib:$total,models:.}' <<<"$list")" "${errors[@]}"
  else
    for i in "${!sources[@]}"; do echo "${names[i]}: ${notes[i]}"; done
    ((${#missing[@]})) && { local IFS=,; echo "Not installed: ${missing[*]}"; }
  fi
  ((${#errors[@]} == 0))
}
