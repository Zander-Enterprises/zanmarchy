# 7. Encrypted backups with a regular test restore.
# The backup routine records its last success and last restore test
# in stamp files; this check only reads them.
# Read-only. Sourced by bin/security-audit, which calls run_check.

# stamp_check ID LABEL FILE MAX_DAYS
stamp_check() {
  local id=$1 label=$2 file=$3 max=$4 age
  age=$(days_since "$(head -1 "$file" 2>/dev/null)")
  if [[ -z $age ]]; then
    result FAIL "$id" "No $label recorded" "Set up encrypted backups (e.g. restic) that write the date to $file"
  elif ((age > max)); then
    result FAIL "$id" "Last $label was $age days ago (limit $max)"
  else
    result PASS "$id" "Last $label was $age days ago"
  fi
}

run_check() {
  section "7. Backups"

  stamp_check backup "successful encrypted backup" "$BACKUP_STAMP" "$BACKUP_MAX_AGE_DAYS"
  stamp_check restore-test "restore test" "$RESTORE_TEST_STAMP" "$RESTORE_TEST_MAX_AGE_DAYS"

  # Snapshots are useful but live on the same disk: an undo button, not a backup.
  if command -v snapper >/dev/null && snapper list-configs 2>/dev/null | grep -q '^root'; then
    result INFO snapshots "Snapper snapshots of / exist (undo for updates; not a backup)"
  fi
}
