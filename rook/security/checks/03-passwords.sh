# 3. Password manager and unique passwords. Mostly a manual checklist; the
# audit checks that the checklist is being reviewed.
# Read-only. Sourced by bin/security-audit, which calls run_check.

run_check() {
  section "3. Passwords and accounts"

  if [[ $ROLE == desktop ]]; then
    local app found=()
    for app in bitwarden bitwarden-cli 1password 1password-cli keepassxc proton-pass; do
      if (has_pacman && pacman -Q "$app" &>/dev/null) || command -v "$app" >/dev/null; then
        found+=("$app")
      fi
    done
    if ((${#found[@]})); then
      result PASS password-manager "Password manager installed: ${found[*]}"
    else
      result INFO password-manager "No password manager app installed" \
        "Fine if you use one as a browser extension; note which one in the accounts checklist"
    fi
  fi

  # The checklist records its last review as "Last reviewed: YYYY-MM-DD".
  local checklist="$SECURITY_DIR/docs/checklists/accounts.md" reviewed age
  reviewed=$(sed -n 's/^Last reviewed: *//p' "$checklist" 2>/dev/null | head -1)
  age=$(days_since "$reviewed")
  if [[ -z $age ]]; then
    result WARN accounts-review "Accounts checklist has never been reviewed" \
      "Go through rook/security/docs/checklists/accounts.md, then set its 'Last reviewed:' date"
  elif ((age > ACCOUNTS_REVIEW_MAX_DAYS)); then
    result WARN accounts-review "Accounts checklist last reviewed $age days ago (limit $ACCOUNTS_REVIEW_MAX_DAYS)" \
      "rook/security/docs/checklists/accounts.md"
  else
    result PASS accounts-review "Accounts checklist reviewed $age days ago"
  fi
}
