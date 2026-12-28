# shellcheck shell=bash disable=SC2016,SC2088,SC2154
# Does `zanmarchy verify` notice that Omarchy's layout commands changed? Sourced by
# tests/apply, inside its wall, on a fake HOME and a stand-in Omarchy.
pidns_require || exit 1

h=$fake/home
omarchy=$work/omarchy
fns=$omarchy/default/bash/fns
editor=$h/.config/bash/zanmarchy/editor.bash

# The lines of Omarchy's functions that editor.bash depends on.
new_omarchy() {
  rm -rf "${omarchy:?}"; mkdir -p "$fns"
  cat >"$fns/tmux" <<'FNS'
tdl() {
  tmux send-keys -t "$editor_pane" "$EDITOR ." C-m
}

tds() {
  tmux send-keys -t "$editor_pane" -l "nvim ."
}
FNS
  cat >"$fns/herdr" <<'FNS'
hdl() {
  herdr pane run "$editor_pane" "$EDITOR ." >/dev/null
}

hds() {
  herdr pane run "$editor_pane" "nvim ." >/dev/null
}
FNS
}

# tmux and herdr are installed, and say so if anything starts them.
for tool in tmux herdr; do
  printf '#!/bin/bash\necho %s >>"$TMPDIR/started"\n' "$tool" >"$work/bin/$tool"; chmod +x "$work/bin/$tool"
done
mkrepo
cp "$REPO/config/bash/zanmarchy/editor.bash" "$work/repo/files/editor.bash"
git -C "$work/repo" add -A
manifest base "own | files/editor.bash | ~/.config/bash/zanmarchy/editor.bash | 0644 | copy | all"
layouts() { zm ZANMARCHY_REPO="$work/repo" OMARCHY_PATH="$omarchy" "$@"; }
applied_home() {
  rm -rf "${h:?}"; mkdir -p "$h"
  layouts apply --profile laptop
}
# The layout lines of the last verify, up to the colon.
named() { grep -E '^(drifted|missing|unreadable|not checked) +[th]d[sl]:' <<<"$out" | sed 's/:.*//' | xargs; }

applied_home; new_omarchy
check "layouts: the apply works" 0 "$rc"
before=$(snapshot)
layouts verify
check "layouts: Omarchy's text is there: nothing to report" "0 " "$rc $(named)"
layouts verify --json
check "layouts: --json names each command" "0 tds matches hds matches tdl matches hdl matches" \
  "$rc $(json '" ".join(f["command"] + " " + f["status"] for f in d["data"]["layouts"])')"
check "layouts: verify writes nothing" "$before" "$(snapshot)"

sed -i 's/-l "nvim \."/-l "hx ."/' "$fns/tmux"
# A later function that types it is not tds.
printf 'other() {\n  tmux send-keys "nvim ."\n}\n' >>"$fns/tmux"
layouts verify
check "layouts: a changed tds is a difference" "1 drifted tds" "$rc $(named)"
has "layouts: ... and says what Omarchy no longer types" 'no longer types "nvim ."' "$out"
layouts verify --json
check "layouts: ... also in JSON" "1 False drifted drifted" \
  "$rc $(json 'd["ok"], d["data"]["layouts"][0]["status"], d["errors"][0]["id"]' | tr -d "(),'")"

new_omarchy; sed -i 's/"\$EDITOR \."/"$EDITOR"/' "$fns/herdr"
layouts verify
check "layouts: a changed hdl is a difference" "1 drifted hdl" "$rc $(named)"

new_omarchy
sed -i 's/^  tmux send-keys -t "\$editor_pane" -l "nvim \."$/  # tmux send-keys -l "nvim ."\n  send_editor "nvim ."/' "$fns/tmux"
layouts verify
check "layouts: the text in a comment or a helper's call does not count" "1 drifted tds" "$rc $(named)"

new_omarchy; printf 'tds() {\n  tmux send-keys "hx ."\n}\n' >"$fns/zz"
layouts verify
check "layouts: the last definition counts" "1 drifted tds" "$rc $(named)"

new_omarchy; sed -i 's/^tds() {/tds_new() {/' "$fns/tmux"
layouts verify
check "layouts: a function that is gone" "1 missing tds" "$rc $(named)"

new_omarchy; chmod 000 "$fns/herdr"
layouts verify
check "layouts: an unreadable file is never fine" "1 unreadable tds unreadable hds unreadable tdl unreadable hdl" "$rc $(named)"

rm -rf "${omarchy:?}"
layouts verify
check "layouts: no Omarchy functions at all is never fine" "1 missing tds missing hds missing tdl missing hdl" "$rc $(named)"

# Without tmux and herdr on PATH.
new_omarchy
mkdir "$work/notools" && ln -s /usr/bin/* "$work/notools/" && rm -f "$work/notools/tmux" "$work/notools/herdr"
layouts PATH="$work/notools" verify
check "layouts: without its tool a command is not checked, and named" \
  "0 not checked tds not checked hds not checked tdl not checked hdl" \
  "$rc $(sed -n 's/^not checked  *\([a-z]*\):.*/not checked \1/p' <<<"$out" | xargs)"
layouts PATH="$work/notools" verify --json
check "layouts: ... also in JSON" "0 {'not-checked'}" "$rc $(json '{f["status"] for f in d["data"]["layouts"]}')"

# The list is editor.bash's own.
sed -i 's/"tds:nvim \."/"tds:hx ."/' "$editor"; sed -i 's/-l "nvim \."/-l "hx ."/' "$fns/tmux"
layouts verify
check "layouts: the text looked for is the installed editor.bash's" " changed" \
  "$(named) $(grep -o '^changed' <<<"$out")"

new_omarchy
printf '# mine\n' >"$editor"
layouts verify
check "layouts: an editor.bash without the list: not checked" "1 1" \
  "$rc $(grep -c "^not checked  Omarchy's layout commands" <<<"$out")"
layouts verify --json
check "layouts: ... null in JSON, not an empty list" "None" "$(json 'd["data"]["layouts"]')"
rm "$editor"; mkfifo "$editor"
zm_line ZANMARCHY_REPO="$work/repo" OMARCHY_PATH="$omarchy" verify
out=$(timeout 30 "${line[@]}" 2>&1); rc=$?
check "layouts: a pipe in editor.bash's place does not hang verify" "1 1" "$rc $(grep -c '^not checked' <<<"$out")"
check "layouts: verify never started tmux or herdr" no "$([[ -e $fake/tmp/started ]] && echo yes || echo no)"

# Without OMARCHY_PATH it is the installed Omarchy, here covered by the stand-in.
applied_home
if [[ -d /usr/share/omarchy ]]; then
  sed -i 's/-l "nvim \."/-l "hx ."/' "$fns/tmux"
  sandbox+=(--ro-bind "$omarchy" /usr/share/omarchy)
  zm ZANMARCHY_REPO="$work/repo" verify
  check "layouts: the default is /usr/share/omarchy" "1 drifted tds" "$rc $(named)"
  make_sandbox
else
  echo "skip  layouts: the default folder: this PC has no /usr/share/omarchy to cover"
fi

# A PC where apply never wrote editor.bash has nothing to check.
manifest base "own | files/a | ~/.config/a | 0644 | copy | all"
applied_home
layouts verify --json
check "layouts: without editor.bash there is nothing to check" "0 []" "$rc $(json 'd["data"]["layouts"]')"

rm -f "$work/bin/tmux" "$work/bin/herdr"
rm -rf "${h:?}" "${omarchy:?}" "${work:?}/notools"
mkdir "$h"
