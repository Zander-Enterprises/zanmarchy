# shellcheck shell=bash
# Copy a checkout for tests: every tracked file, plus new files in the code folders only.
# A submodule directory may contain its own Git metadata.
# Code folders whose new, untracked files a test copy takes. Anything else that is
# untracked (a stray .env, notes, machine files) is never copied, ignored or not.
CHECKOUT_CODE_DIRS=(bin lib tests docs config apps profiles models maintenance os share agents)
copy_checkout() (
  local source=$1 dest=$2 file
  mkdir "$dest" || exit 1
  cd "$source" || exit 1
  { git -C "$source" ls-files -z --cached
    git -C "$source" ls-files -z --others --exclude-standard -- "${CHECKOUT_CODE_DIRS[@]}"
  } | while IFS= read -r -d '' file; do
    [[ -d $file && ! -L $file ]] && continue
    [[ -e $file || -L $file ]] || continue  # deleted in the working tree
    cp -a --parents -- "$file" "$dest/" || exit 1
  done || exit 1
  git -C "$dest" init -q && git -C "$dest" add -A
)

# Exercise the future exchange inside disposable checkouts only. The shipped
# engine has no environment switch for overriding the login protection.
enable_test_exchange() {
  pidns_require || return 1
  [[ $1 == /tmp/* && ! -L $1 && -w $1/lib/zanmarchy/engine.sh ]] || return 1
  cat >>"$1/lib/zanmarchy/engine.sh" <<'TEST'
zm_guarded_link() { [[ '~/.config/hypr/' == "$1"/* && ${ZANMARCHY_TEST_REPLACE_HYPR:-} != 1 ]]; }
TEST
  git -C "$1" add lib/zanmarchy/engine.sh
}
