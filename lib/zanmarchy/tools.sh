# Per-user tools. Do not change global defaults, update a tool, or run a shell installer.
# shellcheck shell=bash

zm_tool_valid() {
  case $1 in
    mise) [[ $2 =~ ^[a-z0-9][a-z0-9_-]*@(latest|[0-9]+(\.[0-9]+)*)$ ]] ;;
    rustup) [[ $2 =~ ^rust@[0-9]+\.[0-9]+\.[0-9]+$ ]] ;;
    godot) [[ $2 =~ ^godot@[0-9]+\.[0-9]+\.[0-9]+$ ]] ;;
    cargo|npm|venv) [[ $2 =~ ^[a-z0-9][a-z0-9_-]*$ ]] ;;
  esac
}

# No manager runs during plan. Require executable files, not shims or an empty directory.
zm_executable() { [[ -f $1 && -x $1 ]]; }

zm_mise_root() { printf '%s' "${MISE_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/mise}"; }
zm_rust_root() { printf '%s' "${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$1-$(uname -m)-unknown-linux-gnu"; }

zm_tool_present() {
  local tool=${2%@*} version=${2#*@} path binary
  case $1 in
    mise)
      path=$(zm_mise_root)/installs/$tool
      if [[ $version != latest ]]; then
        zm_executable "$path/$version/bin/$tool" || zm_executable "$path/$version/$tool"
        return
      fi
      for binary in "$path"/*/bin/"$tool" "$path"/*/"$tool"; do
        zm_executable "$binary" && return 0
      done
      return 1 ;;
    rustup)
      path=$(zm_rust_root "$version")/bin
      for binary in rustc cargo rustfmt cargo-clippy; do
        zm_executable "$path/$binary" || return 1
      done ;;
    godot) zm_executable "$HOME/Tools/Godot/$version/godot" ;;
    cargo|npm) zm_executable "$HOME/.local/bin/$tool" || zm_executable "$(type -P "$tool")" ;;
    venv) zm_executable "$HOME/Tools/$tool/.venv/bin/$tool" ;;
  esac
}

# Reject a redirected or obstructed destination before launching a writer.
zm_tool_dir() {
  local path=$1
  [[ $path == "$HOME"/?* && $(realpath -m -- "$path") == "$path" ]] || return 1
  while [[ $path != "$HOME" ]]; do
    [[ ! -L $path && ( ! -e $path || -d $path ) ]] || return 1
    path=${path%/*}
  done
}

zm_tool_destination() {
  local tool=${2%@*} version=${2#*@} dir target
  case $1 in
    npm|cargo)
      dir=$HOME/.local
      zm_tool_dir "$dir/bin" || return 1
      if [[ $1 == npm ]]; then zm_tool_dir "$dir/lib/node_modules/$tool" || return 1; fi
      target=$dir/bin/$tool ;;
    venv)
      dir=$HOME/Tools/$tool/.venv
      zm_tool_dir "$dir/bin" && zm_tool_dir "$dir/lib" || return 1
      [[ ! -L $dir/pyvenv.cfg ]] || return 1
      target=$dir/bin/$tool ;;
    godot)
      dir=$HOME/Tools/Godot/$version
      zm_tool_dir "$dir" || return 1
      target=$dir/godot ;;
    mise) zm_tool_dir "$(zm_mise_root)/installs/$tool/$version/bin"; return ;;
    rustup) zm_tool_dir "$(zm_rust_root "$version")/bin"; return ;;
  esac
  [[ ! -L $target && ! -e $target ]]
}

# Use the existing official release and checksum locations from maintenance/bin/dev-tools.
# Only extract the named executable and never overwrite an existing file.
zm_install_godot() (
  set -eu
  local version=$1 dir=$HOME/Tools/Godot/$1
  local binary=Godot_v${version}-stable_linux.x86_64
  local url=https://github.com/godotengine/godot/releases/download/${version}-stable
  [[ $(uname -m) == x86_64 && $(realpath -m -- "$dir") == "$dir" ]] || exit 1
  mkdir -p -- "$dir" || exit 1
  cd -- "$dir" || exit 1
  local tmp
  tmp=$(mktemp -d .download.XXXXXXXX) || exit 1
  trap 'rm -f -- "${tmp:?}/archive" "${tmp:?}/sums" "${tmp:?}/godot"; rmdir -- "${tmp:?}"' EXIT
  curl -q --proto '=https' --proto-redir '=https' -fsSL -o "$tmp/archive" "$url/$binary.zip" || exit 1
  curl -q --proto '=https' --proto-redir '=https' -fsSL -o "$tmp/sums" "$url/SHA512-SUMS.txt" || exit 1
  local hash
  hash=$(awk -v zip="$binary.zip" '$2 == zip {print $1}' "$tmp/sums")
  [[ $hash =~ ^[[:xdigit:]]{128}$ ]] || exit 1
  printf '%s  %s\n' "$hash" "$tmp/archive" | sha512sum --status -c - || exit 1
  unzip -p "$tmp/archive" "$binary" >"$tmp/godot" && [[ -s $tmp/godot ]] &&
    chmod 0755 "$tmp/godot" && ln -T -- "$tmp/godot" godot
)

zm_install_tool() (
  local manager=$1 name=$2 venv=$HOME/Tools/$2/.venv
  cd -- "$HOME" || exit 1
  case $manager in
    mise) mise install "$name" ;;
    rustup) rustup toolchain install "${name#*@}" --profile minimal --component rustfmt,clippy --no-self-update ;;
    godot) zm_install_godot "${name#*@}" ;;
    cargo) cargo install --locked --root "$HOME/.local" "$name" ;;
    npm) npm install --global --prefix "$HOME/.local" "$name" ;;
    venv)
      [[ $(realpath -m -- "$venv") == "$venv" ]] &&
        { [[ -x $venv/bin/python && -f $venv/pyvenv.cfg ]] ||
          { [[ ! -e $venv ]] && python3 -m venv "$venv"; }; } &&
        "$venv/bin/python" -m pip --require-virtualenv install "$name" ;;
  esac
)

zm_install_tools() {
  local row manager name need
  local PATH=$PATH:$HOME/.cargo/bin
  ((EUID != 0)) || { tool_error="Run apps install as your normal user."; return 1; }
  for row in "${tools[@]}"; do
    read -r manager name <<<"$row"
    case $manager in
      godot) need=unzip ;;
      venv) need=python3 ;;
      *) need=$manager ;;
    esac
    if ! command -v "$need" >/dev/null; then
      zm_apps_say "Pending $name. Check $need, then repeat zanmarchy apps install --profile $profile."
      continue
    fi
    if ! zm_tool_destination "$manager" "$name"; then
      tool_error="Refusing a linked or obstructed install path for $name."
      return 1
    fi
    if ! zm_install_tool "$manager" "$name" >/dev/null 2>&1 || ! zm_tool_present "$manager" "$name"; then
      tool_error="Could not install $name with $manager. Check its prerequisites and retry."
      return 1
    fi
    zm_apps_say "Installed $name with $manager."
  done
}
