# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# Rook as a program on a PC: what rook/package builds, with stand-ins for the build tools,
# and how apply installs it. Sourced by tests/apply after tests/apply-real.sh.
pidns_require || exit 1

pkg=$work/repo/rook/app/target/rook-package
rook_bin=$h/.local/bin/rook
commit() { git -C "$work/repo" add -A && git -C "$work/repo" -c user.name=t -c user.email=t@example.com commit -qm "$1"; }

# A stand-in checkout: the real script, manifest and icon, and one ordinary file.
mkrepo
for file in rook/package rook/rook.desktop rook/app/.gitignore rook/app/.node-version rook/app/rust-toolchain.toml \
  rook/app/package.json rook/app/package-lock.json rook/app/src-tauri/Cargo.toml rook/app/src-tauri/icons/icon.png \
  config/apply.d/rook; do
  mkdir -p "$work/repo/${file%/*}" && cp -p "$REPO/$file" "$work/repo/$file" || fail "copying $file"
done
manifest base "own | files/a | ~/.config/p/a | 0644 | copy | all"
commit one

# Stand-ins for the toolchain. `npm run tauri build` leaves a script that answers --version.
# A file in $work/missing makes one of them absent or wrong.
mkdir -p "$work/pkgbin" "$work/missing"
cat >"$work/pkgbin/stand-in" <<STUB
#!/bin/bash
[[ -e "$work/missing/\${0##*/}" ]] && exit 1
case \${0##*/} in
  node) echo "v$(<"$REPO/rook/app/.node-version")" ;;
  cargo) echo "cargo $(sed -n 's/^channel = "\(.*\)"/\1/p' "$REPO/rook/app/rust-toolchain.toml") (stand-in)" ;;
  npm)
    echo "npm \$*" >>"$work/npm-calls"
    if [[ \$1 == ci ]]; then mkdir -p node_modules && touch node_modules/.package-lock.json; exit; fi
    mkdir -p "\$CARGO_TARGET_DIR/release"
    printf '#!/bin/bash\necho "rook %s"\n' "\$ROOK_VERSION" >"\$CARGO_TARGET_DIR/release/rook"
    chmod 0755 "\$CARGO_TARGET_DIR/release/rook"
    ;;
  sudo) echo sudo >>"$work/npm-calls" ;;
esac
STUB
chmod +x "$work/pkgbin/stand-in"
for tool in node cargo npm pkg-config cc mise sudo; do ln -s stand-in "$work/pkgbin/$tool"; done
# A HOME of its own: ImageMagick leaves a cache folder behind.
mkdir -p "$work/pkghome"
package() { env -i HOME="$work/pkghome" PATH="$work/pkgbin:/usr/bin" "$@" "$work/repo/rook/package" >"$work/out" 2>&1; rc=$? out=$(<"$work/out"); }

# --- what is missing is named before anything is built
touch "$work/missing/pkg-config" "$work/missing/cargo"
package
check "package: missing tools stop it" 1 "$rc"
has "package: ... with the owner's command" "sudo pacman -S --needed webkit2gtk-4.1" "$out"
has "package: ... and the toolchain's" "Rust " "$out"
check "package: ... and nothing is built or run with sudo" "" "$(cat "$work/npm-calls" 2>/dev/null)"
rm "$work/missing/pkg-config" "$work/missing/cargo"

# --- nothing packaged
clear_home
ap apply --profile laptop --json
check "apply: nothing packaged: says so and installs the rest" "0 True a" \
  "$rc $(json '"nothing is packaged" in " ".join(d["data"]["next_steps"])') $(cat "$h/.config/p/a")"
check "apply: ... and nothing of Rook" "" "$(find "$h" -name 'rook*')"
ap plan --profile laptop
has "plan: ... says so too" "nothing is packaged" "$out"
ap plan --profile headless --json
check "plan: a headless PC is not told about Rook" None "$(json 'd["data"]["package_note"]')"

# --- the package
commit_id=$(git -C "$work/repo" rev-parse --short=12 HEAD)
package
check "package: succeeds" 0 "$rc"
check "package: the version names the commit" "0.1.0+$commit_id" "$(cat "$pkg/VERSION")"
check "package: the locked crates" "1" "$(grep -c -- 'run tauri build .* -- --locked$' "$work/npm-calls")"
check "package: every file is hashed" "" "$(cd "$pkg" && sha256sum --quiet -c SHA256SUMS 2>&1; comm -3 <(find . -type f ! -name SHA256SUMS -printf '%P\n' | sort) <(cut -c67- SHA256SUMS | sort))"
check "package: the icons have their sizes" "32 48 64 128" \
  "$(for s in 32 48 64 128; do magick identify -format '%w ' "$pkg/share/icons/hicolor/${s}x$s/apps/rook.png"; done | xargs)"
desktop=$pkg/share/applications/rook.desktop
check "desktop entry: no path of the checkout or of a user" "" "$(grep -E -e /home/ -e "$work" -e '~' -e '\$HOME' "$desktop")"
check "desktop entry: runs the program by name" "Exec=rook" "$(grep '^Exec=' "$desktop")"
if command -v desktop-file-validate >/dev/null; then
  check "desktop entry: valid" "" "$(desktop-file-validate "$desktop" 2>&1)"
else
  echo "skip  desktop entry: valid: no desktop-file-validate"
fi
sums=$(<"$pkg/SHA256SUMS")
package
check "package: the same sources give the same files" "$sums" "$(cat "$pkg/SHA256SUMS")"
echo '# changed' >>"$work/repo/rook/rook.desktop"
package
check "package: an uncommitted change is in the version" "0.1.0+$commit_id.dirty 1" \
  "$(cat "$pkg/VERSION") $(grep -c 'not a build of a committed state' <<<"$out")"
git -C "$work/repo" checkout -q -- rook/rook.desktop
package GIT_DIR="$work/no-git"
check "package: an unknown state is in the version" "0.1.0+unknown" "$(cat "$pkg/VERSION")"

# --- a damaged package is refused whole
# refused NAME WHY: apply installs the rest and nothing of Rook.
refused() {
  clear_home
  ap apply --profile laptop
  check "a damaged package, $1: nothing of Rook, the rest installed" "0 a " "$rc $(cat "$h/.config/p/a") $(find "$h" -name 'rook*')"
  has "... and says why" "the package is damaged: $2" "$out"
  package
}
package
echo x >>"$pkg/bin/rook"; refused "a changed program" "bin/rook is missing or not as it was built"
rm "$pkg/share/icons/hicolor/48x48/apps/rook.png"; refused "a missing icon" "share/icons/hicolor/48x48/apps/rook.png is missing"
sed -i '/bin\/rook$/d' "$pkg/SHA256SUMS"; refused "a file left out of the hashes" "bin/rook is not in SHA256SUMS"
cp "$desktop" "$work/elsewhere"; ln -sf "$work/elsewhere" "$desktop"; refused "a link" "share/applications/rook.desktop is missing or not"

# --- install, a second apply, without the checkout
clear_home
start=$(tree "$h")
ap apply --profile laptop --json
first=$(newest)
check "apply: installs Rook" "0 True None" "$rc $(json 'd["data"]["changed"], d["data"]["package_note"]' | tr -d "(),'")"
installed=(.local/bin/rook .local/share/applications/rook.desktop)
for s in 32 48 64 128; do installed+=(.local/share/icons/hicolor/${s}x$s/apps/rook.png); done
check "apply: ... real files with their modes" "755 644 644 644 644 644" \
  "$(for file in "${installed[@]}"; do [[ -f $h/$file && ! -L $h/$file ]] && stat -c %a "$h/$file"; done | xargs)"
before=$(tree "$h") journal=$(<"$state/journal")
ap apply --profile laptop --json
check "apply: a second run writes nothing" "0 False same" \
  "$rc $(json 'd["data"]["changed"]') $([[ $(tree "$h") == "$before" && $(<"$state/journal") == "$journal" ]] && echo same)"
mv "$work/repo" "$work/repo.away"
check "the installed program answers --version without the checkout" "rook 0.1.0+$commit_id" \
  "$(sandboxed env -i HOME="$h" PATH="$h/.local/bin:/usr/bin" rook --version 2>&1)"
mv "$work/repo.away" "$work/repo"

# --- an update replaces the program, never writes into it
ln "$rook_bin" "$work/running"
echo two >"$work/repo/rook/two"; commit two
package
ap apply --profile laptop --json
check "update: the new version is installed" "rook $(cat "$pkg/VERSION")" "$("$rook_bin" --version)"
check "update: the file that was running is untouched" "rook 0.1.0+$commit_id other" \
  "$("$work/running" --version) $([[ $work/running -ef $rook_bin ]] && echo same || echo other)"
undo "$(newest)"
check "undo of the update: the version before" "0 rook 0.1.0+$commit_id" "$rc $("$rook_bin" --version)"
undo "$first"
check "undo of the install: the HOME as it was" "0 $start" "$rc $(tree "$h")"
rm "$work/running"

# --- a package that changes after it was checked is not installed
cp -a "$work/repo" "$fake/repo"
mkdir "$work/tamper"
printf '#!/bin/bash\n[[ $3 == */.local/bin/rook ]] && echo tampered >>"%s/bin/rook"\nexec /usr/bin/cmp "$@"\n' \
  "$fake/repo/rook/app/target/rook-package" >"$work/tamper/cmp"
chmod +x "$work/tamper/cmp"
clear_home
zm ZANMARCHY_REPO="$fake/repo" apply --profile laptop
echo three >"$work/repo/rook/three"; commit three
package
rm -rf "${fake:?}/repo" && cp -a "$work/repo" "$fake/repo"
before=$(tree "$h")
zm ZANMARCHY_REPO="$fake/repo" PATH="$work/tamper:$work/bin:/usr/bin" apply --profile laptop
check "a package changed during apply: nothing is changed" "1 same" "$rc $([[ $(tree "$h") == "$before" ]] && echo same)"
has "... and says which file" "the new ~/.local/bin/rook is not complete" "$out"
rm -rf "${fake:?}/repo"

# --- apply --only rook: Rook and nothing else
# The stand-in checkout gets what a full apply would also do: the folder, both marked lines,
# another file and a security audit that is not installed.
mkdir -p "$work/repo/rook/security/bin"
echo '-- init' >"$work/repo/files/init.lua"
echo '# editor' >"$work/repo/files/editor.bash"
echo 'exit 0' >"$work/repo/rook/security/bin/install-zempire"
manifest base \
  "own | files/a           | ~/.config/p/a                        | 0644 | copy | all" \
  "own | files/init.lua    | ~/.config/hypr/zanmarchy/init.lua    | 0644 | copy | all" \
  "own | files/editor.bash | ~/.config/bash/zanmarchy/editor.bash | 0644 | copy | all"
commit full
package
made_up_home() {
  clear_home
  mkdir -p "$h/.config/hypr" "$h/Documents"
  printf 'require("default.hypr.omarchy")\n' >"$h/.config/hypr/hyprland.lua"
  printf '%s\n' "$bash_anchor" >"$h/.bashrc"
  echo mine >"$h/Documents/note"
}
# Every path in the made-up home but apply's state.
paths() { (cd "$h" && find . -path ./.local/state -prune -o -print | LC_ALL=C sort); }
# The files and folders that are Rook's own.
rooks=$(for file in "${installed[@]}"; do while [[ $file == */* ]]; do echo "./$file"; file=${file%/*}; done; done | LC_ALL=C sort -u)
rook_sums() { (cd "$h" && stat -c '%i %a %n' -- "${installed[@]}" && sha256sum -- "${installed[@]}"); }

made_up_home
start=$(tree "$h") start_paths=$(paths)
ap plan --profile laptop --only rook --json
check "plan --only: Rook's six files and nothing else" "0 rook 6 None None []" \
  "$rc $(json 'd["data"]["only"], len(d["data"]["files"]), d["data"]["line"], d["data"]["editor_line"], d["data"]["links"]' | tr -d "(),'")"
check "plan --only: ... and writes nothing" "same" "$([[ $(tree "$h") == "$start" && ! -e $state ]] && echo same)"
ap apply --profile laptop --only=rook --json
check "apply --only: installs Rook, with no next steps" "0 True []" \
  "$rc $(json 'd["data"]["changed"], d["data"]["next_steps"]' | tr -d "(),'")"
only_run=$(newest)
check "apply --only: only Rook's paths are new" "$rooks" "$(LC_ALL=C comm -13 <(echo "$start_paths") <(paths))"
check "apply --only: everything else is as it was" "" "$(LC_ALL=C comm -23 <(LC_ALL=C sort <<<"$start") <(tree "$h" | LC_ALL=C sort))"
check "apply --only: its state is the lock, the journal and the backup" \
  ". ./zanmarchy ./zanmarchy/backups ./zanmarchy/backups/RUN ./zanmarchy/backups/RUN/actions ./zanmarchy/backups/RUN/done ./zanmarchy/backups/RUN/files ./zanmarchy/backups/RUN/restore.sh ./zanmarchy/backups/RUN/swap.sh ./zanmarchy/journal ./zanmarchy/lock" \
  "$(cd "$h/.local/state" && find . | sed "s|${only_run##*/}|RUN|" | LC_ALL=C sort | xargs)"
has "apply --only: the run's record says so" "profile laptop only rook" "$(sed -n 2p "$only_run/actions")"
before=$(tree "$h") rook_before=$(rook_sums)
ap apply --profile laptop --only rook --json
check "apply --only: a second run writes nothing" "0 False same" \
  "$rc $(json 'd["data"]["changed"]') $([[ $(tree "$h") == "$before" ]] && echo same)"

# --- both orders with a full apply
ap apply --profile laptop --json
check "only, then full: the rest is installed, Rook is not again" "0 a same" \
  "$rc $(cat "$h/.config/p/a") $([[ $(rook_sums) == "$rook_before" ]] && echo same)"
check "only, then full: ... and nothing of Rook is taken for changed" "unchanged" \
  "$(json "' '.join(sorted({f['outcome'] for f in d['data']['files'] if '/.local/' in f['destination']}))")"
full=$(tree "$h") journal=$(<"$state/journal")
ap apply --profile laptop --only rook --json
check "full, then only: nothing is written" "0 False same" \
  "$rc $(json 'd["data"]["changed"]') $([[ $(tree "$h") == "$full" && $(<"$state/journal") == "$journal" ]] && echo same)"
echo four >"$work/repo/rook/four"; commit four
package
rest=$(cat "$h/.config/p/a" "$h/.config/hypr/hyprland.lua" "$h/.bashrc")
ap apply --profile laptop --only rook
check "full, then only: an update is installed, the rest is left" "0 rook $(cat "$pkg/VERSION") same" \
  "$rc $("$rook_bin" --version) $([[ $(cat "$h/.config/p/a" "$h/.config/hypr/hyprland.lua" "$h/.bashrc") == "$rest" ]] && echo same)"
ap apply --profile laptop --json
check "... and the next full apply has nothing to do" "0 False" "$rc $(json 'd["data"]["changed"]')"

made_up_home
ap apply --profile laptop --only rook
undo "$(newest)"
check "undo of apply --only: the home as it was" "0 $start" "$rc $(tree "$h")"

# --- nothing usable packaged: a failure, with the reason
# fails_only NAME WHY [PROFILE]: plan and apply --only fail, and the home is as it was.
fails_only() {
  made_up_home
  ap plan --profile "${3:-laptop}" --only rook
  check "$1: plan --only fails" 1 "$rc"
  ap apply --profile "${3:-laptop}" --only rook
  check "$1: apply --only fails and writes nothing" "1 same" "$rc $([[ $(tree "$h") == "$start" ]] && echo same)"
  has "... and says why" "$2" "$out"
}
echo x >>"$pkg/bin/rook"; fails_only "a damaged package" "the package is damaged: bin/rook"
rm -rf "${pkg:?}"; fails_only "no package" "nothing is packaged"
package
fails_only "a headless PC" "has nothing for the headless profile" headless

# --- a bad name is refused before anything is read or written
made_up_home
# refused_only WHY ARGS...
refused_only() {
  ap apply --profile laptop "${@:2}"
  check "refused: ${*:2}" "2 same" "$rc $([[ $(tree "$h") == "$start" && ! -e $state ]] && echo same)"
  has "... and says why" "$1" "$err"
}
refused_only "needs a manifest's name" --only
refused_only "needs a manifest's name" --only ''
refused_only "needs a manifest's name" --only ../base
refused_only "needs a manifest's name" --only never-manage.list
refused_only "needs a manifest's name" --only Rook
refused_only "needs a manifest's name" --only 'rook base'
refused_only "needs a manifest's name" --only --replace-links
refused_only "there is no manifest config/apply.d/nope" --only nope
refused_only "--only is given once" --only rook --only base
refused_only "don't go together" --only rook --replace-links
ap apply --profile laptop --only base
check "a manifest that is not a program is refused" "1 same" "$rc $([[ $(tree "$h") == "$start" ]] && echo same)"
has "... and says why" "the manifest of a built program" "$out"

# --- a run that was cut short
# A stand-in kills nothing: it says the second file is reached, and waits to be killed.
mkdir "$work/cutter"
cat >"$work/cutter/ln" <<STUB
#!/bin/bash
echo >>"$fake/tmp/count"
if [[ \$(/usr/bin/wc -l <"$fake/tmp/count") == 2 ]]; then : >"$fake/tmp/count.reached"; /usr/bin/sleep 20; exit 1; fi
exec /usr/bin/ln "\$@"
STUB
chmod +x "$work/cutter/ln"
# cut_apply ARGS...: a made-up home, and an apply that is killed after its first new file.
cut_apply() {
  local -a line
  made_up_home
  rm -f "$fake/tmp/count" "$fake/tmp/count.reached"
  zm_line ZANMARCHY_REPO="$work/repo" PATH="$work/cutter:$work/bin:/usr/bin" apply --profile laptop "$@"
  cut_short "${line[@]}"
  check "apply${1:+ $*}: cut with one file in place" "yes" "$([[ -e $(newest)/actions && ! -e $(newest)/done ]] && echo yes)"
}
cut_apply --only rook
ap apply --profile laptop --only rook
check "a cut --only run: apply --only finishes it" "0 $rooks" "$rc $(LC_ALL=C comm -13 <(echo "$start_paths") <(paths))"
cut_apply --only rook
ap apply --profile laptop
check "a cut --only run: a full apply finishes it" "0 a rook $(cat "$pkg/VERSION")" \
  "$rc $(cat "$h/.config/p/a") $("$rook_bin" --version)"
cut_apply
cut=$(tree "$h")
ap apply --profile laptop --only rook
check "a cut full run: apply --only leaves it alone" "1 same" "$rc $([[ $(tree "$h") == "$cut" && ! -e $(newest)/done ]] && echo same)"
has "... and says what finishes it" "it was not a run of only rook" "$out"
ap apply --profile laptop
check "a cut full run: a full apply finishes it" "0 a" "$rc $(cat "$h/.config/p/a")"
ap apply --profile laptop --only rook --json
check "... and apply --only then has nothing to do" "0 False" "$rc $(json 'd["data"]["changed"]')"
rm -f "$fake/tmp/count" "$fake/tmp/count.reached"

# --- what a package entry may be
rejects "a package entry outside the package" "a package entry is 'own'" "own|files/a|~/x|0644|package|all"
rejects "a seeded package entry" "a package entry is 'own'" \
  "seed|rook/app/target/rook-package/bin/rook|~/x|0755|package|all"
rejects "a package entry in the folder" "a package entry is 'own'" \
  "own|rook/app/target/rook-package/bin/rook|~/.config/hypr/zanmarchy/rook|0755|package|all"
rm -rf "${h:?}/.config" "${h:?}/.local" "${h:?}/.bashrc" "${h:?}/Documents"
