# 4. System updates are current, with a weekly automated routine.
# Read-only. Sourced by bin/security-audit, which calls run_check.

run_check() {
  section "4. Updates"

  if ! has_pacman; then
    result SKIP updates "Update checks only support Arch/Omarchy so far"
    return
  fi

  # Last full upgrade, from pacman's log (e.g. "[2026-10-27T22:04:10-0400]").
  local last age
  last=$(grep 'starting full system upgrade' /var/log/pacman.log 2>/dev/null | tail -1 | sed 's/^\[\([^]]*\)\].*/\1/')
  age=$(days_since "$last")
  if [[ -z $age ]]; then
    result FAIL last-upgrade "No full system upgrade found in /var/log/pacman.log"
  elif ((age >= UPDATES_FAIL_DAYS)); then
    result FAIL last-upgrade "Last full upgrade was $age days ago (limit $UPDATES_FAIL_DAYS)" "Run: omarchy-update"
  elif ((age >= UPDATES_WARN_DAYS)); then
    result WARN last-upgrade "Last full upgrade was $age days ago" "Run: omarchy-update"
  else
    result PASS last-upgrade "Last full upgrade was $age days ago"
  fi

  # Pending updates. checkupdates syncs a throwaway copy of the package lists,
  # so the system's package database is not touched.
  if [[ $OFFLINE == yes ]]; then
    result SKIP pending-updates "Pending updates (--offline)"
  elif command -v checkupdates >/dev/null; then
    local pending rc name security=()
    pending=$(checkupdates 2>/dev/null)
    rc=$?
    if ((rc == 2)) || [[ $rc == 0 && -z $pending ]]; then
      result PASS pending-updates "No pending repo updates"
    elif ((rc == 0)); then
      while read -r name _; do
        [[ " $SECURITY_PACKAGES " == *" $name "* || $name == linux* ]] && security+=("$name")
      done <<<"$pending"
      if ((${#security[@]})); then
        result WARN pending-updates "$(wc -l <<<"$pending") updates pending, security-relevant: ${security[*]}" \
          "Run: omarchy-update"
      else
        result INFO pending-updates "$(wc -l <<<"$pending") updates pending (none security-critical)"
      fi
    else
      result SKIP pending-updates "Couldn't check for updates (offline?)"
    fi
  else
    result SKIP pending-updates "checkupdates not installed (package pacman-contrib)"
  fi

  # AUR updates (yay refuses to run as root).
  if [[ $OFFLINE == no ]] && ! is_root && command -v yay >/dev/null; then
    local aur
    aur=$(yay -Qua 2>/dev/null)
    if [[ -n $aur ]]; then
      result INFO aur-updates "AUR updates pending: $(awk '{ print $1 }' <<<"$aur" | paste -sd ' ')"
    fi
  fi

  # After a kernel update the running kernel's modules are removed, so a
  # missing /usr/lib/modules/<running kernel> means the update isn't active yet.
  if [[ ! -d /usr/lib/modules/$(uname -r) ]]; then
    result WARN reboot "Kernel was updated but the machine hasn't rebooted" "Reboot to run the patched kernel"
  fi

  # The reminder runs in each user's desktop session, so it's enabled globally
  # for all users (systemctl --global) rather than as a system timer.
  if systemctl --global is-enabled "$UPDATE_TIMER" &>/dev/null; then
    result PASS update-timer "Weekly update reminder enabled ($UPDATE_TIMER)"
  else
    result FAIL update-timer "No weekly update routine" "Run: sudo rook/security/bin/install-zempire ($UPDATE_TIMER)"
  fi
}
