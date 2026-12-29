# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# A failure and a kill at every command with which `zanmarchy apply` and its undo write.
# Sourced by tests/apply after tests/apply-writes.sh, whose helpers it uses.
pidns_require || exit 1

# --- a failure and a kill at every command that writes
# Stand-ins for the tools apply and undo write with. They log their calls, a line each; at
# call FAULT_AT they say that it was reached and then fail, or (cp) cut the copy, or one file
# in a copied folder, in half and say it went well, or wait for the test to kill the run
# (cut_short). They signal nothing, and the wait ends by itself.
mkdir -p "$work/faults"
cat >"$work/faults/tool" <<'TOOL'
#!/bin/bash
echo "${0##*/} $*" >>"$FAULT_COUNT"
if [[ $(/usr/bin/wc -l <"$FAULT_COUNT") == "${FAULT_AT:-0}" ]]; then
  : >"$FAULT_COUNT.reached"
  case $FAULT_MODE in
    fail) exit 1 ;;
    cut) /usr/bin/sleep 20; exit 1 ;;
    short)
      /usr/bin/cp "$@" || exit
      file=$(/usr/bin/find "${*: -1}" -type f -size +0 -print -quit)
      if [[ -n $file ]]; then
        /usr/bin/truncate -s "$(($(/usr/bin/stat -c %s "$file") / 2))" "$file"
      else
        /usr/bin/rm "$FAULT_COUNT.reached" # nothing to cut, so the test says so
      fi
      exit 0
      ;;
  esac
fi
exec "/usr/bin/${0##*/}" "$@"
TOOL
chmod +x "$work/faults/tool"
for tool in cp mv ln mkdir rm rmdir chmod sync; do ln -s tool "$work/faults/$tool"; done

# Three homes to start from, which together have every kind of step in them:
#   update   ~/.config/hypr is a link into ~/dotfiles, the marked line is there and loads a
#            folder in which two files change and one is new
#   fresh    none of Zanmarchy's files is there, and no marked line
#   noinit   the marked line loads a folder that lacks init.lua
source "$REPO/lib/zanmarchy/swap.sh"
zl=$h/.config/hypr/zanmarchy
# The hash of the folder in HOME, or in another saved home.
folder() { if [[ -d ${1:-$h}/.config/hypr/zanmarchy ]]; then zm_folder_hash "${1:-$h}/.config/hypr/zanmarchy"; else echo none; fi; }
line_is() { grep -qxF -- "$hypr_line" "$h/.config/hypr/hyprland.lua" && echo in || echo out; }
# save_home NAME, and reset_home NAME: HOME is a fresh copy of it.
mkdir "$work/saved"
save_home() {
  local name=$1
  rm -rf "${work:?}/saved/${name:?}"
  cp -a "$h" "$work/saved/$name"
}
reset_home() { rm -rf "${h:?}"; cp -a "$work/saved/$1" "$h"; rm -f "$fake/tmp/count" "$fake/tmp/count.reached"; }
mkrepo
for n in init a b; do printf -- '-- %s new\n' "$n" >"$work/repo/files/$n.lua"; done
printf 'new\n' >"$work/repo/files/u"; printf 'tool\n' >"$work/repo/files/t"; printf '# editor\n' >"$work/repo/files/editor.bash"
git -C "$work/repo" add -A
manifest base \
  "own | files/init.lua    | ~/.config/hypr/zanmarchy/init.lua    | 0644 | copy | all" \
  "own | files/a.lua       | ~/.config/hypr/zanmarchy/a.lua       | 0644 | copy | all" \
  "own | files/b.lua       | ~/.config/hypr/zanmarchy/b.lua       | 0644 | copy | all" \
  "own | files/u           | ~/.config/p/u                        | 0644 | copy | all" \
  "own | files/t           | ~/.local/bin/t                       | 0755 | copy | all" \
  "own | files/editor.bash | ~/.config/bash/zanmarchy/editor.bash | 0644 | copy | all"
clear_home
mkdir -p "$h/dotfiles/.config/hypr/zanmarchy" "$h/dotfiles/.local/bin" "$h/.local/bin" "$h/.config/p" "$state"
printf '%s\n%s\nrequire("hypr.monitors")\n' 'require("default.hypr.omarchy")' "$hypr_line" >"$h/dotfiles/.config/hypr/hyprland.lua"
for n in init a; do printf -- '-- %s old\n' "$n" >"$h/dotfiles/.config/hypr/zanmarchy/$n.lua"; done
printf 'mon\n' >"$h/dotfiles/.config/hypr/monitors.lua"
printf 'old\n' >"$h/.config/p/u"; printf 'tool\n' >"$h/dotfiles/.local/bin/t"; chmod 0755 "$h/dotfiles/.local/bin/t"
printf '%s\n' "$bash_anchor" >"$h/.bashrc"
ln -s "$h/dotfiles/.config/hypr" "$h/.config/hypr"; ln -s "$h/dotfiles/.local/bin/t" "$h/.local/bin/t"
printf '# zanmarchy journal 1\n# run 20260101T000000Z omarchy 9.9.9 profile laptop\n%s  -  ~/.config/hypr/zanmarchy\n%s  -  ~/.config/hypr/hyprland.lua\n%s  -  ~/.config/p/u\n' \
  "$(folder)" "$(sha "$h/.config/hypr/hyprland.lua")" "$(sha "$h/.config/p/u")" >"$state/journal"
chmod 0700 "$state"
save_home update
# The same without the links, and with the files in place.
rm "$h/.config/hypr" "$h/.local/bin/t"
cp -a "$h/dotfiles/.config/hypr" "$h/.config/hypr"
rm -r "${h:?}/dotfiles"
rm "$zl/init.lua"
save_home noinit
clear_home
mkdir "$h/.config/hypr"
printf '%s\nrequire("hypr.monitors")\n' 'require("default.hypr.omarchy")' >"$h/.config/hypr/hyprland.lua"
printf 'mon\n' >"$h/.config/hypr/monitors.lua"
printf '%s\n' "$bash_anchor" >"$h/.bashrc"
save_home fresh

# cut_short COMMAND...: starts it, waits until a stand-in says its call was reached, and
# kills it. COMMAND is bwrap itself, so the PID is this shell's own child, and with it goes
# everything in the sandbox at once, as in a power cut. Returns once the sandbox is empty.
cut_short() {
  local run i before
  before=$(pidns_others)
  "$@" >"$work/out" 2>"$work/err" &
  run=$!
  for ((i = 0; i < 500; i++)); do
    [[ -e $fake/tmp/count.reached ]] && break
    child_ok "$run" || break
    sleep 0.02
  done
  pid_ok "$run" && child_ok "$run" && kill -KILL "$run"
  wait "$run" 2>/dev/null
  rc=$? out=$(<"$work/out") err=$(<"$work/err")
  for ((i = 0; i < 250; i++)); do [[ $(pidns_others) == "$before" ]] && break; sleep 0.02; done
  [[ $(pidns_others) == "$before" ]] || { echo "FAIL  the sandbox outlived its kill"; exit 1; }
}
# faulty apply|undo|putback AT MODE: one run with a fault in it.
faulty() {
  local -a line faults=(PATH="$work/faults:$work/bin:/usr/bin" FAULT_COUNT="$fake/tmp/count" FAULT_AT="$2" FAULT_MODE="$3")
  if [[ $1 == apply ]]; then
    zm_line ZANMARCHY_REPO="$work/repo" "${faults[@]}" apply --profile laptop --replace-links
  else
    line=("${sandbox[@]}" env -i HOME="$h" "${faults[@]}" bash "$(newest)/restore.sh")
    [[ $1 == undo ]] || line+=(--put-back-hyprland)
  fi
  if [[ $3 == cut ]]; then cut_short "${line[@]}"; return; fi
  "${line[@]}" >"$work/out" 2>"$work/err"
  rc=$? out=$(<"$work/out") err=$(<"$work/err")
}

# Prints what a power cut could spoil, from the log of a run of kind $run: a rename in HOME of
# a waiting file or folder that was not synced, or before apply's backup was, and one that was
# not followed by a sync of its folder before the next.
unsynced() {
  local call folder='' src dst backup=0 synced=' ' waiting placed
  while IFS= read -r call; do
    src=${call% *} src=${src##* } dst=${call##* }
    case $call in
      "mv --help") ;; # zm_can_swap asks what mv can do; this renames nothing
      "sync -f -- $state/backups/"*.partial) backup=1 ;;
      "sync -- $state/backups") ((backup == 0)) || backup=2 ;; # after it got its final name
      *" $state/"*) ;; # the other files of apply itself
      "ln -s"*) synced+="$dst " ;; # a waiting link has no content to sync
      "sync -- ${folder:-none}") folder='' ;;
      "sync "*) synced+="$dst " ;;
      "mv "* | "ln "*)
        [[ -z $folder ]] || echo "no sync of $folder before: $call"
        [[ $run != apply || $backup == 2 ]] || echo "no sync of the backup before: $call"
        [[ ${src##*/} != .*.zanmarchy-* || $synced == *" $src "* ]] || echo "no sync of $src before: $call"
        # What was synced in a waiting folder is in its new place now, and the old folder, or
        # the old link, has the waiting name.
        waiting=" $src/" placed=" $dst/"
        [[ $call != *" --exchange "* ]] || synced=${synced//"$waiting"/"$placed"}"$src "
        folder=${dst%/*}
        ;;
    esac
  done <"$fake/tmp/count"
  [[ -z $folder ]] || echo "no sync of $folder at the end"
}
# True if the run stopped with an error, or if CALL, the command that went wrong, is one of
# the clean-up commands that may fail: a folder that holds something stays, and a journal.new
# from an earlier run is written over.
stopped() {
  case "$run $call" in
    "apply rmdir "* | "undo rmdir "* | "apply rm -f -- $state/journal.new") return 0 ;;
  esac
  ((rc == 1)) && [[ $out$err == *"$([[ $run == apply ]] && echo "zanmarchy apply: " || echo "restore: ")"* ]]
}
# cuts NAME HOME apply|undo|putback changes|keeps MODE NEXT: breaks that run at every command it
# writes with, each time from a fresh copy of the saved HOME, and calls NEXT after each cut.
# NEXT says what is wrong with `wrong`. The uncut run must end well, and it changes the
# Hyprland folder or keeps it. If it changes it, the kills must have come both before and
# after the swap.
wrong() { [[ -z $1 ]] || bad+="$where: $1"$'\n'; }
cuts() {
  local name=$1 saved=$2 run=$3 swaps=$4 mode=$5 next=$6 n call tool tried=0 least=10 bad='' where sides='' before after want=0
  local -a calls
  if [[ -n $only_cuts && $only_cuts != "$([[ $mode == cut ]] && echo cuts || echo others)" ]]; then
    echo "skip  $name: $mode, as this is the run \"$only_cuts\""
    return
  fi
  [[ $run != putback ]] || least=5
  [[ $mode != short ]] || least=1 # only cp is cut
  # An undo that leaves the marked line out says so and exits 1.
  [[ "$run $saved" != "undo noinit-applied" ]] || want=1
  reset_home "$saved"; before=$(folder)
  faulty "$run" 0 none; after=$(folder)
  check "$name: uncut, it ends well, $swaps the folder and syncs between renames" "$want $swaps " \
    "$rc $([[ $before == "$after" ]] && echo keeps || echo changes) $(unsynced)"
  mapfile -t calls <"$fake/tmp/count"
  for ((n = 1; n <= ${#calls[@]}; n++)); do
    call=${calls[n - 1]} tool=${calls[n - 1]%% *}
    [[ $mode != short || $tool == cp ]] || continue
    reset_home "$saved"
    faulty "$run" "$n" "$mode"
    tried=$((tried + 1)) where="at command $n ($call)"
    [[ -e $fake/tmp/count.reached ]] || wrong "it was never reached"
    [[ $mode == cut ]] || stopped || wrong "it didn't stop with an error: exit $rc, $out$err"
    sides+=" $(folder)"
    "$next"
  done
  check "$name: $mode at each of the $tried commands" "enough " "$( ((tried >= least)) && echo enough) $bad"
  [[ $mode != cut || $before == "$after" ]] ||
    check "... with cuts before and after the folder's swap" "both" "$([[ "$sides " == *" $before "* && "$sides " == *" $after "* ]] && echo both)"
}

# The steps of the newest run: kind and mode, and for a marked line its file.
steps() {
  local kind mode dest _
  while IFS=$'\t' read -r kind _ _ mode _ dest; do
    case $kind in
      '#'*) ;;
      line | unline) echo "$kind $dest" ;;
      *) echo "$kind ${mode/#0*/file}" ;;
    esac
  done <"$(newest)/actions"
}
all_steps=''
for from in update fresh noinit; do
  reset_home "$from"; faulty apply 0 none
  check "apply from $from succeeds" 0 "$rc"
  all_steps+=$(steps)$'\n'
  [[ $from != update ]] || check "... and its record has the update of the Hyprland folder" 1 \
    "$(grep -cP '^update\t[0-9a-f]{64}\t[0-9a-f]{64}\tdir\t-\t~/\.config/hypr/zanmarchy$' "$(newest)/actions")"
  save_home "$from-applied"
  undo "$(newest)"; rm -rf "${h:?}"/.config/hypr.zanmarchy-*
  save_home "$from-undone"
  # Only a line that was taken out doesn't come back.
  [[ $from == noinit ]] && cp "$work/saved/noinit/.config/hypr/hyprland.lua" "$h/.config/hypr/hyprland.lua"
  check "... and undo returns the start" "$([[ $from == noinit ]] && echo 1 || echo 0) $(tree "$work/saved/$from")" "$rc $(tree "$h")"
done
check "every kind of step is in these runs" \
  "$(printf '%s\n' 'adopt file' 'create dir' 'create file' 'dir -' 'line ~/.bashrc' 'line ~/.config/hypr/hyprland.lua' 'link dir' 'link file' \
    'unline ~/.config/hypr/hyprland.lua' 'update dir' 'update file')" "$(LC_ALL=C sort -u <<<"$all_steps" | grep .)"
check "the finished folder is the new set, b.lua too" "-- init new -- a new -- b new" \
  "$(cat "$work/saved/update-applied/.config/hypr/zanmarchy/"{init,a,b}.lua | xargs -d '\n')"
finished=$(tree "$work/saved/update-applied")
with_line=$(<"$work/saved/update-applied/.config/hypr/hyprland.lua")

# Prints what is wrong with HOME after a cut in a run from $from; nothing when a login works.
broken() {
  local f now old new
  for f in .config/hypr/hyprland.lua .config/hypr/monitors.lua .config/p/u .local/bin/t .bashrc .config/bash/zanmarchy/editor.bash; do
    now=$(cat "$h/$f" 2>/dev/null || echo none)
    old=$(cat "$work/saved/$from/$f" 2>/dev/null || echo none) new=$(cat "$work/saved/$from-applied/$f" 2>/dev/null || echo none)
    [[ $now == "$old" || $now == "$new" ]] || echo "$f is neither old nor new"
    # It changed, so the complete backup is there.
    [[ $now == "$old" || $old == none || $(cat "$state"/backups/*Z/files/"$f" 2>/dev/null) == "$old" ]] || echo "$f changed without a backup"
  done
  [[ $(folder) == @("$(folder "$work/saved/$from")"|"$(folder "$work/saved/$from-applied")") ]] || echo "the folder is neither old nor new"
  if [[ $(line_is) == in && ! -f $zl/init.lua ]]; then
    # In noinit it did before the run too. Until a run has taken it out, plan has to say so.
    [[ $from == noinit ]] && ap plan --profile laptop --replace-links --json &&
      [[ $(json 'd["data"]["line"]["outcome"], d["data"]["line"]["reason"]') == "('remove', 'it loads ~/.config/hypr/zanmarchy/init.lua, which is missing')" ]] ||
      echo "the marked line leads nowhere, and that is not reported"
  fi
  [[ -z $(find "$h" -xtype l) ]] || echo "a link leads nowhere"
  [[ $from != update || $(tree "$h/dotfiles") == "$(tree "$work/saved/update/dotfiles")" ]] || echo "~/dotfiles changed"
}
# The next apply finishes the work, whatever is left over, and the one after it has none.
then_apply() {
  local start
  start=$(tree "$work/saved/$from")
  wrong "$(broken)"
  if [[ $mode != cut && $out == *"Nothing was changed."* && $(tree "$h") != "$start" ]]; then
    # What a failed clean-up leaves, the next run removes.
    [[ $(tree "$h" | grep -v 'zanmarchy-') == "$start" || $tool == rm* ]] || wrong "it says nothing changed, but something did"
  fi
  ap apply --profile laptop --replace-links
  ((rc == 0)) || wrong "the next apply fails: $out$err"
  [[ $(tree "$h") == "$(tree "$work/saved/$from-applied")" ]] || wrong "the next apply doesn't finish the work"
  ap apply --profile laptop --replace-links --json
  [[ $rc == 0 && $(json 'd["data"]["changed"]') == False ]] || wrong "the apply after that isn't quiet"
}
# A second undo finishes the first one.
then_undo_again() {
  local journal=$work/saved/$from/.local/state/zanmarchy/journal
  wrong "$(broken)"
  undo "$(newest)"
  ((rc == 0)) || [[ $from == noinit && $rc == 1 && $out == *"the marked line stays out"* ]] || wrong "the second undo fails: $out"
  rm -rf "${h:?}"/.config/hypr.zanmarchy-*
  [[ $(tree "$h") == "$(tree "$work/saved/$from-undone")" ]] || wrong "the second undo doesn't finish the work"
  if [[ -e $journal ]]; then cmp -s "$state/journal" "$journal"; else [[ ! -e $state/journal ]]; fi || wrong "the journal is not the old one"
}
# Undone instead of finished: HOME is as it was, but for a line that was taken out. The next
# apply then does all of the work.
then_undo() {
  local dir
  dir=$(newest)
  if [[ -d $dir && $dir != *.partial ]]; then
    undo "$dir"
    ((rc == 0)) || [[ $from == noinit && $rc == 1 && $out == *"the marked line stays out"* ]] || wrong "the undo fails: $out"
  fi
  wrong "$(broken)"
  rm -rf "${h:?}"/.config/hypr.zanmarchy-*
  [[ $(tree "$h") == @("$(tree "$work/saved/$from")"|"$(tree "$work/saved/$from-undone")") ]] || wrong "HOME is not as it was"
  ap apply --profile laptop --replace-links
  [[ $rc == 0 && $(tree "$h") == "$(tree "$work/saved/$from-applied")" ]] || wrong "the apply after the undo doesn't do the work: $out$err"
}
for from in update fresh noinit; do
  swaps=changes
  [[ $from != noinit ]] || swaps=keeps
  for mode in fail cut short; do
    cuts "apply from $from, cut, then apply" "$from" apply "$swaps" "$mode" then_apply
    cuts "undo to $from, cut, then undo" "$from-applied" undo "$swaps" "$mode" then_undo_again
  done
  for mode in cut short; do
    cuts "apply from $from, cut, then undo" "$from" apply "$swaps" "$mode" then_undo
  done
done

# The old hyprland.lua put back, over one that an undo kept (kept) and where there is none
# (gone), and cut. hl and put_back() are from tests/apply-writes.sh.
then_put_back() {
  local now old mine
  now=$(cat "$hl" 2>/dev/null || echo none) old=$(<"$work/saved/fresh/.config/hypr/hyprland.lua")
  mine=$(cat "$work/saved/$from/.config/hypr/hyprland.lua" 2>/dev/null || echo none)
  [[ $now == "$old" || $now == "$mine" ]] || wrong "hyprland.lua is neither old nor the owner's"
  put_back
  [[ $rc == 0 && $(<"$hl") == "$old" ]] || wrong "the next try doesn't put it back: $out"
  [[ $(cat "$hl".zanmarchy-* 2>/dev/null || echo none) == "$mine" ]] || wrong "the owner's is not kept, or more than once"
  [[ -z $(compgen -G "$h/.config/hypr/.hyprland.lua.zanmarchy-*") ]] || wrong "something is left beside it"
}
reset_home fresh-applied
printf -- '-- mine\n' >>"$hl"
undo "$(newest)"
save_home kept
rm "$hl"
save_home gone
for from in kept gone; do
  for mode in fail cut short; do cuts "the old hyprland.lua put back, $from, cut, then again" "$from" putback keeps "$mode" then_put_back; done
done

# Not after a run that took the marked line out: the old file loads what is missing.
reset_home noinit-applied
start=$(tree "$h")
put_back
check "putting back a hyprland.lua that loads a missing init.lua is refused, and nothing changes" "1 1 same" \
  "$rc $(grep -c 'took the marked line out' <<<"$out") $([[ $(tree "$h") == "$start" ]] && echo same || echo changed)"

# The copy of a linked folder is wrong in one way only: a byte in a file with the same size and
# time, which only diff sees, or a file's mode, which only the folder's hash sees.
copied='f=$HOME/.config/.hypr.zanmarchy-link/monitors.lua'
for wrong in byte mode; do
  change='t=$(stat -c %y "$f"); printf X | dd of="$f" conv=notrunc status=none; touch -d "$t" "$f"'
  [[ $wrong == byte ]] || change='chmod 0700 "$f"'
  reset_home update
  at 'cp -aT *' "$copied; $change" AFTER=1 apply --profile laptop --replace-links
  check "a linked folder's copy with one wrong $wrong: nothing is changed" "1 1 same" \
    "$rc $(grep -c 'the real copy of ~/.config/hypr is not complete' <<<"$out") $([[ $(tree "$h") == "$(tree "$work/saved/update")" ]] && echo same || echo changed)"
done

# The old link left waiting after a cut, when the link itself is back too.
reset_home update
ln -s "$h/dotfiles/.config/hypr" "$h/.config/.hypr.zanmarchy-link"
mkdir -p "$state/backups/20260101T000000Z"
printf '# zanmarchy run 1\n# run 20260101T000000Z omarchy 9.9.9 profile laptop\nlink\t%s\t-\tdir\t-\t~/.config/hypr\n' \
  "$h/dotfiles/.config/hypr" >"$state/backups/20260101T000000Z/actions"
ap apply --profile laptop --replace-links
check "a leftover link is removed beside the link itself" "0 $finished" "$rc $(tree "$h")"
