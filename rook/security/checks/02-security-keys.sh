# 2. Hardware security keys (FIDO2/YubiKey) for SSH, GitHub and commit signing.
# Read-only. Sourced by bin/security-audit, which calls run_check.

run_check() {
  section "2. Hardware security keys"

  # Tools needed to use a key.
  if has_pacman; then
    local pkg missing=()
    for pkg in $REQUIRED_KEY_PACKAGES; do
      pacman -Q "$pkg" &>/dev/null || missing+=("$pkg")
    done
    if ((${#missing[@]})); then
      result FAIL key-tools "Security key tools missing: ${missing[*]}" \
        "Install with: sudo pacman -S ${missing[*]}"
    else
      result PASS key-tools "Security key tools installed ($REQUIRED_KEY_PACKAGES)"
    fi
  else
    result SKIP key-tools "Package check only supports Arch/Omarchy so far"
  fi

  # Is a key plugged in right now? (Informational; fido2-token only lists devices.)
  if command -v fido2-token >/dev/null && [[ -n $(fido2-token -L 2>/dev/null) ]]; then
    result INFO key-present "A FIDO2 security key is plugged in"
  fi

  # SSH keys. Only the public halves (.pub) are read. Hardware-backed keys have
  # types starting with "sk-" (the private part never leaves the YubiKey).
  local pub type hardware=() software=()
  for pub in "$USER_HOME"/.ssh/*.pub; do
    [[ -f $pub ]] || continue
    type=$(cut -d' ' -f1 "$pub")
    if [[ $type == sk-* ]]; then
      hardware+=("$(basename "$pub")")
    else
      software+=("$(basename "$pub")")
    fi
  done
  if ((${#hardware[@]})); then
    result PASS ssh-hardware-key "Hardware-backed SSH key: ${hardware[*]}"
  else
    result WARN ssh-hardware-key "No hardware-backed SSH key" \
      "For signed commits and logins. Create one with rook/security/bin/setup-yubikey"
  fi
  if ((${#software[@]})); then
    result WARN ssh-software-key "SSH keys stored as files (stealable by malware): ${software[*]}" \
      "Replace with a hardware-backed key, or at least keep a strong passphrase on them"
  fi

  # Commit signing, from the user's git config files (read, not changed).
  local file sign="" format="" signkey=""
  for file in "$USER_HOME/.gitconfig" "$USER_HOME/.config/git/config"; do
    [[ -f $file ]] || continue
    sign=$(git config --file "$file" --get commit.gpgsign 2>/dev/null || echo "$sign")
    format=$(git config --file "$file" --get gpg.format 2>/dev/null || echo "$format")
    signkey=$(git config --file "$file" --get user.signingkey 2>/dev/null || echo "$signkey")
  done
  if [[ $sign == true && -n $signkey ]]; then
    result PASS commit-signing "Git signs commits (${format:-gpg} key)"
  else
    result WARN commit-signing "Git commits are not signed" \
      "Machines can't tell your commits from an attacker's."
  fi

  result INFO account-keys "Which accounts have a security key registered is tracked by hand" \
    "rook/security/docs/checklists/accounts.md"
}
