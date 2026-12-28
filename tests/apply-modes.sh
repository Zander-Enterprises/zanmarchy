# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# Apply never makes a file that exists more open. Sourced by tests/apply, inside its wall and
# after tests/apply-writes.sh, whose helpers it uses.
pidns_require || exit 1

umask 022
mkrepo
# version N [MODE-OF-f] [MODE-OF-x]: the sources' content N, installed with those modes.
version() {
  printf 'v%s\n' "$1" >"$work/repo/files/f"; printf 'run%s\n' "$1" >"$work/repo/files/x"
  git -C "$work/repo" add -A
  manifest base "own | files/f | ~/.config/m/f | ${2:-0644} | copy | all" \
    "own | files/x | ~/.local/bin/x | ${3:-0755} | copy | all"
}
f=$h/.config/m/f x=$h/.local/bin/x
now() { echo "$(stat -c %a "$f") $(<"$f")"; }
# applied: a fresh home with version 1 in place.
applied() { clear_home; version 1; ap apply --profile laptop; }

# --- the owner made a file private, then its content changed
applied
chmod 0600 "$f"; version 2
before=$(snapshot)
ap plan --profile laptop
check "modes: plan says it keeps the mode, and writes nothing" "1 1" \
  "$(grep -c "mode stays 0600, Zanmarchy's is 0644" <<<"$out") $([[ $(snapshot) == "$before" ]] && echo 1)"
ap apply --profile laptop --json
check "modes: an update keeps the owner's stricter mode" "0 600 v2" "$rc $(now)"
has "... and says so" "~/.config/m/f: mode stays 0600, Zanmarchy's is 0644" "$(json 'd["data"]["next_steps"]')"
check "... and records it" 1 "$(grep -cP '^update\t.*\t0600\t-\t~/\.config/m/f$' "$(newest)/actions")"
ap verify
check "... verify names it as kept, and agrees" "0 1" "$rc $(grep -cxF 'kept stricter  ~/.config/m/f' <<<"$out")"
ap rollback
check "... and so does rollback, which loosens nothing" "0 600 v1" "$rc $(now)"

# --- only the mode differs: nothing is written
applied
chmod 0600 "$f"; before=$(snapshot)
ap apply --profile laptop
check "modes: a chmod alone is not put back, and nothing is written" "0 600 1" \
  "$rc $(stat -c %a "$f") $([[ $(snapshot) == "$before" ]] && echo 1)"
has "... and apply says so" "~/.config/m/f: mode stays 0600" "$out"
ap verify
check "... verify names it as kept, and agrees" "0 1" "$rc $(grep -cxF 'kept stricter  ~/.config/m/f' <<<"$out")"
ap rollback
check "... and rollback keeps the file" "1 600" "$rc $(stat -c %a "$f")"

# --- a newer Zanmarchy asks for a more open mode
applied
version 1 0600; ap apply --profile laptop
check "modes: a stricter mode from Zanmarchy is applied" "0 600" "$rc $(stat -c %a "$f")"
version 2 0644; ap apply --profile laptop
check "modes: a more open one is not" "0 600 v2" "$rc $(now)"
has "... and apply says so" "mode stays 0600, Zanmarchy's is 0644" "$out"
ap verify
check "... verify agrees" 0 "$rc"

# --- execute may be added where others can already read, write may not
applied
version 2 0775; ap apply --profile laptop
check "modes: execute is added to a readable file, group write is not" "0 755" "$rc $(stat -c %a "$f")"

# --- the owner's own permissions follow the manifest, a private file stays private
applied
chmod 0700 "$x"; version 2
ap apply --profile laptop
check "modes: a private program stays private" "0 700 run2" "$rc $(stat -c %a "$x") $(<"$x")"
applied
chmod 0600 "$x"; version 2
ap apply --profile laptop
check "modes: the owner gets the execute bit back, others get nothing" "0 700" "$rc $(stat -c %a "$x")"
applied
chmod 0666 "$f"; version 2
ap apply --profile laptop
check "modes: a mode made more open is tightened, as before" "0 644 v2" "$rc $(now)"

# --- a file apply didn't write is not adopted with another mode
clear_home; mkdir -p "$h/.config/m"; version 1
printf 'v1\n' >"$f"; chmod 0600 "$f"
ap apply --profile laptop
check "modes: a private file of the owner's is not adopted" "0 600 0" \
  "$rc $(stat -c %a "$f") $(grep -cF '~/.config/m/f' "$state/journal")"

# --- a chmod while apply runs
applied
version 2
at 'chmod *' 'chmod 0600 "$HOME/.config/m/f"' apply --profile laptop
check "modes: a chmod while apply runs stops it, and nothing changes" "1 600 v1 1" \
  "$rc $(now) $(grep -c 'changed while apply was running' <<<"$out")"

# --- the Hyprland folder, and a newer Zanmarchy that asks for more
clear_home; mkrepo
printf -- '-- init 1\n' >"$work/repo/files/init.lua"; git -C "$work/repo" add -A
folder_version() { manifest base "own | files/init.lua | ~/.config/hypr/zanmarchy/init.lua | $1 | copy | laptop"; }
init=$h/.config/hypr/zanmarchy/init.lua
folder_version 0600; ap apply --profile laptop
printf -- '-- init 2\n' >"$work/repo/files/init.lua"; git -C "$work/repo" add -A
folder_version 0644; ap apply --profile laptop
check "modes: a file in the folder is not made more open" "0 600 -- init 2" "$rc $(stat -c %a "$init") $(<"$init")"
has "... and apply says so" "init.lua: mode stays 0600, Zanmarchy's is 0644" "$out"
ap verify
check "... verify names the folder as kept, and agrees" "0 1" \
  "$rc $(grep -cxF 'kept stricter  ~/.config/hypr/zanmarchy' <<<"$out")"
ap rollback
check "... and rollback too" "0 600 -- init 1" "$rc $(stat -c %a "$init") $(<"$init")"
clear_home
