# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# `zanmarchy verify` and `zanmarchy rollback` on a fake HOME. Sourced by tests/apply, inside
# its wall and after tests/apply-writes.sh, whose helpers it uses.
pidns_require || exit 1

# Everything in the fake HOME, apply's own records too.
whole() {
  (cd "$h" && find . -printf '%p %y %m %l\n' | LC_ALL=C sort && find . -type f -exec sha256sum {} + | LC_ALL=C sort)
}
same() { [[ $(whole) == "$1" ]] && echo same || echo changed; }
rb() { ap rollback "$@"; }

umask 022
mkrepo
printf 'v1\n' >"$work/repo/files/f"; printf 'run\n' >"$work/repo/files/x"
printf -- '-- init 1\n' >"$work/repo/files/init.lua"; printf -- '-- @@who@@\n' >"$work/repo/files/r.lua"
printf '# editor\n' >"$work/repo/files/editor.bash"
git -C "$work/repo" add -A
manifest base \
  "own  | files/f           | ~/.config/p/f          | 0644 | copy   | all" \
  "own  | files/x           | ~/.local/bin/x         | 0755 | copy   | all" \
  "own  | files/dir/        | ~/.config/deep/er/     | 0644 | copy   | all" \
  "own  | files/init.lua    | ~/.config/hypr/zanmarchy/init.lua    | 0644 | copy   | laptop" \
  "own  | files/r.lua       | ~/.config/hypr/zanmarchy/r.lua       | 0644 | render | laptop" \
  "own  | files/editor.bash | ~/.config/bash/zanmarchy/editor.bash | 0644 | copy   | all"

# A home with login-guard installed and enabled, and nothing applied.
new_home() {
  clear_home
  mkdir -p "$h/.config/hypr" "$h/.config/zanmarchy" "$h/.local/bin" "$h/.config/systemd/user/timers.target.wants"
  printf 'who=PRIVATE-VALUE\n' >"$h/.config/zanmarchy/values"
  printf '%s\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
  printf '%s\n' "$bash_anchor" >"$h/.bashrc"
  printf 'guard\n' >"$h/.local/bin/login-guard"
  printf 'unit\n' >"$h/.config/systemd/user/login-guard.timer"
  ln -s ../login-guard.timer "$h/.config/systemd/user/timers.target.wants/login-guard.timer"
}

# --- nothing applied yet
new_home; before=$(whole)
ap verify
check "verify before any apply: fails and says why" "1 1" "$rc $(grep -c 'there is no journal' <<<"$out")"
rb
check "rollback before any apply: refuses" "1 1" "$rc $(grep -c 'there is no apply to roll back' <<<"$out")"
check "... and both wrote nothing, not even a state folder" same "$(same "$before")"
ap verify extra
check "verify takes no arguments" 2 "$rc"
rb extra
check "rollback takes no arguments" 2 "$rc"

# --- apply, verify, rollback
new_home; start=$(tree "$h")
ap apply --profile laptop
check "rollback tests: the apply works" 0 "$rc"
cp -a "$h" "$work/first"
before=$(snapshot)
ap verify
check "verify after apply: everything is unchanged" "0 1" "$rc $(grep -c ', 0 differ' <<<"$out")"
ap verify --json
check "verify --json" "0 True verify {'unchanged'}" \
  "$rc $(json 'd["ok"], d["command"], {f["status"] for f in d["data"]["files"]}' | tr -d '(),' | sed "s/'verify'/verify/")"
check "verify: writes nothing" "$before" "$(snapshot)"

printf 'mine\n' >>"$h/.config/p/f"
rm "$h/.local/bin/x"
rm "$h/.config/deep/er/b"; ln -s /dev/null "$h/.config/deep/er/b"
rm "$h/.config/deep/er/sub/c"; mkdir "$h/.config/deep/er/sub/c"
chmod 000 "$h/.config/bash/zanmarchy/editor.bash"
printf 'more\n' >"$h/.config/hypr/zanmarchy/added"
before=$(snapshot)
ap verify
check "verify: exits non-zero when something differs" 1 "$rc"
for want in 'changed     ~/.config/p/f' 'missing     ~/.local/bin/x' 'not-a-file  ~/.config/deep/er/b' \
  'not-a-file  ~/.config/deep/er/sub/c' 'unreadable  ~/.config/bash/zanmarchy/editor.bash' 'changed     ~/.config/hypr/zanmarchy'; do
  check "verify: names $want" 1 "$(grep -cxF "$want" <<<"$out")"
done
check "verify: and still writes nothing" "$before" "$(snapshot)"
ap verify --json
check "verify --json: the errors name them" "1 False 6" "$rc $(json 'd["ok"], len(d["errors"])' | tr -d "(),'")"
rm -r "${h:?}/.config/hypr/zanmarchy"; printf 'x\n' >"$h/.config/hypr/zanmarchy"
ap verify
check "verify: a file where the folder was" 1 "$(grep -cxF 'not-a-file  ~/.config/hypr/zanmarchy' <<<"$out")"

rm -rf "${h:?}"; cp -a "$work/first" "$h"
: >"$(newest)/undoing"
ap verify
check "verify: an undo that was cut short is reported" "1 1" "$rc $(grep -c '^unfinished' <<<"$out")"
rm "$(newest)/undoing" "$(newest)/done"
ap verify
check "verify: so is an apply that was cut short" "1 1" "$rc $(grep -c '^unfinished' <<<"$out")"

cp "$state/journal" "$work/journal"
printf '%064d  -  ~/.ssh/id\n' 0 >>"$state/journal"
ap verify
check "verify: a journal naming a secret is refused" "1 1" "$rc $(grep -c 'which apply never writes' <<<"$out")"
printf 'garbage\n' >>"$state/journal"
ap verify
check "verify: a damaged journal is refused" "1 1" "$rc $(grep -c 'not understood' <<<"$out")"
ap ZANMARCHY_REPO="$work/nowhere" verify
check "verify: without the never-manage list it refuses" "1 1" "$rc $(grep -c 'never-manage list' <<<"$out")"

rm -rf "${h:?}"; cp -a "$work/first" "$h"
run=$(newest)
rb
check "rollback: succeeds" "0 1" "$rc $(grep -c "^Undone: run ${run##*/}" <<<"$out")"
check "apply then rollback: the tree is as it was" "$start" "$(tree "$h")"
check "rollback: notes itself in the journal" 1 "$(grep -cx "# rollback ${run##*/}" "$state/journal")"
check "rollback: login-guard's files are still there and enabled" "guard unit" \
  "$(cat "$h/.local/bin/login-guard" "$h/.config/systemd/user/timers.target.wants/login-guard.timer" | xargs)"
before=$(whole)
rb
check "rollback again: nothing left, and nothing changes" "1 1 same" "$rc $(grep -c 'no apply to roll back' <<<"$out") $(same "$before")"
ap verify
check "verify after a rollback: the journal describes the PC" 0 "$rc"

# --- two runs, an edit between
new_home; ap apply --profile laptop
printf 'v2\n' >"$work/repo/files/f"; printf 'run2\n' >"$work/repo/files/x"; printf -- '-- init 2\n' >"$work/repo/files/init.lua"
git -C "$work/repo" add -A
ap apply --profile laptop
cp -a "$h" "$work/second"
printf 'mine\n' >>"$h/.local/bin/x"
rb --json
check "rollback --json: a file edited since is kept and named" "1 False True" \
  "$rc $(json 'd["ok"], d["data"]["finished"]' | tr -d "(),'")"
has "... in data.kept" "~/.local/bin/x: edited since apply wrote it. The old one is" "$(json 'd["data"]["kept"]')"
check "... it keeps the edit, and the rest goes back" "run2 mine v1 -- init 1" \
  "$(cat "$h/.local/bin/x" "$h/.config/p/f" "$h/.config/hypr/zanmarchy/init.lua" | xargs)"
rb
check "the next rollback undoes the run before, and still keeps the edit" "1 mine absent" \
  "$rc $(tail -n1 "$h/.local/bin/x") $([[ -e $h/.config/p/f ]] && echo present || echo absent)"

# --- records and backups that can't be trusted: refuse, and change nothing
printf 'v1\n' >"$work/repo/files/f"; printf 'run\n' >"$work/repo/files/x"; printf -- '-- init 1\n' >"$work/repo/files/init.lua"
git -C "$work/repo" add -A
# refuses NAME REASON DAMAGE: after DAMAGE to the home $base, rollback gives that reason and
# changes nothing.
base=second
refuses() {
  rm -rf "${h:?}"; cp -a "$work/$base" "$h"
  run=$(newest)
  eval "$3"
  local before; before=$(whole)
  rb
  check "rollback refuses $1" "1 reason same" \
    "$rc $([[ $out == *"can't be rolled back: "*"$2"*'Nothing was changed'* ]] && echo reason || echo "$out") $(same "$before")"
}
# row KIND: the record's first line of that kind, edited by the sed expression.
row() { sed -i "0,/^$1\t/{/^$1\t/$2}" "$run/actions"; }
# moved DEST BACKUP: the record, the journals and the backup all name DEST in place of
# ~/.config/p/f, so only the check of the path itself can notice.
moved() {
  sed -i "s|\t~/.config/p/f\$|\t$1|" "$run/actions"
  sed -i "s|  ~/.config/p/f\$|  $1|" "$state/journal" "$run/journal.before"
  mkdir -p "$(dirname "$run/files/$2")" && mv "$run/files/.config/p/f" "$run/files/$2"
}
untrusted="a line that can't be trusted"
refuses "a missing record" "actions is missing" 'rm "$run/actions"'
refuses "a record with another header" "is not a record apply understands" 'sed -i 1s/1/2/ "$run/actions"'
refuses "a record of another run" "is not a record apply understands" 'sed -i "2s/^# run /# run x/" "$run/actions"'
refuses "a half-written record" "the record is half written" 'truncate -s -5 "$run/actions"'
refuses "a record that lost a line" "there is a backup of ~/.local/bin/x" 'sed -i "/\t~\/.local\/bin\/x$/d" "$run/actions"'
refuses "a destination with .." "$untrusted" 'moved "~/.config/../../out" .config/../../out'
refuses "a destination outside HOME" "$untrusted" 'moved /etc/x etc/x'
refuses "a destination on the never-manage list" "$untrusted" 'moved "~/.ssh/config" .ssh/config'
refuses "a destination in the private folder" "$untrusted" 'moved "~/.config/zanmarchy/values" .config/zanmarchy/values'
refuses "a line with an empty field" "$untrusted" 'row update "s|\t|\t\t|"'
refuses "an unknown kind of step" "$untrusted" 'row update "s|^update|delete|"'
refuses "a hash that is none" "$untrusted" 'row update "s|^update\t[0-9a-f]*|update\tabc|"'
refuses "a mode that is none" "$untrusted" 'sed -i "s|\t0755\t|\t4755\t|" "$run/actions"'
refuses "a missing restore.sh" "restore.sh is missing" 'rm "$run/restore.sh"'
refuses "a restore.sh cut short" "restore.sh or swap.sh is damaged" 'sed -i "\$d" "$run/restore.sh"'
refuses "a restore.sh that does not parse" "restore.sh or swap.sh is damaged" 'sed -i "3a if" "$run/restore.sh"'
refuses "a swap.sh cut short" "restore.sh or swap.sh is damaged" 'sed -i "/^zm_clean_staged()/,\$d" "$run/swap.sh"'
refuses "a linked restore.sh" "restore.sh is missing or not a plain file" 'mv "$run/restore.sh" "$run/real" && ln -s real "$run/restore.sh"'
refuses "a missing backup" "the backup of ~/.config/p/f is" 'rm "$run/files/.config/p/f"'
refuses "a damaged backup" "the backup of ~/.config/p/f is" 'echo x >>"$run/files/.config/p/f"'
refuses "a linked backup" "the backup of ~/.config/p/f is" 'mv "$run/files/.config/p" "$run/aside" && ln -s ../../aside "$run/files/.config/p"'
refuses "a linked files folder" "files/ is missing or a link" 'mv "$run/files" "$run/aside" && ln -s aside "$run/files"'
refuses "a backup the record does not name" "there is a backup of ~/stray" 'echo x >"$run/files/stray"'
refuses "a missing folder listing" "folder.old is missing" 'rm "$run/folder.old"'
refuses "a damaged folder listing" "folder.new is missing" 'echo x >>"$run/folder.new"'
refuses "a folder listing that leads out" "folder.old leads out of the folder" \
  'was=$(sha "$run/folder.old"); printf "%064d\t644\t../out\n" 0 >>"$run/folder.old"; sed -i "s|\t$was\t|\t$(sha "$run/folder.old")\t|" "$run/actions"'
refuses "a missing backup of a file in the folder" "the backup of ~/.config/hypr/zanmarchy/init.lua" 'rm "$run/files/.config/hypr/zanmarchy/init.lua"'
refuses "a folder that was private only earlier" "the backup of ~/.config/hypr/zanmarchy/init.lua" \
  'sed -i -e "s|  private  ~/.config/hypr/zanmarchy\$|  -  ~/.config/hypr/zanmarchy|" -e "1a $(printf %064d 0)  private  ~/.config/hypr/zanmarchy" "$state/journal" "$run/journal.before"; cp "$h/.config/hypr/zanmarchy/r.lua" "$run/files/.config/hypr/zanmarchy/r.lua"; runs=("$state"/backups/*); rm "${runs[0]}/folder.new" "$run/files/.config/hypr/zanmarchy/init.lua"'
refuses "a private folder whose list is gone" "folder.private is missing" 'runs=("$state"/backups/*); rm "${runs[0]}/folder.private"'
refuses "a missing journal" "the journal is missing" 'rm "$state/journal"'
refuses "a damaged journal" "not understood" 'echo garbage >>"$state/journal"'
refuses "a journal that lost its earlier runs" "journal.before is missing or damaged" 'sed -i "2,/^# run ${run##*/} /{/^# run ${run##*/} /!d}" "$state/journal"'
refuses "a missing journal.before" "journal.before is missing or damaged" \
  'cp "$h/.config/hypr/zanmarchy/r.lua" "$run/files/.config/hypr/zanmarchy/r.lua"; rm "$run/journal.before"'
refuses "a half-written journal.before" "journal.before is missing or damaged" 'sed -i "\$d" "$run/journal.before"'
refuses "a damaged journal.before of a run cut short" "journal.before is missing or damaged" \
  'cp "$run/journal.before" "$state/journal"; rm "$run/done"; sed -i "\$d" "$run/journal.before"'
refuses "a journal naming what the record does not" "and the record does not" 'printf "%064d  -  ~/.config/other\n" 0 >>"$state/journal"'
refuses "a newer run whose record is gone" "the record of the newer run" 'mv "$run" "$state/gone"'
refuses "a newer run folder without a record, taking no older one instead" "actions is missing" 'mkdir "$state/backups/99990101T000000Z"'
refuses "a run that is a link" "it is not a folder" 'mv "$run" "$state/moved" && ln -s ../moved "$run"'
# Simulate the old script accepting any mode. Keep multiline conditions valid.
refuses "a new mode that an old restore.sh would undo" "too old to keep it" 'sed -i "s/zm_mode_was/true/g" "$run/restore.sh"; chmod 0600 "$h/.config/p/f"'
base=first
refuses "a damaged listing of a folder apply created" "folder.new is missing" 'echo x >>"$run/folder.new"'
refuses "a first run whose journal is gone" "the journal is missing" 'rm "$state/journal"'

# Apply runs, and so does rollback, only in the user's own home folder.
rm -rf "${h:?}"; cp -a "$work/first" "$h"
before=$(whole)
ap HOME="$fake/tmp" rollback
check "rollback: another HOME is refused" "1 1 same" "$rc $(grep -c "but this user's home folder is" <<<"$out") $(same "$before")"

# A looser mode is a difference. A stricter one, which apply would keep, is only named.
chmod 0666 "$h/.config/p/f"
ap verify
check "verify: a looser mode is a difference" "1 1" "$rc $(grep -cxF 'mode        ~/.config/p/f' <<<"$out")"
chmod 0400 "$h/.config/p/f"
ap verify
check "verify: so is one apply would not keep" "1 1" "$rc $(grep -cxF 'mode        ~/.config/p/f' <<<"$out")"
chmod 0600 "$h/.config/p/f"
ap verify
check "verify: a stricter mode is named, and exits zero" "0 1 1" \
  "$rc $(grep -cxF 'kept stricter  ~/.config/p/f' <<<"$out") $(grep -c '1 kept stricter, 0 differ' <<<"$out")"
ap verify --json
check "verify --json: the same" "0 True ['kept-stricter'] []" \
  "$rc $(json 'd["ok"], [f["status"] for f in d["data"]["files"] if f["destination"] == "~/.config/p/f"], d["errors"]' | tr -d '()' | sed "s/,//g")"
rb
check "rollback: a file with a new mode is kept and named" "1 600 1" \
  "$rc $(stat -c %a "$h/.config/p/f") $(grep -c '^kept  ~/.config/p/f: its mode was changed' <<<"$out")"
rm -rf "${h:?}"; cp -a "$work/first" "$h"
sed -i 's/\t0644\t/\t-\t/' "$(newest)/actions"
ap verify
check "verify: a file whose record holds no mode says so" "1 1" "$rc $(grep -c '^no-mode     ~/.config/p/f  (no record' <<<"$out")"
rm -rf "${h:?}"; cp -a "$work/first" "$h"
mv "$h/.config/deep" "$h/.config/aside" && ln -s aside "$h/.config/deep"
ap verify
check "verify: a link above a file" "1 1" "$rc $(grep -cxF 'not-a-file  ~/.config/deep/er/b' <<<"$out")"
rm -rf "${h:?}"; cp -a "$work/first" "$h"
rm "$state/journal" "$(newest)/done"
ap verify
check "verify: a first apply cut before its journal is named" "1 1" "$rc $(grep -c "Cut short: the run" <<<"$out")"

# A reader that goes away must not stop the undo.
rm -rf "${h:?}"; cp -a "$work/first" "$h"
run=$(newest) line=()
zm_line ZANMARCHY_REPO="$work/repo" rollback
"${line[@]}" 2>&1 | true
check "rollback: a closed pipe does not stop it" present "$([[ -e $run/restored ]] && echo present || echo absent)"

# An apply that stopped partway: some steps were never taken.
rm -rf "${h:?}"; cp -a "$work/first" "$h"
start=$(tree "$h")
printf 'v2\n' >"$work/repo/files/f"; printf 'run2\n' >"$work/repo/files/x"; git -C "$work/repo" add -A
printf '#!/bin/bash\n[[ $* != */bin/x ]] || exit 1\nexec /usr/bin/mv "$@"\n' >"$work/bin/mv"; chmod +x "$work/bin/mv"
ap apply --profile laptop
rm "$work/bin/mv"
check "rollback tests: the apply stopped with f in place and x not" "1 v2 run" "$rc $(cat "$h/.config/p/f" "$h/.local/bin/x" | xargs)"
rb
check "rollback: a partly done apply is undone" "0 same" "$rc $([[ $(tree "$h") == "$start" ]] && echo same || echo changed)"
printf 'v1\n' >"$work/repo/files/f"; printf 'run\n' >"$work/repo/files/x"; git -C "$work/repo" add -A

rm -rf "${h:?}"; cp -a "$work/second" "$h"
before=$(whole)
ap ZANMARCHY_REPO="$work/nowhere" rollback
check "rollback: without the never-manage list it refuses" "1 1 same" "$rc $(grep -c 'never-manage list' <<<"$out") $(same "$before")"
sandboxed env -i HOME="$h" PATH="$work/bin:/usr/bin" ZANMARCHY_REPO="$work/repo" bash -c \
  'exec 8>>"$HOME/.local/state/zanmarchy/lock"; flock -n 8; "$1/bin/zanmarchy" rollback' bash "$REPO" >"$work/out" 2>&1
check "rollback: refuses while apply holds the lock" "1 1 same" "$? $(grep -c 'is running' "$work/out") $(same "$before")"
check "rollback tests: apply kept no copy of the private file in the folder" absent \
  "$([[ -e $(newest)/files/.config/hypr/zanmarchy/r.lua ]] && echo present || echo absent)"
rb
check "rollback: a private file of the folder needs no backup" 0 "$rc"

# --- cut short
rm -rf "${h:?}"; cp -a "$work/second" "$h"
# As a kill leaves apply before its journal and its mark.
cp "$(newest)/journal.before" "$state/journal"; rm "$(newest)/done"
rb
check "rollback: undoes an apply that was cut short" "0 v1" "$rc $(<"$h/.config/p/f")"

rm -rf "${h:?}"; cp -a "$work/second" "$h"
# A mv that fails once the file f is to go back.
printf '#!/bin/bash\n[[ $* != */p/f ]] || exit 1\nexec /usr/bin/mv "$@"\n' >"$work/bin/mv"; chmod +x "$work/bin/mv"
run=$(newest)
rb
rm "$work/bin/mv"
check "rollback: stopped halfway, it says so and leaves no mark or note" "1 absent 0" \
  "$rc $([[ -e $run/restored ]] && echo present || echo absent) $(grep -c '^# rollback' "$state/journal")"
ap verify
check "... verify reports it" "1 1" "$rc $(grep -c '^unfinished' <<<"$out")"
rb
check "... and running rollback again finishes it" "0 v1 run present" \
  "$rc $(cat "$h/.config/p/f" "$h/.local/bin/x" | xargs) $([[ -e $run/restored ]] && echo present)"

# The note can't be written: the files are back, and it says what is missing.
new_home; start=$(tree "$h")
ap apply --profile laptop
mkdir "$state/journal.new"
rb
check "rollback: a journal note that fails is reported, the files are back" "1 1 same" \
  "$rc $(grep -c 'could not note it' <<<"$out") $([[ $(tree "$h") == "$start" ]] && echo same || echo changed)"

# --- a run that only creates files needs no backup, but still its files/ folder
new_home; rm "$h/.bashrc" "$h/.config/hypr/hyprland.lua"
ap apply --profile laptop
rm -r "$(newest)/files"; before=$(whole)
rb
check "rollback refuses a missing files folder" "1 1 same" \
  "$rc $(grep -c "files/ is missing or a link" <<<"$out") $(same "$before")"

# --- a first apply that replaced a link and then wrote no file left no journal
new_home
mkdir -p "$h/dotfiles/p"; printf 'own\n' >"$h/dotfiles/p/own"
ln -s ../dotfiles/p "$h/.config/p"
start=$(tree "$h")
printf '#!/bin/bash\nexit 1\n' >"$work/bin/ln"; chmod +x "$work/bin/ln"
# No ln, so no new file lands; a desktop has no Hyprland folder to land either.
ap apply --profile desktop --replace-links
rm "$work/bin/ln"
run=$(newest)
check "rollback tests: the apply replaced the link, closed its run and left no journal" "1 real done absent" \
  "$rc $([[ -d $h/.config/p && ! -L $h/.config/p ]] && echo real) $([[ -e $run/done ]] && echo done) $([[ -e $state/journal ]] && echo present || echo absent)"
rb
check "rollback: and that run is undone, not refused" "0 same" \
  "$rc $([[ $(tree "$h" | grep -vF ".zanmarchy-${run##*/}") == "$start" ]] && echo same || echo changed)"

# --- a folder that was a link into ~/dotfiles
new_home
mkdir -p "$h/dotfiles/p"; printf 'v1\n' >"$h/dotfiles/p/f"; printf 'own\n' >"$h/dotfiles/p/own"
ln -s ../dotfiles/p "$h/.config/p"
dots=$(tree "$h/dotfiles") start=$(tree "$h")
ap apply --profile laptop --replace-links
check "rollback: the linked folder was replaced" "0 real" "$rc $([[ -d $h/.config/p && ! -L $h/.config/p ]] && echo real)"
run=$(newest)
rb
check "rollback: the link into the dotfiles is back" "0 ../dotfiles/p" "$rc $(readlink "$h/.config/p")"
check "... the tree is as it was, beside the real folder that is kept" "$start" \
  "$(tree "$h" | grep -vF ".zanmarchy-${run##*/}")"
check "... and the dotfiles were not touched" "$dots" "$(tree "$h/dotfiles")"
ap apply --profile laptop --replace-links
run=$(newest)
printf 'mine\n' >>"$h/.config/p/own"
rb
check "rollback: an edit in a folder that was a link is in the saved folder" "0 own mine own" \
  "$rc $(cat "$h/.config/p.zanmarchy-${run##*/}/own" | xargs) $(cat "$h/.config/p/own")"

# --- seeds: rollback and verify leave the owner's choices
manifest base \
  "seed | files/f | ~/.config/s/made one  | 0644 | copy | all" \
  "seed | files/f | ~/.config/s/there one | 0644 | copy | all" \
  "own  | files/x | ~/.local/bin/x        | 0755 | copy | all"
made=$h/'.config/s/made one' there=$h/'.config/s/there one'
# A home where apply wrote "made one" and found "there one".
seed_home() { new_home; mkdir -p "$h/.config/s"; printf 'mine\n' >"$there"; ap apply --profile laptop; }
# What is at each of the two.
seeds() { local file got=''; for file in "$made" "$there"; do got+="$([[ -e $file ]] && cat "$file" || echo absent) "; done; echo "$got"; }

seed_home
ap verify
check "seeds: verify is clean after apply" "0 1" "$rc $(grep -c ', 0 differ' <<<"$out")"
rb
check "seeds: rollback removes the one apply wrote, not the one it found" "0 absent mine " "$rc $(seeds)"
ap apply --profile laptop
check "seeds: ... and the next apply writes it again" "0 v1 mine " "$rc $(seeds)"

seed_home; printf 'edited\n' >"$made"; printf 'edited too\n' >"$there"
ap verify
check "seeds: verify names an edited seed, and it is no fault" "0 1 1" \
  "$rc $(grep -cxF 'yours       ~/.config/s/made one' <<<"$out") $(grep -c ', 1 yours, 0 differ' <<<"$out")"
rb
check "seeds: rollback keeps an edited seed, and says so" "1 1 edited edited too " \
  "$rc $(grep -c '^kept  ~/.config/s/made one: edited' <<<"$out") $(seeds)"

seed_home; rm "$made" "$there"
ap verify
check "seeds: a removed seed is no fault" 0 "$rc"
ap verify --json
check "seeds: ... also in JSON" "0 True ['yours'] []" \
  "$rc $(json 'd["ok"], [f["status"] for f in d["data"]["files"] if f["destination"] == "~/.config/s/made one"], d["errors"]' | tr -d '()' | sed "s/,//g")"
rb
check "seeds: rollback with removed seeds succeeds" "0 absent absent " "$rc $(seeds)"
ap apply --profile laptop
check "seeds: ... and the next apply brings neither back" "0 absent absent " "$rc $(seeds)"
ap verify
check "seeds: ... verify is clean then" 0 "$rc"

# The run that first knew of the seeds is rolled back after a later one.
seed_home; rm "$made" "$there"
manifest base \
  "seed | files/f | ~/.config/s/made one  | 0644 | copy | all" \
  "seed | files/f | ~/.config/s/there one | 0644 | copy | all" \
  "own  | files/x | ~/.local/bin/x        | 0700 | copy | all"
ap apply --profile laptop
rb
first_rc=$rc
rb
check "seeds: two rollbacks in a row succeed" "0 0" "$first_rc $rc"
ap apply --profile laptop
check "seeds: ... and nothing removed comes back" "0 absent absent " "$rc $(seeds)"
manifest base \
  "seed | files/f | ~/.config/s/made one  | 0644 | copy | all" \
  "seed | files/f | ~/.config/s/there one | 0644 | copy | all" \
  "own  | files/x | ~/.local/bin/x        | 0755 | copy | all"

# The undo stops after it has taken the files away, before it puts the journal back.
seed_home; rm "$there"
printf '#!/bin/bash\n[[ $* != "-- "*/zanmarchy/journal ]] || exit 1\nexec /usr/bin/rm "$@"\n' >"$work/bin/rm"; chmod +x "$work/bin/rm"
rb
/usr/bin/rm "$work/bin/rm"
check "seeds: a rollback stopped halfway says so" "1 1" "$rc $(grep -c 'This is not finished' <<<"$err")"
rb
check "seeds: ... and finishes when run again" 0 "$rc"
ap apply --profile laptop
check "seeds: ... then only the one the owner removed stays away" "0 v1 absent " "$rc $(seeds)"

# An apply that stops before it has written a seed must not take it for removed.
new_home; mkdir -p "$h/.config/s"
# The first seed is put in place, so the run is journaled and not thrown away.
printf '#!/bin/bash\n[[ ${!#} != */"there one" ]] || exit 1\nexec /usr/bin/ln "$@"\n' >"$work/bin/ln"; chmod +x "$work/bin/ln"
ap apply --profile laptop
rm "$work/bin/ln"
check "seeds: an apply that stopped wrote only the first" "1 v1 absent " "$rc $(seeds)"
ap apply --profile laptop
check "seeds: ... and the next apply writes the other" "0 v1 v1 " "$rc $(seeds)"

# A journal from before seeds were noted.
seed_home; sed -i '/^# seed /d' "$state/journal"; rm "$made"
ap apply --profile laptop
ap verify
check "seeds: one journaled without a note is noted, and stays removed" "0 absent mine " "$rc $(seeds)"

# A file that stops being a seed is checked again.
seed_home
manifest base "own | files/f | ~/.config/s/made one | 0600 | copy | all"
ap apply --profile laptop
printf 'edited\n' >"$made"
ap verify
check "seeds: one that became an own file is a difference when edited" "1 1" \
  "$rc $(grep -cxF 'changed     ~/.config/s/made one' <<<"$out")"

# A seed that becomes an own file with the same content is checked again too.
manifest base "seed | files/f | ~/.config/s/made one | 0644 | copy | all"
seed_home
manifest base "own | files/f | ~/.config/s/made one | 0644 | copy | all"
ap apply --profile laptop
printf 'edited\n' >"$made"
ap verify
check "seeds: ... also when its content did not change" "1 1" \
  "$rc $(grep -cxF 'changed     ~/.config/s/made one' <<<"$out")"

# A rollback that is stopped at any step after its first "# removed" note is finished by
# running it again. faulted_rollback AT: one rollback, killed at the AT-th writing command.
faulted_rollback() {
  local -a line
  zm_line ZANMARCHY_REPO="$work/repo" PATH="$work/faults:$work/bin:/usr/bin" FAULT_COUNT="$fake/tmp/count" FAULT_AT="$1" FAULT_MODE=cut rollback
  cut_short "${line[@]}"
}
# What has to be the same in the end: the files, and the journal's notes of removals.
ended() {
  tree "$h"
  grep -v '^# rollback ' "$state/journal" | sed 's/^# run .*/# run/'
  [[ -e $(newest)/restored ]] && echo restored
}
manifest base \
  "seed | files/f | ~/.config/s/made one  | 0644 | copy | all" \
  "seed | files/f | ~/.config/s/there one | 0644 | copy | all" \
  "own  | files/x | ~/.local/bin/x        | 0755 | copy | all"
for start in first second; do
  seed_home
  if [[ $start == second ]]; then printf 'run 2\n' >"$work/repo/files/x"; git -C "$work/repo" add -A; ap apply --profile laptop; fi
  rm "$made" "$there"
  save_home removed
  reset_home removed; faulted_rollback 0
  want=$(ended)
  # The notes are synced just before the journal note of the command itself.
  from=$(grep -nE '^sync -- .*/journal\.new$' "$fake/tmp/count" | tail -n2 | head -n1 | cut -d: -f1)
  to=$(wc -l <"$fake/tmp/count") bad=''
  for ((at = from; at <= to; at++)); do
    reset_home removed; faulted_rollback "$at"
    reached=$([[ -e $fake/tmp/count.reached ]] && echo yes)
    # Once it is marked as undone, another rollback would undo the run before.
    rc=0
    [[ -e $(newest)/restored ]] || rb
    [[ $reached == yes && $rc == 0 && $(ended) == "$want" ]] || bad+=" $at"
  done
  check "seeds: a $start run's rollback stopped after its notes is finished by another" "some " \
    "$( ((from > 0 && to > from)) && echo some) $bad"
  # A journal that is damaged besides is still refused.
  reset_home removed; faulted_rollback "$from"
  printf '%064d  -  ~/.config/other\n' 0 >>"$state/journal"
  rb
  check "seeds: ... but not with a damaged journal" 1 "$rc"
done
printf 'run\n' >"$work/repo/files/x"; git -C "$work/repo" add -A

# A note must not end the check of the journal against the record.
manifest base "seed | files/f | ~/.config/s/there one | 0644 | copy | all" "own | files/x | ~/.local/bin/x | 0755 | copy | all"
seed_home
printf '%064d  -  ~/.config/other\n' 0 >>"$state/journal"
before=$(whole)
rb
check "seeds: rollback refuses a journal naming, after a note, what the record does not" "1 1 same" \
  "$rc $(grep -c 'and the record does not' <<<"$out") $(same "$before")"

rm -rf "${h:?}" "${work:?}/first" "${work:?}/second"
mkdir "$h"
