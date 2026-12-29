# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# `zanmarchy apply` with this checkout's own manifests, and from the copy it installs.
# Sourced by tests/apply after tests/apply-folder.sh.
pidns_require || exit 1

# A later version of the checkout: another bin/zanmarchy and another version of every library file.
cp -a "$REPO" "$work/changed"
for file in "$work/changed/bin/zanmarchy" "$work/changed/lib/zanmarchy/"*.sh; do echo '# a later version' >>"$file"; done
git -C "$work/changed" add -A
# A version whose undo script has a syntax error: apply doesn't start what can't be undone.
cp -a "$REPO" "$work/no-undo"
echo 'if [[ a =="b" ]]; then' >>"$work/no-undo/lib/zanmarchy/restore.sh"
clear_home
printf '%s\n' "$bash_anchor" >"$h/.bashrc"
before=$(tree "$h")
REPO=$work/no-undo zm ZANMARCHY_REPO="$work/changed" apply --profile laptop
check "an undo script with a syntax error: apply says so, changes nothing and leaves no backup" "1 1 1 same " \
  "$rc $(grep -c 'the undo script of this version has a syntax error' <<<"$out") $(grep -c 'Nothing was changed' <<<"$out") $([[ $(tree "$h") == "$before" ]] && echo same || echo changed) $(ls -A "$state/backups")"

# Runs the installed command. It finds the checkout by the path that apply saved.
installed_zm() {
  sandboxed env -i HOME="$h" PATH="$work/bin:/usr/bin" ZANMARCHY_SKEL_DIR="$work/skel" ZANMARCHY_OMARCHY_CONFIG="$work/shipped" \
    "$h/.local/bin/zanmarchy" "$@" >"$work/out" 2>"$work/err"
  rc=$? out=$(<"$work/out") err=$(<"$work/err")
}
# not_as_in REPO: the files that the last `apply --json` names and that are not REPO's.
not_as_in() {
  local source dest mode
  # Split at tabs: launcher names hold spaces.
  while IFS=$'\t' read -r source dest mode; do
    if [[ $dest == '~/.config/hypr/zanmarchy' ]]; then
      diff -rq "$1/config/hypr/zanmarchy" "$h/${dest#\~/}" || echo "$dest"
      continue
    fi
    cmp -s "$1/$source" "$h/${dest#\~/}" && [[ $(stat -c %a "$h/${dest#\~/}") == "${mode#0}" ]] || echo "$dest"
  done < <(json '"\n".join("\t".join([f["source"] or "-", f["destination"], f["mode"] or "-"]) for f in d["data"]["files"] if f["class"] != "never")')
}

# The rules are a template filled from ~/.config/zanmarchy/values. A home without that file gets
# everything else, and the four rules files are left out with the reason.
clear_home
printf '%s\n' "$bash_anchor" >"$h/.bashrc"
zm ZANMARCHY_REPO="$REPO" apply --profile laptop --json
check "this checkout, no values file: only the four rules files are left out, and say why" "0 4 4" \
  "$rc $(json 'sum(f["outcome"] == "leave" and f["class"] != "never" for f in d["data"]["files"])') $(json 'sum(f["source"] == "agents/AGENTS.md" and f["reason"].startswith("no value for ") for f in d["data"]["files"])')"
# Each value is its own placeholder, so a rendered file equals its source and not_as_in can compare them.
rule_values=$(grep -ohE '@@[A-Za-z0-9_-]+@@' "$REPO/agents/AGENTS.md" | sort -u | sed -E 's/^@@(.*)@@$/\1=&/')

for profile in laptop desktop headless; do
  clear_home
  printf '%s\n' "$bash_anchor" >"$h/.bashrc" # the only file apply did not put there, with the values
  mkdir -p "$h/.config/zanmarchy"
  printf '%s\n' "$rule_values" >"$h/.config/zanmarchy/values"
  start=$(tree "$h")
  zm ZANMARCHY_REPO="$REPO" apply --profile "$profile" --json
  check "this checkout, $profile: apply on an empty home" "0 True 0" "$rc $(json 'd["data"]["changed"]') $(json 'sum(f["outcome"] == "leave" and f["class"] != "never" for f in d["data"]["files"])')"
  check "... puts every file in place, with its mode" "some " \
    "$([[ $(json 'len(d["data"]["files"]) > 10') == True ]] && echo some) $(not_as_in "$REPO")"
  check "... and the marked line in ~/.bashrc" "$bash_anchor"$'\n'"$bash_line" "$(<"$h/.bashrc")"
  first=$(newest) before=$(tree "$h")
  zm ZANMARCHY_REPO="$REPO" apply --profile "$profile" --json
  check "... a second apply has nothing to do" "0 False" "$rc $(json 'd["data"]["changed"]')"
  undo "$first"
  check "... and undo returns the start" "0 $start" "$rc $(tree "$h")"

  # The installed command replaces itself and its library while it runs.
  zm ZANMARCHY_REPO="$REPO" apply --profile "$profile"
  first=$(newest)
  check "... it can be applied again" "0 $before" "$rc $(tree "$h")"
  printf '%s\n' "$work/changed" >"$state/repo"
  installed_zm apply --profile "$profile" --json
  check "the installed command, $profile: applies a later version of itself" "0 True " \
    "$rc $(json 'd["data"]["changed"]') $(not_as_in "$work/changed")"
  check "... with nothing on stderr" "" "$err"
  check "... the backup has the undo script of the version that ran" same \
    "$(cmp -s "$(newest)/restore.sh" "$REPO/lib/zanmarchy/restore.sh" && cmp -s "$(newest)/swap.sh" "$REPO/lib/zanmarchy/swap.sh" && echo same)"
  installed_zm apply --profile "$profile" --json
  check "... the new version runs, and has nothing to do" "0 False" "$rc $(json 'd["data"]["changed"]')"
  undo "$(newest)"
  check "... undo with the script in that backup returns the version before" "0 $before" "$rc $(tree "$h")"
  undo "$first"
  check "... and undo of the first run returns the start" "0 $start" "$rc $(tree "$h")"
done
