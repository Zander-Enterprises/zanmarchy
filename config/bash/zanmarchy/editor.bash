# Source after Omarchy's rc. Keep its defaults when the chosen editor is absent.
_zm_editor_setup() {
  local wait
  if [[ -v SSH_CONNECTION || -v SSH_TTY || -z ${WAYLAND_DISPLAY:-}${DISPLAY:-} ]]; then
    type -P nano || return 0
    wait=nano
  else
    type -P subl || return 0
    wait='subl -w'
  fi
  export EDITOR="$wait" VISUAL="$wait" SUDO_EDITOR="$wait" || return 0

  # Interactive shortcuts should return immediately on the desktop.
  unalias n eff 2>/dev/null || :
  if [[ $wait == nano ]]; then
    function n {
      local file
      if (( ! $# )); then
        command ls -A
        IFS= read -r -p 'File to edit: ' file || return 0
        [[ -n $file ]] || return 0
        set -- "$file"
      fi
      for file do
        [[ -d $file ]] || continue
        echo "nano can't open a folder: $file" >&2
        return 1
      done
      command nano -- "$@"
    }
  else
    function n { if (( $# )); then command subl "$@"; else command subl .; fi; }
  fi
  function eff {
    local file
    file=$(ff) && [[ -n $file ]] && n "$file" "$@"
  }

  # Omarchy's layout commands type an editor into a pane through tmux or herdr.
  # Swap only that text for n, and only when one of them is the caller.
  function _zm_pane {
    local arg args=()
    for arg do
      case ${FUNCNAME[2]:-}:$arg in
        "tds:nvim ." | "hds:nvim ." | "tdl:$EDITOR ." | "hdl:$EDITOR .") arg=n ;;
      esac
      args+=("$arg")
    done
    command "${args[@]}"
  }
  if type -P tmux; then function tmux { _zm_pane tmux "$@"; }; fi
  if type -P herdr; then function herdr { _zm_pane herdr "$@"; }; fi
}
_zm_editor_setup >/dev/null 2>&1 || :
unset -f _zm_editor_setup 2>/dev/null || :
