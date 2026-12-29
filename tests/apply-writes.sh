# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# `zanmarchy apply` and its undo script on a fake HOME: what they write, and where they refuse.
# Sourced by tests/apply, inside its wall and with its helpers. Every run goes through
# sandboxed(), where only the fake HOME can be written.
pidns_require || exit 1

# Programs apply must never call. A call leaves a line, which tests/apply checks at the end.
# omarchy-hw-touchpad is one because the real one calls hyprctl.
for tool in sudo hyprctl omarchy-hw-touchpad systemctl loginctl login-guard; do
  printf '#!/bin/bash\necho "${0##*/} $*" >>"%s/tmp/calls"\n' "$fake" >"$work/bin/$tool"
  chmod +x "$work/bin/$tool"
done

ap() { zm ZANMARCHY_REPO="$work/repo" "$@"; }
sha() { sha256sum <"$1" | cut -d' ' -f1; }
state=$h/.local/state/zanmarchy
# What a folder holds, apply's own state left out: names, types, modes, link targets, hashes.
tree() {
  (cd "$1" && find . -path ./.local/state -prune -o -printf '%p %y %m %l\n' | LC_ALL=C sort &&
    find . -path ./.local/state -prune -o -type f -exec sha256sum {} + | LC_ALL=C sort)
}
newest() { local runs=("$state"/backups/*); echo "${runs[-1]}"; }
undo() { sandboxed env -i HOME="$h" PATH="$work/bin:/usr/bin" bash "$1/restore.sh" >"$work/out" 2>&1; rc=$? out=$(<"$work/out"); }
clear_home() { rm -rf "${h:?}"; mkdir -p "$h/.config" "$h/.local"; chmod 0755 "$h" "$h/.config" "$h/.local"; }

bash_anchor='source "$OMARCHY_PATH/default/bash/rc"'
bash_line='[[ -r "$HOME/.config/bash/zanmarchy/editor.bash" ]] && source "$HOME/.config/bash/zanmarchy/editor.bash" || : # zanmarchy:editor'
hypr_line='require("hypr.zanmarchy.init") -- zanmarchy:apply'

# --- a first apply, a second one, and an update
umask 022
clear_home
mkrepo
printf 'v1\n' >"$work/repo/files/f"; printf 'run\n' >"$work/repo/files/x"
printf 'who=@@who@@\n' >"$work/repo/files/r"; printf -- '-- init 1\n' >"$work/repo/files/init.lua"
printf '# editor\n' >"$work/repo/files/editor.bash"
git -C "$work/repo" add -A
manifest base \
  "own  | files/f           | ~/.config/p/f            | 0644 | copy   | all" \
  "own  | files/x           | ~/.local/bin/x           | 0755 | copy   | all" \
  "own  | files/r           | ~/.config/p/r            | 0644 | render | all" \
  "own  | files/a           | ~/.config/p/override     | 0644 | copy   | all" \
  "own  | files/a           | ~/.config/p/same         | 0644 | copy   | all" \
  "own  | files/a           | ~/.config/p/theirs       | 0644 | copy   | all" \
  "seed | files/a           | ~/.config/p/seeded       | 0644 | copy   | all" \
  "own  | files/dir/        | ~/.config/deep/er/       | 0644 | copy   | all" \
  "own  | files/init.lua    | ~/.config/hypr/zanmarchy/init.lua       | 0644 | copy | laptop" \
  "own  | files/editor.bash | ~/.config/bash/zanmarchy/editor.bash    | 0644 | copy | all"
mkdir -p "$h/.config/p" "$h/.config/hypr" "$h/.config/zanmarchy/override/.config/p" "$h/.ssh"
# One key where they usually are, and one between files that apply writes.
printf 'SECRET-KEY\n' | tee "$h/.ssh/id_ed25519" >"$h/.config/p/id_ed25519"
printf 'who=PRIVATE-VALUE\n' >"$h/.config/zanmarchy/values"
printf 'PRIVATE-OVERRIDE\n' >"$h/.config/zanmarchy/override/.config/p/override"
printf 'a\n' >"$h/.config/p/same"; printf 'theirs\n' >"$h/.config/p/theirs"; printf 'mine\n' >"$h/.config/p/seeded"
printf 'dofile("x")\n%s\nrequire("hypr.monitors")\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
printf 'export API=1\n%s\nalias p=python\n' "$bash_anchor" >"$h/.bashrc"
chmod 0600 "$h/.bashrc"
start=$(tree "$h") bashrc=$(<"$h/.bashrc")

ap plan --profile laptop --json
planned=$(json '[(f["destination"], f["outcome"]) for f in d["data"]["files"]], d["data"]["line"]["outcome"], d["data"]["editor_line"]["outcome"]')
check "plan: ~/.bashrc's diff shows only the new line" "" "$(json 'd["data"]["editor_line"]["diff"]' | grep -F 'API=')"
ap apply --profile laptop --json
check "apply: succeeds" "0 True True" "$rc $(json 'd["ok"], d["data"]["changed"]' | tr -d "(),'")"
check "apply: decides exactly what plan showed" "$planned" \
  "$(json '[(f["destination"], f["outcome"]) for f in d["data"]["files"]], d["data"]["line"]["outcome"], d["data"]["editor_line"]["outcome"]')"
check "apply --json: shows no private value" "" "$(grep -F -e PRIVATE -e SECRET <<<"$out$err")"
check "apply: files are in place, as real files" "v1 run who=PRIVATE-VALUE PRIVATE-OVERRIDE c" \
  "$(cd "$h" && cat .config/p/f .local/bin/x .config/p/r .config/p/override .config/deep/er/sub/c | xargs)"
check "apply: modes" "644 755" "$(stat -c %a "$h/.config/p/f" "$h/.local/bin/x" | xargs)"
check "apply: another file in the way and a seeded one are kept" "theirs mine" "$(cat "$h/.config/p/theirs" "$h/.config/p/seeded" | xargs)"
check "apply: hyprland.lua has the line after Omarchy's defaults" \
  "$(printf 'dofile("x")\n%s\n%s\nrequire("hypr.monitors")' 'require("default.hypr.omarchy")' "$hypr_line")" "$(<"$h/.config/hypr/hyprland.lua")"
check "apply: .bashrc has the line after Omarchy's rc" "$(printf 'export API=1\n%s\n%s\nalias p=python' "$bash_anchor" "$bash_line")" "$(<"$h/.bashrc")"
check "apply: .bashrc keeps its mode" 600 "$(stat -c %a "$h/.bashrc")"
check "apply: leaves no waiting file" "" "$(find "$h" -name '*.zanmarchy-*')"
check "apply: the state folder and the backups are private" "700 700 700" "$(stat -c %a "$state" "$state/backups" "$(newest)" | xargs)"
check "apply: the state folder holds no private value or key" "" "$(grep -rlF -e PRIVATE -e SECRET "$state")"
check "apply: the journal is one plan reads" "# zanmarchy journal 1" "$(head -n1 "$state/journal")"
has "apply: the journal names the Omarchy version" "omarchy 9.9.9 profile laptop" "$(<"$state/journal")"
has "apply: the journal has the file's hash" "$(sha "$h/.config/p/f")  -  ~/.config/p/f" "$(<"$state/journal")"
has "apply: a rendered file is private in the journal" "$(sha "$h/.config/p/r")  private  ~/.config/p/r" "$(<"$state/journal")"
has "apply: so is an override" "$(sha "$h/.config/p/override")  private  ~/.config/p/override" "$(<"$state/journal")"
has "apply: a file that was already the same is adopted" "$(sha "$h/.config/p/same")  -  ~/.config/p/same" "$(<"$state/journal")"
check "apply: a file it left alone is not journaled" "" "$(grep -F '~/.config/p/theirs' "$state/journal")"
check "apply: the backup holds the old hyprland.lua and .bashrc" "$bashrc 3" \
  "$(cat "$(newest)/files/.bashrc") $(wc -l <"$(newest)/files/.config/hypr/hyprland.lua")"
check "apply: saves where the checkout is" "$work/repo" "$(<"$state/repo")"
first=$(newest)

before=$(snapshot)
ap apply --profile laptop --json
check "second apply: changes nothing" "0 False None" "$rc $(json 'd["data"]["changed"], d["data"]["backup"]' | tr -d "(),'")"
check "second apply: writes nothing, no journal line and no backup" "$before" "$(snapshot)"
ap apply --profile laptop
has "second apply: says so" "Nothing to do" "$out"

printf 'v2\n' >"$work/repo/files/f"; printf 'run2\n' >"$work/repo/files/x"; git -C "$work/repo" add -A
printf 'edited\n' >"$h/.local/bin/x"
ap apply --profile laptop
check "an update replaces what apply wrote, and an edit survives" "0 v2 edited" "$rc $(cat "$h/.config/p/f" "$h/.local/bin/x" | xargs)"
has "... and the edited file is named" "edited by the user since apply wrote it" "$out"
check "... and the old one is in the backup" "v1" "$(<"$(newest)/files/.config/p/f")"
second=$(newest)

# --- undo by hand
undo "$first"
check "undo: refuses the older run first" "1 1" "$rc $(grep -c 'undo the newer run first' <<<"$out")"
undo "$second"
check "undo: the update is taken back" "0 v1" "$rc $(<"$h/.config/p/f")"
printf 'my own\n' >>"$h/.config/p/f"
undo "$first"
check "undo: an edit made since is kept, and named" "1 1 my own" "$rc $(grep -c '^kept  ~/.config/p/f: edited' <<<"$out") $(tail -n1 "$h/.config/p/f")"
rm "$h/.config/p/f" "$h/.local/bin/x"; rmdir "$h/.local/bin"
check "undo: everything else is as it was before the first apply" "$start" "$(tree "$h")"
check "undo: the journal is gone with the first run" absent "$([[ -e $state/journal ]] && echo present || echo absent)"
ap apply --profile laptop --json
check "apply works again after an undo" "0 True" "$rc $(json 'd["data"]["changed"]')"

# The line can't be taken out of a hyprland.lua edited since, so the folder it loads stays.
printf -- '-- mine\n' >>"$h/.config/hypr/hyprland.lua"
undo "$(newest)"
check "undo: hyprland.lua was edited, so the folder stays too" "1 present 2" \
  "$rc $([[ -s $h/.config/hypr/zanmarchy/init.lua ]] && echo present) $(grep -c '^kept  ~/.config/hypr/' <<<"$out")"
undo "$(newest)"
put_back="bash $(newest)/restore.sh --put-back-hyprland"
check "undo again: changes nothing more, and prints the command that puts the old hyprland.lua back" "0 1 1" \
  "$rc $(grep -c 'already undone' <<<"$out") $(grep -cxF "  $put_back" <<<"$out")"

# --- the old hyprland.lua, put back by the command that undo prints
# put_back: runs that command for the newest run, with nothing but coreutils and the backup.
put_back() {
  sandboxed env -i HOME="$h" PATH=/usr/bin bash "$(newest)/restore.sh" --put-back-hyprland >"$work/out" 2>&1
  rc=$? out=$(<"$work/out")
}
hl=$h/.config/hypr/hyprland.lua
old_hl=$(sha "$(newest)/files/.config/hypr/hyprland.lua") mine=$(sha "$hl")
check "docs/apply.md has the same command" 1 "$(grep -cxF '   bash ~/.local/state/zanmarchy/backups/<run>/restore.sh --put-back-hyprland' "$REPO/docs/apply.md")"
kept=$hl.zanmarchy-$(basename "$(newest)")
printf 'other\n' >"$kept"
put_back
check "an edited hyprland.lua: the old one is back, and the edited one is kept under a free name" "0 $old_hl $mine other" \
  "$rc $(sha "$hl") $(sha "$kept-2") $(<"$kept")"
has "... which it says" "Yours is now $kept-2" "$out"
before=$(tree "$h")
put_back
check "... a second time: nothing changes" "0 same" "$rc $([[ $(tree "$h") == "$before" ]] && echo same || echo changed)"
rm "$hl"
put_back
check "... a missing one: the old one is back" "0 $before" "$rc $(tree "$h")"
printf 'mine 2\n' >"$hl"; printf 'mine 2\n' >"$kept-3"; before=$(ls -A "$h/.config/hypr")
put_back
check "... a copy that an earlier try kept is used again" "0 $old_hl $before" "$rc $(sha "$hl") $(ls -A "$h/.config/hypr")"

# Undo itself brings back a file that is missing, and prints the command for an edited one.
clear_home; mkdir -p "$h/.config/hypr" "$h/.config/p"
printf '%s\n' 'require("default.hypr.omarchy")' >"$hl"
printf 'v0\n' >"$h/.config/p/f"; mkdir -p "$state"
printf '# zanmarchy journal 1\n%s  -  ~/.config/p/f\n' "$(sha "$h/.config/p/f")" >"$state/journal"
printf 'who=x\n' >"$work/values"; mkdir -p "$h/.config/zanmarchy"; cp "$work/values" "$h/.config/zanmarchy/values"
start=$(tree "$h")
ap apply --profile laptop
cp -a "$h" "$work/missing"
rm "$hl" "$h/.config/p/f"
undo "$(newest)"
check "undo: a missing hyprland.lua and another missing file are put back" "0 $start" "$rc $(tree "$h")"
rm -rf "${h:?}"; cp -a "$work/missing" "$h"
printf -- '-- mine\n' >>"$hl"
undo "$(newest)"
check "undo: an edited hyprland.lua is kept, with the command that puts the old one back on a line of its own" \
  "  bash $(newest)/restore.sh --put-back-hyprland" "$(grep -A1 '^kept  ~/.config/hypr/hyprland.lua: edited .* beside it:$' <<<"$out" | tail -n1)"
rm -rf "${h:?}"; cp -a "$work/missing" "$h"
rm -r "${h:?}/.config/p"
undo "$(newest)"
check "undo: a file whose folder is missing too is named, and the undo finishes" "1 1 present" \
  "$rc $(grep -c '^kept  ~/.config/p/f: its folder is missing' <<<"$out") $([[ -e $(newest)/restored ]] && echo present)"
rm -rf "${h:?}"; cp -a "$work/missing" "$h"
printf 'x\n' >>"$(newest)/files/.config/p/f"
undo "$(newest)"
check "undo: a damaged backup is not put back, but named, and the undo finishes" "1 v2 1 present" \
  "$rc $(<"$h/.config/p/f") $(grep -c '^kept  ~/.config/p/f: its backup .* is not what was saved' <<<"$out") $([[ -e $(newest)/restored ]] && echo present)"
rm -rf "${h:?}"; cp -a "$work/missing" "$h"
printf 'x\n' >>"$(newest)/files/.config/hypr/hyprland.lua"
before=$(tree "$h")
put_back
check "putting the old hyprland.lua back from a damaged backup: it refuses, and nothing changes" "1 1 same" \
  "$rc $(grep -c 'is not what was saved. Nothing was changed' <<<"$out") $([[ $(tree "$h") == "$before" ]] && echo same || echo changed)"
rm -rf "${h:?}"; cp -a "$work/missing" "$h"
rm -r "${h:?}/.config/hypr"
put_back
check "... the same when ~/.config/hypr is missing" "1 1 absent" \
  "$rc $(grep -cF "the folder $h/.config/hypr is missing. Nothing was changed" <<<"$out") $([[ -e $h/.config/hypr ]] && echo present || echo absent)"

# --- the marked lines leave a file they don't fit alone
clear_home; mkdir -p "$h/.config/hypr"
printf 'alias p=python\n' >"$h/.bashrc"
printf 'require("default.hypr.omarchy").setup({\n})\n' >"$h/.config/hypr/hyprland.lua"
before=$(cat "$h/.bashrc" "$h/.config/hypr/hyprland.lua")
mkdir -p "$h/.config/zanmarchy"; cp "$work/values" "$h/.config/zanmarchy/values"
ap apply --profile laptop
check "no anchor, or one that isn't a whole line: neither file changes" "0 $before" "$rc $(cat "$h/.bashrc" "$h/.config/hypr/hyprland.lua")"
printf '%s' "$bash_anchor" >"$h/.bashrc"
ap apply --profile laptop
check "an anchor on a last line without a newline" "$bash_anchor"$'\n'"$bash_line" "$(<"$h/.bashrc")"
# The new file must be the old one with one line more. This tail, which copies what comes after
# the line, says it went well but drops the last line or adds a second marked one.
mkdir "$work/odd"
cat >"$work/odd/tail" <<'TOOL'
#!/bin/bash
[[ $* == "-n +"* ]] || exec /usr/bin/tail "$@"
if [[ $ODD == drops ]]; then /usr/bin/tail "$@" | head -n -1; else /usr/bin/tail "$@"; echo ': # zanmarchy:editor'; fi
TOOL
chmod +x "$work/odd/tail"
for odd in drops adds; do
  clear_home; mkdir -p "$h/.config/zanmarchy"; cp "$work/values" "$h/.config/zanmarchy/values"
  printf '%s\nalias p=python\nalias q=quit\n' "$bash_anchor" >"$h/.bashrc"
  before=$(tree "$h")
  ap ODD="$odd" PATH="$work/odd:$work/bin:/usr/bin" apply --profile laptop
  check "a new .bashrc where something $odd a line: apply stops, and nothing changes" "1 1 same" \
    "$rc $(grep -cF "the marked line can't be added to ~/.bashrc" <<<"$out") $([[ $(tree "$h") == "$before" ]] && echo same || echo changed)"
done

# --- links into ~/dotfiles
link_home() {
  clear_home
  mkdir -p "$h/dotfiles/.config/hypr/sub" "$h/dotfiles/.local/bin" "$h/.local/bin" "$h/.config/zanmarchy"
  cp "$work/values" "$h/.config/zanmarchy/values"
  printf '%s\nrequire("hypr.monitors")\n' 'require("default.hypr.omarchy")' >"$h/dotfiles/.config/hypr/hyprland.lua"
  printf 'mon\n' >"$h/dotfiles/.config/hypr/monitors.lua"; chmod 0600 "$h/dotfiles/.config/hypr/monitors.lua"
  ln -s ../monitors.lua "$h/dotfiles/.config/hypr/sub/inside"
  printf 'run2\n' >"$h/dotfiles/.local/bin/x"; chmod 0755 "$h/dotfiles/.local/bin/x"
  ln -s "$h/dotfiles/.config/hypr" "$h/.config/hypr"
  ln -s "$h/dotfiles/.local/bin/x" "$h/.local/bin/x"
}
hypr_outcome() { outcome '~/.config/hypr/zanmarchy'; }
link_home
start=$(tree "$h") dotfiles=$(cd "$h/dotfiles" && find . -printf '%p %y %m %s %T@ %l\n' | sort)
same_dotfiles() { [[ $(cd "$h/dotfiles" && find . -printf '%p %y %m %s %T@ %l\n' | sort) == "$dotfiles" ]] && echo same || echo changed; }
ap apply --profile laptop --json
check "a linked folder: left alone, and it says why" "leave ~/.config/hypr is a link; apply never writes through one. Upgrade and verify Login Guard before using --replace-links. See docs/laptop-pilot.md" "$(hypr_outcome)"
check "... and a linked file too, with the way out" \
  "leave ~/.local/bin/x is a link; apply never writes through one. --replace-links first makes it a real copy" "$(outcome '~/.local/bin/x')"
check "... the link stays and ~/dotfiles is untouched" "$h/dotfiles/.config/hypr same" "$(readlink "$h/.config/hypr") $(same_dotfiles)"
undo "$(newest)"
rm -rf "${state:?}"
rm -r "${h:?}/.config"; ln -s "$h/dotfiles/.config" "$h/.config"
ap apply --profile laptop --replace-links --json
check "a desktop behind a linked .config stays protected" "0 $h/dotfiles/.config same" \
  "$rc $(readlink "$h/.config") $(same_dotfiles)"
has "... and explains why the guard cannot be upgraded" "Login Guard cannot install its units below a linked ~/.config" "$(hypr_outcome)"
link_home
rm -r "${h:?}/.config"; ln -s "$h/dotfiles/.config" "$h/.config"
mv "$h/dotfiles/.config/hypr" "$h/dotfiles/unused"
mkdir "$h/dotfiles/.config/zanmarchy"
echo PRIVATE >"$h/dotfiles/.config/zanmarchy/hypr.lua"
ap apply --profile laptop --replace-links --json
check "a linked .config containing private settings stays linked" "$h/dotfiles/.config" "$(readlink "$h/.config")"
has "... and names only the private folder" "~/.config/zanmarchy is on the never-manage list" "$(hypr_outcome)"
link_home
echo 'o.bind("SUPER + SHIFT + 2", "Mine", "local")' >"$h/dotfiles/.config/hypr/bindings.lua"
ap apply --profile laptop --replace-links --json
check "a shortcut collision keeps the old desktop linked" "$h/dotfiles/.config/hypr" "$(readlink "$h/.config/hypr")"
has "... and explains the conflict" "binding" "$(hypr_outcome)"
link_home
echo "$hypr_line" >>"$h/dotfiles/.config/hypr/hyprland.lua"
ap plan --profile laptop --replace-links --json
has "a marker without a journal cannot authorize the exchange" "marked loader in the apply journal" "$(hypr_outcome)"
link_home
mkdir -p "$h/.config/zanmarchy/override/.config/hypr/zanmarchy"
echo '-- private' >"$h/.config/zanmarchy/override/.config/hypr/zanmarchy/init.lua"
ap plan --profile laptop --replace-links --json
has "a private module keeps the legacy desktop linked" "Login Guard cannot back up a private module" "$(hypr_outcome)"
link_home
start=$(tree "$h") dotfiles=$(cd "$h/dotfiles" && find . -printf '%p %y %m %s %T@ %l\n' | sort)
ap plan --profile laptop --replace-links --json
check "plan --replace-links: names the links, and writes nothing" "['~/.local/bin/x', '~/.config/hypr'] same" \
  "$(json 'sorted(d["data"]["links"], reverse=True)') $([[ $(tree "$h") == "$start" ]] && echo same)"
ap apply --profile laptop --replace-links --json
check "--replace-links: a real folder and a real file" "0 directory regular file" "$rc $(stat -c %F "$h/.config/hypr" "$h/.local/bin/x" | xargs)"
check "... that hold what the links led to" "mon 600 ../monitors.lua run2 755" \
  "$(<"$h/.config/hypr/monitors.lua") $(stat -c %a "$h/.config/hypr/monitors.lua") $(readlink "$h/.config/hypr/sub/inside") $(<"$h/.local/bin/x") $(stat -c %a "$h/.local/bin/x")"
check "... with the line added to the copy only" "1 same" "$(grep -cxF -- "$hypr_line" "$h/.config/hypr/hyprland.lua") $(same_dotfiles)"
check "... no link leads nowhere, nothing is left waiting" "" "$(find "$h" -xtype l; find "$h" -name '*.zanmarchy-*')"
mv "$h/dotfiles" "$h/moved"
check "... and ~/dotfiles can move without breaking them" "mon run2" "$(cat "$h/.config/hypr/monitors.lua" "$h/.local/bin/x" | xargs)"
undo "$(newest)"
check "undo: without ~/dotfiles the link would lead nowhere, so the real folder stays" "1 directory 1" \
  "$rc $(stat -c %F "$h/.config/hypr") $(grep -c '^kept  ~/.config/hypr: .*lead nowhere' <<<"$out")"
link_home
dotfiles=$(cd "$h/dotfiles" && find . -printf '%p %y %m %s %T@ %l\n' | sort) start=$(tree "$h")
ap apply --profile laptop --replace-links
undo "$(newest)"
saved=$(compgen -G "$h/.config/hypr.zanmarchy-*")
check "undo: the links are back, the real folder is kept beside" "0 $h/dotfiles/.config/hypr $h/dotfiles/.local/bin/x mon same" \
  "$rc $(readlink "$h/.config/hypr") $(readlink "$h/.local/bin/x") $(<"$saved/monitors.lua") $(same_dotfiles)"
rm -rf "${saved:?}"
check "undo: ... and the rest is as it was" "$start" "$(tree "$h")"
put_back
check "putting the old hyprland.lua back, with a linked ~/.config/hypr: it refuses, and nothing changes" "1 present same same" \
  "$rc $([[ -f $(newest)/files/.config/hypr/hyprland.lua ]] && echo present) $([[ $(tree "$h") == "$start" ]] && echo same || echo changed) $(same_dotfiles)"
rm "$h/.config/hypr"; mkdir "$h/.config/hypr"; ln -s "$h/dotfiles/.config/hypr/hyprland.lua" "$h/.config/hypr/hyprland.lua"
start=$(tree "$h")
put_back
check "... the same with a linked hyprland.lua" "1 same same" "$rc $([[ $(tree "$h") == "$start" ]] && echo same || echo changed) $(same_dotfiles)"
has "... and it says why" "~/.config/hypr/hyprland.lua is a link" "$out"

# Undo never touches what somebody else keeps under the name a link waits under, or the name
# the real copy would be kept under.
for taken in waiting saved; do
  link_home
  ap apply --profile laptop --replace-links
  case $taken in
    waiting) taken_name=$h/.local/bin/.x.zanmarchy-restore ;;
    saved) taken_name=$h/.local/bin/x.zanmarchy-$(basename "$(newest)") ;;
  esac
  printf 'mine\n' >"$taken_name"
  undo "$(newest)"
  check "undo: the $taken name of a link is taken: both files stay, and it says so" "1 1 mine regular file" \
    "$rc $(grep -c '^kept  ~/.local/bin/x: .* is in the way' <<<"$out") $(<"$taken_name") $(stat -c %F "$h/.local/bin/x")"
done

# refuses_link NAME "part of the reason": the link stays, nothing behind it changes.
refuses_link() {
  before=$(readlink "$h/.config/hypr")
  ap apply --profile laptop --replace-links --json
  has "a link that can't be replaced: $1" "$2" "$(hypr_outcome)"
  check "... and it stays" "$before" "$(readlink "$h/.config/hypr")"
}
link_home; printf 'SECRET\n' >"$h/dotfiles/.config/hypr/api_token"
refuses_link "the folder holds a key or token" "~/.config/hypr/api_token is on the never-manage list"
check "... which was copied nowhere" "$h/dotfiles/.config/hypr/api_token" "$(grep -rlF SECRET "$h")"
link_home; ln -s ../../elsewhere "$h/dotfiles/.config/hypr/out"
refuses_link "a relative link out of the folder" "is a relative link out of the folder"
link_home; mkdir "$h/other"; rm "$h/.config/hypr"; ln -s ../other "$h/.config/hypr"
refuses_link "it leads outside ~/dotfiles" "it doesn't lead to something in ~/dotfiles"
link_home; rm "$h/.config/hypr"; ln -s "$h/dotfiles/gone" "$h/.config/hypr"
refuses_link "it leads nowhere" "it doesn't lead to something in ~/dotfiles"
link_home; mkdir "$h/dotfiles/z"; ln -s "$h/dotfiles/z" "$h/dotfiles/.config/hypr/zanmarchy"
refuses_link "a link inside the linked folder" "is a link inside a linked folder"
link_home; mkfifo "$h/dotfiles/.config/hypr/pipe"
refuses_link "the folder holds a named pipe" "~/.config/hypr/pipe is not a file, folder or link"
# A repair by login-guard makes ~/dotfiles a link to its own copy.
link_home; mkdir -p "$h/.local/state"; mv "$h/dotfiles" "$h/.local/state/login-guard"; ln -s "$h/.local/state/login-guard" "$h/dotfiles"
start=$(tree "$h/.local/state/login-guard")
refuses_link "it leads to login-guard's copy" "it leads to login-guard's emergency copy; repair ~/dotfiles first"
check "... and that copy is unchanged" same "$([[ $(tree "$h/.local/state/login-guard") == "$start" ]] && echo same || echo changed)"

# --- where apply refuses to run at all
# refuses NAME "part of the message" [ENV=VALUE...]: exit 1, and HOME is as it was.
refuses() {
  before=$(tree "$h")
  zm ZANMARCHY_REPO="$work/repo" "${@:3}" apply --profile laptop --replace-links
  check "refuses $1" "1 same" "$rc $([[ $(tree "$h") == "$before" ]] && echo same || echo changed)"
  has "... and says why" "$2" "$out"
}
link_home
refuses "another HOME" "but this user's home folder is" HOME="$fake/run"
refuses "a state folder outside HOME" "is not below HOME" XDG_STATE_HOME="$fake/run"
refuses "a state folder with .." "is not below HOME" XDG_STATE_HOME="$h/../run"
refuses "a state folder in ~/dotfiles" "is on the never-manage list" XDG_STATE_HOME="$h/dotfiles"
ln -s "$h/dotfiles" "$h/.local/state"
refuses "a state folder behind a link" "is behind a link" X=1
check "... and writes nothing behind it" absent "$([[ -e $h/dotfiles/zanmarchy ]] && echo present || echo absent)"
rm "$h/.local/state"
if unshare -r true 2>/dev/null; then
  before=$(tree "$h")
  sandboxed unshare -r env -i HOME="$h" PATH="$work/bin:/usr/bin" ZANMARCHY_REPO="$work/repo" "$REPO/bin/zanmarchy" apply --profile laptop >/dev/null 2>"$work/err"
  check "refuses root" "1 same" "$? $([[ $(tree "$h") == "$before" ]] && echo same)"
fi
mkdir -p "$state"
sandboxed env -i HOME="$h" PATH="$work/bin:/usr/bin" ZANMARCHY_REPO="$work/repo" bash -c \
  'exec 8>>"$1/lock"; flock 8; "$2/bin/zanmarchy" apply --profile laptop' bash "$state" "$REPO" >"$work/out"
has "refuses while another apply runs" "another zanmarchy apply is running" "$(<"$work/out")"
printf 'mine\n' >"$h/.config/.new.zanmarchy-create"
manifest base "own | files/a | ~/.config/new | 0644 | copy | all"
chmod 0755 "$state"
refuses "a file of somebody else's under a waiting name" "is in the way" X=1
check "... and keeps it" mine "$(<"$h/.config/.new.zanmarchy-create")"
check "a state folder that others could read is private after any run" 700 "$(stat -c %a "$state")"
mkdir "$work/repo/files/odd"; printf 'x\n' >"$work/repo/files/odd/"$'a\tb'; git -C "$work/repo" add -A
manifest base "own | files/odd/ | ~/.config/odd/ | 0644 | copy | all"
refuses "a destination with a control character" "has a control character in its name" X=1
rm -r "${work:?}/repo/files/odd"; git -C "$work/repo" add -A

# The owner edits a file after apply decided about it: omarchy-version runs right then.
mkdir -p "$work/racing"
printf '#!/bin/bash\necho race >>"$HOME/$RACE"\necho 9.9.9\n' >"$work/racing/omarchy-version"
chmod +x "$work/racing/omarchy-version"
manifest base "own | files/a | ~/.config/u | 0644 | copy | all" "own | files/f | ~/.config/v | 0644 | copy | all"
# A home where the next apply creates v and then updates u from one to two.
uv_home() {
  clear_home
  printf 'one\n' >"$work/repo/files/a"; git -C "$work/repo" add -A
  ap apply --profile laptop
  printf 'two\n' >"$work/repo/files/a"; git -C "$work/repo" add -A
  rm "$h/.config/v"; rm -f "$fake/tmp/moment"*
}
uv_home
for file in .config/u .config/v; do
  printf 'one\n' >"$h/.config/u"; rm -f "$h/.config/v"
  ap RACE="$file" PATH="$work/racing:/usr/bin" apply --profile laptop
  has "the owner writes ~/$file during apply: it stops" "Nothing was changed." "$out"
  check "... and the owner's text is there" race "$(tail -n1 "$h/$file")"
  check "... and nothing else happened" "$([[ $file == .config/u ]] && echo absent || echo one)" \
    "$([[ $file == .config/u ]] && { [[ -e $h/.config/v ]] && echo present || echo absent; } || cat "$h/.config/u")"
done

# Stand-ins that do something at one exact moment: at the first call that matches the pattern
# AT they run DO, before that command or, with AFTER=1, after it.
mkdir "$work/moment"
cat >"$work/moment/tool" <<'TOOL'
#!/bin/bash
tool=${0##*/} now=''
if [[ ! -e $MOMENT && "$tool $*" == $AT ]]; then : >"$MOMENT"; now=1; fi
[[ -z $now || -n ${AFTER:-} ]] || /usr/bin/bash -c "$DO"
"/usr/bin/$tool" "$@"
rc=$?
[[ -z $now || -z ${AFTER:-} ]] || /usr/bin/bash -c "$DO"
exit $rc
TOOL
chmod +x "$work/moment/tool"
for tool in cp ln chmod; do ln -s tool "$work/moment/$tool"; done
# at PATTERN DO [ENV=VALUE...] ARGS...: runs zanmarchy with that.
at() {
  rm -f "$fake/tmp/moment"
  ap PATH="$work/moment:$work/bin:/usr/bin" MOMENT="$fake/tmp/moment" AT="$1" DO="$2" "${@:3}"
  [[ -e $fake/tmp/moment ]] || fail "a command matches $1"
}
v_is() { [[ -e $h/.config/v ]] && echo present || echo absent; }
# An edit while the new files are written, after u's backup: only the check of every file
# before the first change can find it in time.
uv_home
at 'chmod *' 'echo late >>"$HOME/.config/u"' apply --profile laptop
check "an edit while the new files are written: nothing is changed" "1 1 late absent" \
  "$rc $(grep -c 'Nothing was changed' <<<"$out") $(tail -n1 "$h/.config/u") $(v_is)"
# An edit after that check, while v is put in place: only u's own check can find it.
uv_home
at 'ln *' 'echo late >>"$HOME/.config/u"' apply --profile laptop
check "an edit while another file is put in place: apply stops there and keeps it" "1 1 one late present" \
  "$rc $(grep -c ' 1 changes were made before that' <<<"$out") $(xargs <"$h/.config/u") $(v_is)"
has "... and names the checkout's own command to finish with" "To finish, run $work/repo/bin/zanmarchy apply" "$out"
# A file of somebody else's that appears under v's waiting name after apply looked there.
uv_home
at 'cp *journal.before' 'echo mine >"$HOME/.config/.v.zanmarchy-create"' apply --profile laptop
check "a file that appears under a waiting name: apply doesn't write over it, and stops" "1 1 one absent" \
  "$rc $(grep -c 'the new ~/.config/v is not complete' <<<"$out") $(<"$h/.config/u") $(v_is)"

# A signal while the new files are written stops the run with nothing changed. Once files are
# put in place, it finishes. The shell inside the sandbox signals only the apply it started or,
# as Ctrl+C in a terminal does, the whole group that this apply leads: then the tools it runs
# get the signal too. A background child gets no INT, so env turns that on again.
for signal in INT TERM; do
  for target in apply group; do for tool in chmod ln; do
    uv_home
    sandboxed env -i HOME="$h" PATH="$work/moment:$work/bin:/usr/bin" ZANMARCHY_REPO="$work/repo" MOMENT="$fake/tmp/moment" \
      AT="$tool *" DO=': >"$MOMENT.at"; for ((i = 0; i < 500; i++)); do [[ -e $MOMENT.go ]] && break; sleep 0.02; done' bash -c '
        source "$1/tests/pidns.sh"
        [[ $3 != group ]] || set -m # each background job leads a group of its own
        env --default-signal="$2" "$1/bin/zanmarchy" apply --profile laptop &
        run=$!
        for ((i = 0; i < 500; i++)); do [[ -e $MOMENT.at ]] && break; sleep 0.02; done
        if [[ $3 == group ]]; then
          pid_ok "$run" && group_ok "$run" && kill -s "$2" -- "-$run" && : >"$MOMENT.sent"
        else
          pid_ok "$run" && child_ok "$run" && kill -s "$2" "$run" && : >"$MOMENT.sent"
        fi
        : >"$MOMENT.go"
        wait "$run"' bash "$REPO" "$signal" "$target" >"$work/out" 2>&1
    rc=$? out=$(<"$work/out")
    check "$signal to the $target at the first $tool: the run $([[ $tool == ln ]] && echo finishes || echo stops with nothing changed)" \
      "sent $([[ $tool == ln ]] && echo "0 0 two present" || echo "1 1 one absent") " \
      "$([[ -e $fake/tmp/moment.sent ]] && echo sent) $rc $(grep -c 'Nothing was changed' <<<"$out") $(<"$h/.config/u") $(v_is) $(find "$h/.config" -name '*.zanmarchy-*')"
  done; done
done

# Nobody reads the output any more: the pipe has no reader from the start.
uv_home
mkfifo "$work/closed"
exec 7<>"$work/closed" 8>"$work/closed" 7<&-
zm_line ZANMARCHY_REPO="$work/repo" apply --profile laptop
"${line[@]}" >&8 2>/dev/null
exec 8>&-
check "a closed pipe: the run is finished and closed" "two present 1 present" \
  "$(<"$h/.config/u") $(v_is) $(grep -cF "$(sha "$h/.config/u")  -  ~/.config/u" "$state/journal") $([[ -e $(newest)/done ]] && echo present)"

# undo_refuses NAME "part of the message" COMMAND...: exit 1, and HOME is as it was.
undo_refuses() {
  sandboxed "${@:3}" >"$work/out" 2>&1
  rc=$? out=$(<"$work/out")
  check "undo refuses $1" "1 same" "$rc $([[ $(tree "$h") == "$before" ]] && echo same || echo changed)"
  has "... and says why" "$2" "$out"
}
before=$(tree "$h") run=$(newest) plain=(env -i HOME="$h" PATH="$work/bin:/usr/bin")
undo_refuses "while apply runs" "zanmarchy apply is running" "${plain[@]}" bash -c \
  'exec 8>>"$1/lock"; flock 8; bash "$2/restore.sh"' bash "$state" "$run"
if unshare -r true 2>/dev/null; then
  undo_refuses "root" "run it as yourself, not as root" unshare -r "${plain[@]}" bash "$run/restore.sh"
else
  echo "skip  undo refuses root: unshare -r is not allowed here"
fi
cp -r "$run" "$h/.local/state/elsewhere"
undo_refuses "an argument it doesn't know" "takes no argument but --put-back-hyprland" "${plain[@]}" bash "$run/restore.sh" --put-back
undo_refuses "to put back an old hyprland.lua that the run doesn't have" "that run didn't change hyprland.lua" \
  "${plain[@]}" bash "$run/restore.sh" --put-back-hyprland
undo_refuses "to put it back while apply runs" "zanmarchy apply is running" "${plain[@]}" bash -c \
  'exec 8>>"$1/lock"; flock 8; bash "$2/restore.sh" --put-back-hyprland' bash "$state" "$run"
undo_refuses "outside a backup folder" "it only runs from a backup folder" "${plain[@]}" bash "$h/.local/state/elsewhere/restore.sh"
mkdir -p "$fake/run/out/backups"; cp -r "$run" "$fake/run/out/backups/"
undo_refuses "a backup folder outside the home" "it only runs from a backup folder" "${plain[@]}" bash "$fake/run/out/backups/${run##*/}/restore.sh"
undo_refuses "a home that isn't there" "it only runs from a backup folder" env -i HOME="$fake/gone" PATH=/usr/bin bash "$run/restore.sh"
rm -r "${fake:?}/run/out"
unknown=$state/backups/20990101T000000Z
mkdir "$unknown"; cp "$run"/{restore,swap}.sh "$unknown/"
printf '# zanmarchy run 2\n# run 20990101T000000Z omarchy 9.9.9 profile laptop\n' >"$unknown/actions"
undo_refuses "a record of another version" "is not a record it understands" "${plain[@]}" bash "$unknown/restore.sh"
refuses "to go on after a run with a record of another version" "is not a record apply understands" X=1

# A folder above HOME is a link, as /home can be. The user database gives the path with the link.
clear_home; mkdir "$h/.config/hypr"
printf '%s\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
manifest base "own | files/a | ~/.config/u | 0644 | copy | all" \
  "own | files/init.lua | ~/.config/hypr/zanmarchy/init.lua | 0644 | copy | all"
start=$(tree "$h") old_hl=$(sha "$hl")
ln -s . "$fake/via"
printf 'tester:x:%s:%s::%s:/bin/bash\n' "$(id -u)" "$(id -g)" "$fake/via/home" >"$work/passwd-via"
# via COMMAND...: runs it with that HOME.
via() {
  sandboxed --ro-bind "$work/passwd-via" /etc/passwd env -i HOME="$fake/via/home" PATH="$work/bin:/usr/bin" \
    ZANMARCHY_REPO="$work/repo" "$@" >"$work/out" 2>&1
  rc=$? out=$(<"$work/out")
}
via "$REPO/bin/zanmarchy" apply --profile laptop
check "a link above HOME: apply works" "0 present 1" "$rc $([[ -s $h/.config/u ]] && echo present) $(grep -cxF -- "$hypr_line" "$hl")"
script=$(sed -n 's/^To undo this run: bash //p' <<<"$out")
printf -- '-- mine\n' >>"$hl"
via bash "$script" --put-back-hyprland
check "... so does the put-back" "0 $old_hl -- mine" "$rc $(sha "$hl") $(tail -n1 "$hl.zanmarchy-$(basename "$(newest)")")"
rm -f "$hl.zanmarchy-$(basename "$(newest)")"
via bash "$script"
check "... and the undo that apply printed" "0 $start" "$rc $(tree "$h")"
rm "$fake/via"

# A file where a parent folder belongs: what goes below it is left alone, and the rest goes on.
clear_home
printf 'mine\n' >"$h/.config/p"; printf 'mine too\n' >"$h/.config/hypr"
manifest base "own | files/a | ~/.config/p/deep/a | 0644 | copy | all" "own | files/a | ~/.config/u | 0644 | copy | all" \
  "own | files/init.lua | ~/.config/hypr/zanmarchy/init.lua | 0644 | copy | all"
ap apply --profile laptop --json
check "a file where a folder belongs: it is named, and the rest is put in place" \
  "0 leave ~/.config/p is not a folder, and one belongs there. Move it away, then run zanmarchy apply again two mine" \
  "$rc $(outcome '~/.config/p/deep/a') $(<"$h/.config/u") $(<"$h/.config/p")"
check "... the same for the Hyprland folder" \
  "leave ~/.config/hypr is not a folder, and one belongs there. Move it away, then run zanmarchy apply again mine too" \
  "$(outcome '~/.config/hypr/zanmarchy') $(<"$h/.config/hypr")"
ap apply --profile laptop
check "... and a second apply has nothing to change" "0 1" "$rc $(grep -c '^Nothing was changed' <<<"$out")"

# A run that changes only a mode, and its undo.
clear_home
manifest base "own | files/a | ~/.config/u | 0644 | copy | all"
ap apply --profile laptop
manifest base "own | files/a | ~/.config/u | 0755 | copy | all"
ap apply --profile laptop
check "a mode change is applied" "0 755" "$rc $(stat -c %a "$h/.config/u")"
undo "$(newest)"
check "... and undone" "0 644" "$rc $(stat -c %a "$h/.config/u")"

# A source swapped for a link to a private file after the manifest check: git's copy is read.
got=$(
  source "$REPO/lib/zanmarchy/common.sh" && source "$REPO/lib/zanmarchy/engine.sh"
  ZANMARCHY_REPO_DIR=$work/repo
  zm_load_never_list "$work/repo" && zm_read_manifests "$work/repo"
  mv "$work/repo/files/a" "$work/aside" && ln -s "$work/values" "$work/repo/files/a"
  zm_content git:files/a
)
rm "$work/repo/files/a"; mv "$work/aside" "$work/repo/files/a"
check "a source swapped for a link after the check is still read from git" two "$got"

# --- a seed that was removed stays removed: one apply wrote, and one it found there
clear_home
manifest base "seed | files/a | ~/.config/s/new one | 0644 | copy | all" \
  "seed | files/a | ~/.config/s/old one | 0644 | copy | all"
mkdir -p "$h/.config/s"; printf 'mine\n' >"$h/.config/s/old one"
ap apply --profile laptop
check "seed: written where missing, kept where present" "0 two mine" \
  "$rc $(cat "$h/.config/s/new one" "$h/.config/s/old one" | xargs)"
seeded=$(newest)
rm "$h/.config/s/new one" "$h/.config/s/old one"
ap apply --profile laptop
check "seed: a removed one is not written again" "0 " "$rc $(ls "$h/.config/s")"
check "seed: ... and apply says why, for both" 2 "$(grep -c 'removed since' <<<"$out")"
undo "$seeded"
ap apply --profile laptop
check "seed: after that run is undone, neither comes back" "0 " "$rc $(ls "$h/.config/s")"

# A seed that was there is noted even when the run has nothing else to do.
clear_home
manifest base "seed | files/a | ~/.config/s/old one | 0644 | copy | all"
mkdir -p "$h/.config/s"; printf 'mine\n' >"$h/.config/s/old one"
ap apply --profile laptop
check "seed: found there and nothing else to do: noted, not touched" "0 1 mine" \
  "$rc $(grep -cxF '# seed ~/.config/s/old one' "$state/journal") $(<"$h/.config/s/old one")"
before=$(snapshot)
ap apply --profile laptop
check "seed: ... and noted once" "$before" "$(snapshot)"
rm "$h/.config/s/old one"
ap apply --profile laptop
check "seed: ... then removed, it stays removed" "0 " "$rc $(ls "$h/.config/s")"

# --- a full disk: the new file doesn't fit
clear_home
head -c 600000 /dev/zero | tr '\0' x >"$work/repo/files/big"; git -C "$work/repo" add -A
manifest base "own | files/a | ~/.config/u | 0644 | copy | all" "own | files/big | ~/.config/big | 0644 | copy | all"
sandboxed --size 500000 --tmpfs "$h" env -i HOME="$h" PATH="$work/bin:/usr/bin" ZANMARCHY_REPO="$work/repo" bash -c '
  mkdir -p "$HOME/.config" && echo old >"$HOME/.config/keep"
  "$1/bin/zanmarchy" apply --profile laptop; echo "exit $?"
  cd "$HOME" && find .config .local/state/zanmarchy/backups | sort | xargs' bash "$REPO" >"$work/out" 2>/dev/null
check "a full disk: nothing changes, and the space is given back" \
  "Nothing was changed. exit 1 .config .config/keep .local/state/zanmarchy/backups" "$(tail -n3 "$work/out" | xargs)"

# --- a later chmod counts as an edit: the undo keeps the file and says so
clear_home
mkrepo
printf 'v1\n' >"$work/repo/files/f"; git -C "$work/repo" add -A
manifest base "own | files/f | ~/.config/m/f | 0644 | copy | all" "own | files/a | ~/.config/m/new | 0644 | copy | all"
ap apply --profile laptop
printf 'v2\n' >"$work/repo/files/f"; git -C "$work/repo" add -A
ap apply --profile laptop
chmod 0600 "$h/.config/m/f"
undo "$(newest)"
check "undo: an updated file with a new mode is kept and named" "1 600 v2 1" \
  "$rc $(stat -c %a "$h/.config/m/f") $(<"$h/.config/m/f") $(grep -c '^kept  ~/.config/m/f: its mode was changed' <<<"$out")"
clear_home
ap apply --profile laptop
chmod 0600 "$h/.config/m/new"
undo "$(newest)"
check "undo: a created file with a new mode is not removed" "1 600 1" \
  "$rc $(stat -c %a "$h/.config/m/new") $(grep -c '^kept  ~/.config/m/new: its mode was changed' <<<"$out")"
clear_home
ap apply --profile laptop
sed -i 's/\t0644\t/\t-\t/' "$(newest)/actions"
undo "$(newest)"
check "undo: a record without a mode keeps the file and says why" "1 present 2" \
  "$rc $([[ -e $h/.config/m/new ]] && echo present) $(grep -c 'the record holds no mode for it' <<<"$out")"
# A single linked file that was adopted, then made private: the link does not come back.
clear_home
mkdir -p "$h/dotfiles" "$h/.config/m"; cp "$work/repo/files/f" "$h/dotfiles/f"; chmod 0644 "$h/dotfiles/f"
ln -s "$h/dotfiles/f" "$h/.config/m/f"
ap apply --profile laptop --replace-links
chmod 0600 "$h/.config/m/f"
undo "$(newest)"
check "undo: a real copy with a new mode stays in place of its link" "1 600 regular file" \
  "$rc $(stat -c %a "$h/.config/m/f") $(stat -c %F "$h/.config/m/f")"
