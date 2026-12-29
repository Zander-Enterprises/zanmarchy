# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# `zanmarchy apply` and its undo on ~/.config/hypr/zanmarchy, and the Lua syntax check.
# Sourced by tests/apply after tests/apply-cuts.sh, whose helpers it uses.
pidns_require || exit 1

# --- the folder that hyprland.lua loads is one whole set, whatever happens in between
# Set 1 is init.lua and a.lua. Set 2 has the same init.lua, another a.lua, and b.lua.
lua_entry() { echo "own | files/$1.lua | ~/.config/hypr/zanmarchy/$1.lua | 0644 | ${2:-copy} | all"; }
lua_set() {
  printf -- '-- init\n' >"$work/repo/files/init.lua"
  printf -- '-- a %s\n' "$1" >"$work/repo/files/a.lua"; printf -- '-- b\n' >"$work/repo/files/b.lua"
  git -C "$work/repo" add -A
  manifest base "$(lua_entry init)" "$(lua_entry a)" "$([[ $1 == 1 ]] || lua_entry b)"
}
clear_home; mkdir -p "$h/.config/hypr"
printf '%s\nrequire("hypr.monitors")\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
lua_set 1
ap apply --profile laptop
check "set 1 is loaded" "0 in -- init -- a 1" "$rc $(line_is) $(cat "$zl"/{init,a}.lua | xargs -d '\n')"
save_home one
lua_set 2
ap apply --profile laptop
check "set 2 is loaded" "0 in -- init -- a 2 -- b" "$rc $(line_is) $(cat "$zl"/{init,a,b}.lua | xargs -d '\n')"
save_home two
hash_one=$(folder "$work/saved/one") hash_two=$(folder)
touch "$zl/a.lua"
check "the hash is of names, contents and modes, not of file times" "$hash_two" "$(folder)"
undo "$(newest)"
check "undo puts all of set 1 back" "0 in $hash_one" "$rc $(line_is) $(folder)"
reset_home two
lua_set 1
ap apply --profile laptop
check "a file that a later set drops is gone" "0 in $hash_one" "$rc $(line_is) $(folder)"
lua_set 2

# untouched NAME: the last command left the whole HOME, compared with $before, as it was.
untouched() { check "$1" same "$([[ $(tree "$h") == "$before" ]] && echo same || echo changed)"; }
# The line that says that the folder was not updated, which comes last but for the command to
# start over, and that command, if it is there once, on a line of its own.
not_updated() { tail -n2 <<<"$out" | grep '^~/.config/hypr/zanmarchy was NOT updated'; }
start_command() {
  [[ $(grep -c 'mv -T ~' <<<"$out") == 1 ]] && sed -n 's/^  \(mv -T ~\)/\1/p' <<<"$out"
}
# Runs it.
start_over() {
  local command
  command=$(start_command)
  sandboxed env -i HOME="$h" PATH="$work/bin:/usr/bin" ZANMARCHY_REPO="$work/repo" ZANMARCHY_SYSFS="$work/sys" \
    ZANMARCHY_SESSION_DIR="$work/sessions" bash -c "${command:-false}" >"$work/out" 2>"$work/err"
  rc=$? out=$(<"$work/out") err=$(<"$work/err")
}
# One change by the owner, then an undo, and then an apply. Neither touches the folder.
for change in edited deleted added; do
  change_folder() {
    case $change in
      edited) printf -- '-- mine\n' >>"$zl/a.lua" ;;
      deleted) rm "$zl/a.lua" ;;
      added) printf -- '-- mine\n' >"$zl/a2.lua" ;;
    esac
    before=$(tree "$h")
  }
  reset_home two; change_folder
  undo "$(newest)"
  check "undo, a file $change since: says the whole folder stays" "1 1" "$rc $(grep -c '^kept  ~/.config/hypr/zanmarchy: .* so the whole folder stays' <<<"$out")"
  untouched "... and it does"
  reset_home one; mkdir "$h/.config/zanmarchy-hypr-old"; change_folder
  ap apply --profile laptop
  untouched "apply, a file $change since: the folder and the line are left alone"
  if [[ $change == deleted ]]; then
    check "... it stops, and names the file" "1 1" "$rc $(grep -c 'zanmarchy apply: ~/.config/hypr/zanmarchy/a.lua: missing, and hyprland.lua loads' <<<"$out")"
  else
    check "... the list only points to the end" 1 "$(grep -cxF 'left alone; see below: ~/.config/hypr/zanmarchy  (the whole folder)' <<<"$out")"
    has "... which says so, and names the file" \
      "~/.config/hypr/zanmarchy was NOT updated: not as apply wrote it: a$([[ $change == added ]] && echo 2).lua ($change)." "$(not_updated)"
    has "... it says where such changes go" "Your own settings belong in ~/.config/zanmarchy/hypr.lua" "$out"
    check "... which is not called nothing to do" "0 0" "$rc $(grep -c 'Nothing to do' <<<"$out")"
  fi
  has "... it says what a login may do until apply has run" "a login may show a Lua error and miss settings" "$out"
  has "... the command is there once, on its own line, and keeps the profile that was given" "zanmarchy apply --profile laptop|" "$(start_command)|"
  edited=$(folder)
  start_over
  check "... the command it prints installs all of set 2" "0 in $hash_two" "$rc $(line_is) $(folder)"
  check "... and moves the edited folder to a free name, not into a folder" "$edited 0" \
    "$(zm_folder_hash "$h/.config/zanmarchy-hypr-old-2") $(ls -A "$h/.config/zanmarchy-hypr-old" | wc -l)"
done
reset_home one; change=added; change_folder
ap apply --profile laptop --json
has "apply --json: next_steps says that the folder was not updated" "~/.config/hypr/zanmarchy was NOT updated: not as apply wrote it" "$(json 'd["data"]["next_steps"]')"
# Without --profile, a Hyprland that hangs must not make plan or apply wait.
ap ZANMARCHY_SYSFS="$work/sys" ZANMARCHY_SESSION_DIR="$work/sessions" plan
has "plan without --profile: detects one" "(detected)" "$out"
check "... and asks Hyprland nothing" "" "$(grep -e hyprctl -e touchpad "$fake/tmp/calls" 2>/dev/null)"
ap ZANMARCHY_SYSFS="$work/sys" ZANMARCHY_SESSION_DIR="$work/sessions" apply
check "apply without --profile: asks Hyprland nothing" "" "$(grep -e hyprctl -e touchpad "$fake/tmp/calls" 2>/dev/null)"
has "with a detected profile, the command to start over names none" "zanmarchy apply|" "$(start_command)|"

# Only a file's mode changed.
reset_home one
chmod 0600 "$zl/a.lua"
before=$(tree "$h")
ap apply --profile laptop
has "apply, only a file's mode changed since: that is an edit" "NOT updated: not as apply wrote it: a.lua (edited)." "$(not_updated)"
untouched "... and the folder is left alone"
reset_home two
chmod 0600 "$zl/a.lua"
before=$(tree "$h")
undo "$(newest)"
check "undo, only a file's mode changed since: the whole folder stays" "1 1" "$rc $(grep -c '^kept  ~/.config/hypr/zanmarchy: .* so the whole folder stays' <<<"$out")"
untouched "... and it does"

# The journal is of set 2, and the folder is all of set 1, which has no b.lua.
reset_home two
rm -r "${zl:?}"; cp -a "$work/saved/one/.config/hypr/zanmarchy" "$zl"
before=$(tree "$h")
ap apply --profile laptop
check "a whole set of an earlier run: apply doesn't stop over a file only the later one has" "0 1" \
  "$rc $(not_updated | grep -c 'NOT updated: not as apply wrote it: a.lua (edited), b.lua (missing)')"
untouched "... and leaves it alone"

# An mv without --exchange.
mkdir "$work/plain"
printf '#!/bin/bash\n[[ ${1:-} != --help ]] || { echo "Usage: mv"; exit 0; }\nexec /usr/bin/mv "$@"\n' >"$work/plain/mv"
chmod +x "$work/plain/mv"
reset_home one
before=$(tree "$h")
ap PATH="$work/plain:$work/bin:/usr/bin" apply --profile laptop
check "an mv that can't swap two folders: apply refuses and says why" "1 1" "$rc $(grep -c 'this mv has no --exchange' <<<"$out")"
untouched "... and changes nothing"

# Set 1 is closer to what is there, but set 2 is what apply wrote last.
reset_home two
printf -- '-- mine\n' >>"$zl/a.lua"; rm "$zl/b.lua"
before=$(tree "$h")
ap apply --profile laptop
check "one file edited and one deleted: apply stops, and names the deleted one" "1 1" "$rc $(grep -c '^zanmarchy apply: ~/.config/hypr/zanmarchy/b.lua: missing' <<<"$out")"
has "... it says when it needn't be put back" "a file that a newer version dropped needn't be" "$out"
untouched "... and changes nothing"

# The folder is behind a linked ~/.config/hypr, which stays a link until the laptop pilot. So apply can't be
# told to start over with it, and there is something to do when init.lua is the missing one.
reset_home two
mkdir "$h/dotfiles"; mv "$h/.config/hypr" "$h/dotfiles/hypr"; ln -s "$h/dotfiles/hypr" "$h/.config/hypr"
replace_hypr=''
rm "$zl/b.lua"
before=$(tree "$h")
ap apply --profile laptop
check "a deleted file behind a linked ~/.config/hypr: apply stops, and doesn't say to start over" "1 1 0" \
  "$rc $(grep -c '^zanmarchy apply: ~/.config/hypr/zanmarchy/b.lua: missing' <<<"$out") $(grep -ci 'start over\|first' <<<"$out")"
untouched "... and changes nothing"
rm "$zl/init.lua"
before=$(tree "$h")
ap apply --profile laptop
check "... without init.lua it says what to do, not that there is nothing to do" "1 1 0" \
  "$rc $(grep -c 'It stays in place pending the laptop pilot. Take out the line that names hypr.zanmarchy yourself' <<<"$out") $(grep -c 'nothing for you to do' <<<"$out")"
untouched "... and changes nothing"
replace_hypr=1

# The deleted file's source can't be used either.
reset_home one
rm "$zl/a.lua"
before=$(tree "$h")
printf -- '-- @@nobody@@\n' >"$work/repo/files/a.lua"; git -C "$work/repo" add -A
manifest base "$(lua_entry init)" "$(lua_entry a render)"
ap apply --profile laptop
check "a deleted file whose source can't be used: apply stops, and names it" "1 1" "$rc $(grep -c '^zanmarchy apply: ~/.config/hypr/zanmarchy/a.lua: missing' <<<"$out")"
untouched "... and changes nothing"
lua_set 2

reset_home one
rm "$zl/a.lua"; printf '%s\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
before=$(tree "$h")
ap apply --profile laptop
check "a deleted file that no line loads: apply doesn't stop" 0 "$rc"
untouched "... and leaves the folder and hyprland.lua alone"

# The owner edits a file in the folder after apply decided about it.
reset_home one
ap RACE=.config/hypr/zanmarchy/a.lua PATH="$work/racing:/usr/bin" apply --profile laptop
has "an edit in the folder during apply: it stops" "Nothing was changed." "$out"
check "... and the edit is there, in set 1" "-- init -- a 1 race" "$(cat "$zl"/{init,a}.lua | xargs -d '\n')"

# A new file comes out wrong though every command says it went well. This cat, which writes
# each waiting file outside the folder, writes half; only the file's hash shows it.
mkdir "$work/half"
cat >"$work/half/cat" <<'TOOL'
#!/bin/bash
(($# == 0)) || exec /usr/bin/cat "$@"
text=$(/usr/bin/cat; echo .)
printf '%s' "${text:0:${#text}/2}"
TOOL
chmod +x "$work/half/cat"
reset_home one
printf '%s\nrequire("hypr.monitors")\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
before=$(tree "$h")
ap PATH="$work/half:$work/bin:/usr/bin" apply --profile laptop
check "a new hyprland.lua that is half written: apply stops, and says so" "1 1 1" \
  "$rc $(grep -c 'the new ~/.config/hypr/hyprland.lua is not complete' <<<"$out") $(grep -c 'Nothing was changed' <<<"$out")"
untouched "... and changes nothing"

# The owner edits it in the last moment: this mv does so right before the first swap. With
# LATE_FAIL=1 no later move of the waiting folder works. A move that matches LATE_BREAK fails.
mkdir "$work/late"
cat >"$work/late/mv" <<'TOOL'
#!/bin/bash
[[ -n ${LATE_BREAK:-} && $* == *"$LATE_BREAK"* ]] && exit 1
if [[ -n ${LATE_FILE:-} && $* == *"/.zanmarchy.zanmarchy-"* ]]; then
  if [[ -e $LATE_MARK ]]; then
    [[ $LATE_FAIL == 1 ]] && exit 1
  else
    : >"$LATE_MARK"
    echo late >>"$LATE_FILE"
  fi
fi
exec /usr/bin/mv "$@"
TOOL
printf '#!/bin/bash\n[[ -n ${LATE_RM:-} && $* == *"$LATE_RM"* ]] && exit 1\nexec /usr/bin/rm "$@"\n' >"$work/late/rm"
chmod +x "$work/late/mv" "$work/late/rm"
late=(PATH="$work/late:$work/bin:/usr/bin" LATE_FILE="$zl/a.lua" LATE_MARK="$fake/tmp/late")
reset_home one
ap "${late[@]}" LATE_FAIL=0 apply --profile laptop
check "an edit right before the swap: the folders trade back" "1 1 late" "$rc $(grep -c 'Nothing was changed' <<<"$out") $(tail -n1 "$zl/a.lua")"
check "... and nothing is left waiting" "" "$(find "$h/.config" -name '*.zanmarchy-*')"
rm "$fake/tmp/late"
reset_home one
ap "${late[@]}" LATE_FAIL=1 apply --profile laptop
waiting=$h/.config/hypr/.zanmarchy.zanmarchy-update
has "... and when they can't, the message names where the edit is" "that edit is in $waiting now" "$out"
check "... and it is there" "1 $hash_two late" "$rc $(folder) $(tail -n1 "$waiting/a.lua")"
ap apply --profile laptop
found=$(compgen -G "$zl.zanmarchy-*")
check "... the next apply gives it a name of its own, and says so" "0 late 1" "$rc $(tail -n1 "$found/a.lua") $(grep -cF "is in $found now" <<<"$out")"
rm "$fake/tmp/late"
reset_home two
sandboxed env -i HOME="$h" "${late[@]}" LATE_FAIL=1 bash "$(newest)/restore.sh" >"$work/out" 2>&1
rc=$? waiting=$h/.config/hypr/.zanmarchy.zanmarchy-restore
check "undo, the same: it names where the edit is, and it is there" "1 1 late" "$rc $(grep -cF "that edit is in $waiting now" "$work/out") $(tail -n1 "$waiting/a.lua")"
undo "$(newest)"
found=$(compgen -G "$zl.zanmarchy-*")
check "... and a second undo finishes and keeps it" "1 $hash_one late" "$rc $(folder) $(tail -n1 "$found/a.lua")"
rm "$fake/tmp/late"
for stuck in '' .zanmarchy.zanmarchy-restore; do
  reset_home two
  sandboxed env -i HOME="$h" "${late[@]}" LATE_FAIL=0 LATE_RM="$stuck" bash "$(newest)/restore.sh" >"$work/out" 2>&1
  rc=$? waiting=$(find "$h/.config" -name '*.zanmarchy-*')
  if [[ -z $stuck ]]; then
    check "undo, an edit right before the swap: the folders trade back, and nothing waits" "1 1 late " \
      "$rc $(grep -c '^kept  ~/.config/hypr/zanmarchy: it was edited during the undo' "$work/out") $(tail -n1 "$zl/a.lua") $waiting"
  else
    check "... and when the old folder it built can't be removed, it says so" "1 1 late" \
      "$rc $(grep -cF "$waiting could not be removed" "$work/out") $(tail -n1 "$zl/a.lua")"
  fi
  rm "$fake/tmp/late"
done

# A source that can't be used: the whole folder waits.
reset_home one
printf -- '-- @@nobody@@\n' >"$work/repo/files/c.lua"; git -C "$work/repo" add -A
manifest base "$(<"$work/repo/config/apply.d/base")" "$(lua_entry c render)"
before=$(tree "$h")
ap apply --profile laptop
untouched "a missing value: the whole folder waits"
has "... and it says why" "the whole folder waits. ~/.config/hypr/zanmarchy/c.lua: no value for nobody" "$out"
lua_set 2

# The same with an init.lua from a machine override, which is private and has no backup.
reset_home one
override=$h/.config/zanmarchy/override/.config/hypr/zanmarchy
mkdir -p "$override"; printf -- '-- mine 1\n' >"$override/init.lua"
lua_set 1
ap apply --profile laptop
printf -- '-- mine 2\n' >"$override/init.lua"
lua_set 2
ap apply --profile laptop
check "set 2 with init.lua from an override" "0 in -- mine 2 -- a 2 -- b" "$rc $(line_is) $(cat "$zl"/{init,a,b}.lua | xargs -d '\n')"
check "... its content is not in the backup" "absent present" \
  "$(for n in init a; do [[ -e $(newest)/files/.config/hypr/zanmarchy/$n.lua ]] && echo present || echo absent; done | xargs)"
before=$(tree "$h")
undo "$(newest)"
check "undo can't bring the private init.lua back, and says so" "1 1" "$rc $(grep -c 'init.lua in the old folder was private, .*it can.t be brought back, so the whole folder stays' <<<"$out")"
untouched "... so the present folder stays whole"

# A private file that is the same in both sets does no harm.
reset_home one
mkdir -p "$override"; printf -- '-- PRIVATE\n' >"$override/a.lua"
lua_set 1; ap apply --profile laptop
check "an override in a folder apply wrote replaces it whole" "0 -- PRIVATE" "$rc $(<"$zl/a.lua")"
private_one=$(folder)
lua_set 2; ap apply --profile laptop
undo "$(newest)"
check "undo brings the old folder back when its private file is still there" "0 $private_one" "$rc $(folder)"
check "... and no backup ever held it" "" "$(grep -rlF PRIVATE "$state")"

# init.lua itself is missing: the line comes out, so the desktop starts without the folder.
reset_home one
rm "$zl/init.lua"
rest=$(folder)
ap PATH="$work/late:$work/bin:/usr/bin" LATE_BREAK=.hyprland.lua.zanmarchy-unline apply --profile laptop
check "a run that can't take the line out doesn't say it did" "1 in 0" "$rc $(line_is) $(grep -c 'was taken out' <<<"$out")"
ap apply --profile laptop
check "without init.lua the line comes out, and the folder is left alone" "0 out $rest" "$rc $(line_is) $(folder)"
has "... it says so" "was taken out of ~/.config/hypr/hyprland.lua. The desktop now starts with Omarchy's defaults and your own files" "$out"
save_home removed
start_over
check "... and the command it prints brings all of it back" "0 in $hash_two" "$rc $(line_is) $(folder)"
reset_home removed
undo "$(newest)"
check "undo of the run that took the line out leaves it out" "1 out 1" "$rc $(line_is) $(grep -c '^kept  ~/.config/hypr/hyprland.lua: the marked line stays out' <<<"$out")"
# The same after another file was put in place first.
reset_home noinit
printf 'mine\n' >"$work/repo/files/u"; git -C "$work/repo" add -A
manifest base "$(lua_entry init)" "$(lua_entry a)" "own | files/u | ~/.config/p/u | 0644 | copy | all"
ap PATH="$work/late:$work/bin:/usr/bin" LATE_BREAK=.hyprland.lua.zanmarchy-unline apply --profile laptop
check "a run that stops partway calls its list planned" "1 mine in 1 0" \
  "$rc $(<"$h/.config/p/u") $(line_is) $(grep -c '^Planned, but the run stopped partway' <<<"$out") $(grep -c 'was taken out' <<<"$out")"
lua_set 2
reset_home one
rm -r "${zl:?}"
ap apply --profile laptop
check "with the whole folder missing it is installed again, and the line stays" "0 in $hash_two" "$rc $(line_is) $(folder)"
undo "$(newest)"
check "undo keeps a folder that hyprland.lua still loads" "1 in $hash_two" "$rc $(line_is) $(folder)"

# The owner removed the comment that marks the line, but the line still loads the folder.
reset_home one
printf '%s\n%s\n' 'require("default.hypr.omarchy")' 'require("hypr.zanmarchy.init")' >"$h/.config/hypr/hyprland.lua"
save_home unmarked
undo "$(newest)"
check "undo keeps a folder that a line without the mark loads" "1 $hash_one" "$rc $(folder)"
reset_home unmarked
ap apply --profile laptop
check "apply updates the folder, and adds no second line" "0 $hash_two 1" "$rc $(folder) $(grep -c 'hypr\.zanmarchy' "$h/.config/hypr/hyprland.lua")"
rm "$zl/init.lua"
before=$(tree "$h")
ap apply --profile laptop
check "... without init.lua it can't take that line out, so it stops" "1 1" "$rc $(grep -c "doesn't end in '-- zanmarchy:apply'" <<<"$out")"
untouched "... and changes nothing"
reset_home one
printf '%s\n-- %s\n' 'require("default.hypr.omarchy")' "$hypr_line" >"$h/.config/hypr/hyprland.lua"
undo "$(newest)"
check "undo removes a folder that only a comment names" none "$(folder)"

# The command for the security audit is printed only when the installed copy is another one.
mkdir -p "$work/repo/rook/security/"{bin,machines} "$work/repo/apps" "$work/audit/rook"
printf 'x\n' | tee "$work/repo/rook/security/bin/install-zempire" "$work/repo/rook/security/machines/_template.conf" \
  "$work/repo/apps/"{packages,aur,ignore,manifest} >/dev/null
audit_named() {
  reset_home one
  ap ZANMARCHY_ZEMPIRE_DIR="$work/audit" apply --profile laptop
  check "the security audit's command, $1" "0 $2" "$rc $(grep -c 'sudo .*install-zempire' <<<"$out")"
}
audit_named "nothing installed" 1
cp -r "$work/repo/rook/security" "$work/audit/rook/"; cp -r "$work/repo/apps" "$work/audit/"
audit_named "installed copy the same" 0
echo mine | tee "$work/audit/rook/security/machines/"{a-pc.conf,allowed_signers} >/dev/null
audit_named "the installed copy has your private files" 0
echo y >>"$work/audit/rook/security/machines/_template.conf"
audit_named "another machine template installed" 1
rm -r "${work:?}/repo/rook" "${work:?}/repo/apps"

# hyprland.lua is a link into ~/dotfiles, and the folder is real.
reset_home one
mkdir -p "$h/dotfiles"; mv "$h/.config/hypr/hyprland.lua" "$h/dotfiles/hyprland.lua"
ln -s "$h/dotfiles/hyprland.lua" "$h/.config/hypr/hyprland.lua"
linked=$(tree "$h/dotfiles")
ap apply --profile laptop
check "a linked hyprland.lua: the folder is swapped whole, and ~/dotfiles is unchanged" "0 in $hash_two same" \
  "$rc $(line_is) $(folder) $([[ $(tree "$h/dotfiles") == "$linked" ]] && echo same)"
rm "$zl/init.lua"
before=$(tree "$h")
ap apply --profile laptop
check "... without init.lua, apply stops" 1 "$rc"
untouched "... and changes nothing"
has "... and says what to do" "yourself, then run zanmarchy apply again" "$out"

# Apply to set 2, or its undo, cut at every command. Then the owner edits a file, and neither
# the undo nor the next apply changes the folder: it stays one whole set, with the edit.
lua_set 2
edit_after_cut() {
  local edited
  [[ $(folder) == @("$hash_one"|"$hash_two") ]] || wrong "the folder is neither set, before the edit"
  printf -- '-- mine\n' >>"$zl/a.lua"
  edited=$(folder)
  if [[ $1 == undo && $(newest) != *.partial ]]; then
    undo "$(newest)"
    [[ $(folder) == "$edited" ]] || wrong "the undo changed the edited folder"
  fi
  ap apply --profile laptop
  [[ $(folder) == "$edited" ]] || wrong "the next apply changed the edited folder"
  [[ -z $(compgen -G "$h/.config/hypr/*zanmarchy-*"; compgen -G "$h/.config/hypr/.*zanmarchy-*") ]] || wrong "something is left beside the folder"
}
then_edit_apply() { edit_after_cut apply; }
then_edit_undo() { edit_after_cut undo; }
cuts "set 2, cut, an edit, then apply" one apply changes cut then_edit_apply
cuts "set 2, cut, an edit, then undo and apply" one apply changes cut then_edit_undo
cuts "undo of set 2, cut, an edit, then undo and apply" two undo changes cut then_edit_undo

# Apply waits until a half-done undo is finished.
reset_home update-applied
: >"$(newest)/undoing"
ap apply --profile laptop
check "apply refuses after an undo that was cut short" "1 1" "$rc $(grep -c 'was cut short; finish it first: bash ' <<<"$out")"

# The owner's own edit of hyprland.lua survives the undo.
printf -- '-- mine\n' >>"$h/.config/hypr/hyprland.lua"
undo "$(newest)"
saved=$(compgen -G "$h/.config/hypr.zanmarchy-*")
check "undo: an edited hyprland.lua keeps the edit and the line" "0 $with_line"$'\n-- mine' "$rc $(<"$saved/hyprland.lua")"

# --- Lua syntax, checked before anything is written
lua_home() {
  clear_home; mkdir -p "$h/.config/hypr"
  printf '%s\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
  before=$(tree "$h")
}
manifest base "own | files/init.lua | ~/.config/hypr/zanmarchy/init.lua | 0644 | copy | all"
printf 'os.execute("touch %s/ran")\nlocal = 1\n' "$fake/tmp" >"$work/repo/files/init.lua"; git -C "$work/repo" add -A
# All of /usr/bin but luac.
mkdir "$work/no-luac"; ln -s /usr/bin/* "$work/no-luac/"; rm -f "$work/no-luac"/luac*
if command -v luac >/dev/null; then
  lua_home
  ap apply --profile laptop
  check "a Lua syntax error: the whole folder waits" "0 1" "$rc $(grep -c '^~/.config/hypr/zanmarchy was NOT updated: the whole folder waits. .*init.lua: Lua syntax error: .*:2:' <<<"$out")"
  check "... before any file or backup is written" "$before " "$(tree "$h") $(ls -A "$state/backups")"
  printf 'os.execute("touch %s/ran")\n' "$fake/tmp" >"$work/repo/files/init.lua"; git -C "$work/repo" add -A
  ap apply --profile laptop
  check "a good Lua file is installed, checked and never run" "0 present 0 absent" \
    "$rc $([[ -s $h/.config/hypr/zanmarchy/init.lua ]] && echo present) $(grep -c 'NOT checked' <<<"$out") $([[ -e $fake/tmp/ran ]] && echo present || echo absent)"
  # luac's message quotes the file, so for a private one it isn't shown.
  lua_home
  mkdir -p "$override"; printf 'x PRIVATEMARK\n' >"$override/init.lua"
  for flag in '' --json; do
    ap apply --profile laptop $flag
    check "a syntax error in a private Lua file, ${flag:-as text}: it is named, and shows nothing of it" "named " \
      "$(grep -q 'init.lua: Lua syntax error: its content is private, so the error is not shown' <<<"$out" && echo named) $(grep -F PRIVATEMARK <<<"$out$err")"
  done
else
  echo "skip  the Lua syntax check: this PC has no luac"
fi
lua_home
ap PATH="$work/bin:$work/no-luac" apply --profile laptop
check "without luac, apply works and says the Lua files were not checked" "0 1" \
  "$rc $(grep -c 'The Lua files were NOT checked for syntax errors' <<<"$out")"
