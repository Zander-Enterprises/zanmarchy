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
# refuses NAME DAMAGE: after DAMAGE to a home with two runs, rollback changes nothing.
refuses() {
  rm -rf "${h:?}"; cp -a "$work/second" "$h"
  run=$(newest)
  eval "$2"
  local before; before=$(whole)
  rb
  check "rollback refuses $1" "1 1 same" "$rc $(grep -c 'Nothing was changed' <<<"$out") $(same "$before")"
}
# row KIND: the record's first line of that kind, edited by the sed expression.
row() { sed -i "0,/^$1\t/{/^$1\t/$2}" "$run/actions"; }
refuses "a missing record" 'rm "$run/actions"'
refuses "a record with another header" 'sed -i 1s/1/2/ "$run/actions"'
refuses "a record of another run" 'sed -i "2s/^# run /# run x/" "$run/actions"'
refuses "a half-written record" 'truncate -s -5 "$run/actions"'
refuses "a record that lost a line" 'sed -i "/\t~\/.local\/bin\/x$/d" "$run/actions"'
refuses "a destination with .." 'row update "s|~/.*|~/.config/../../out|"'
refuses "a destination outside HOME" 'row update "s|~/.*|/etc/x|"'
refuses "a destination on the never-manage list" 'row update "s|~/.*|~/.ssh/config|"'
refuses "a destination in the private folder" 'row update "s|~/.*|~/.config/zanmarchy/values|"'
refuses "a line with a field too many" 'row update "s|\$|\textra|"'
refuses "an unknown kind of step" 'row update "s|^update|delete|"'
refuses "a hash that is none" 'row update "s|^update\t[0-9a-f]*|update\tabc|"'
refuses "a mode that is none" 'sed -i "s|\t0755\t|\t4755\t|" "$run/actions"'
refuses "a missing restore.sh" 'rm "$run/restore.sh"'
refuses "a restore.sh cut short" 'sed -i "\$d" "$run/restore.sh"'
refuses "a restore.sh that does not parse" 'sed -i "3a if" "$run/restore.sh"'
refuses "a swap.sh cut short" 'sed -i "/^zm_clean_staged()/,\$d" "$run/swap.sh"'
refuses "a linked restore.sh" 'mv "$run/restore.sh" "$run/real" && ln -s real "$run/restore.sh"'
refuses "a missing backup" 'rm "$run/files/.config/p/f"'
refuses "a damaged backup" 'echo x >>"$run/files/.config/p/f"'
refuses "a linked backup" 'mv "$run/files/.config/p" "$run/aside" && ln -s ../../aside "$run/files/.config/p"'
refuses "a missing files folder" 'rm -r "${run:?}/files"'
refuses "a backup the record does not name" 'echo x >"$run/files/stray"'
refuses "a missing folder listing" 'rm "$run/folder.old"'
refuses "a damaged folder listing" 'echo x >>"$run/folder.new"'
refuses "a missing backup of a file in the folder" 'rm "$run/files/.config/hypr/zanmarchy/init.lua"'
refuses "a missing journal" 'rm "$state/journal"'
refuses "a damaged journal" 'echo garbage >>"$state/journal"'
refuses "a journal that lost its earlier runs" 'sed -i "2,/^# run ${run##*/} /{/^# run ${run##*/} /!d}" "$state/journal"'
refuses "a missing journal.before" 'rm "$run/journal.before"'
refuses "a half-written journal.before" 'sed -i "\$d" "$run/journal.before"'
refuses "a journal naming what the record does not" 'printf "%064d  -  ~/.config/other\n" 0 >>"$state/journal"'
refuses "a newer run whose record is gone" 'mv "$run" "$state/gone"'
refuses "a newer run folder without a record, taking no older one instead" 'mkdir "$state/backups/99990101T000000Z"'
refuses "a run that is a link" 'mv "$run" "$state/moved" && ln -s ../moved "$run"'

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

rm -rf "${h:?}" "${work:?}/first" "${work:?}/second"
mkdir "$h"
