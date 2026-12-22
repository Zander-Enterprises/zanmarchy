# Shared by bin/security-report (runs on every machine) and bin/zempire-wall
# (your own verified view): checking report signatures, spotting rewritten
# history, and rendering the overview. Sourced, not run. Source lib/settings.sh
# first: it sets MACHINE_DIR and private_file, which find the signer list.
# bin/install-zempire sources this alone and uses only SIGN_NAMESPACE.

SIGN_NAMESPACE=zempire-report

# Which key belongs to which machine. Lives beside this machine's private file
# (not in zempire-wall), so a machine with a deploy key can't add or swap keys.
# Empty when there is no private folder (root in a checkout).
SIGNERS=${MACHINE_DIR:+$MACHINE_DIR/allowed_signers}

# Machines listed in allowed_signers.
signer_hosts() {
  private_file "$SIGNERS" || return 0
  sed -n 's/^\([^#[:space:]][^[:space:]]*\)[[:space:]].*/\1/p' "$SIGNERS" 2>/dev/null
}

# report_signature CLONE HOST → VERIFIED, FORGED, UNSIGNED, or UNKNOWN (the
# machine isn't in allowed_signers yet). VERIFIED needs a valid signature by
# that machine's key AND the report naming that same machine inside.
report_signature() {
  local json=$1/reports/$2.json
  if [[ ! -f $json.sig ]]; then
    echo UNSIGNED
  elif ! grep -qxF "$2" <(signer_hosts); then
    echo UNKNOWN
  elif ssh-keygen -Y verify -f "$SIGNERS" -I "$2" -n "$SIGN_NAMESPACE" -s "$json.sig" <"$json" &>/dev/null &&
    [[ $(jq -r .host "$json" 2>/dev/null) == "$2" ]]; then
    echo VERIFIED
  else
    echo FORGED
  fi
}

# check_history CLONE: run after a fetch. Makes sure GitHub's history still
# contains the last commit this clone saw. If it doesn't (a force-push
# rewrote or wiped it), keeps the old history as refs/witness/<time>, prints
# what happened and returns 1.
check_history() {
  local clone=$1 last witness
  last=$(cat "$clone/.git/zempire-last-seen" 2>/dev/null) || return 0
  if git -C "$clone" merge-base --is-ancestor "$last" origin/main 2>/dev/null; then
    return 0
  fi
  witness=refs/witness/$(date +%Y%m%dT%H%M%S)
  git -C "$clone" update-ref "$witness" "$last" 2>/dev/null || true
  echo "zempire-wall history was rewritten: commit ${last:0:7} is gone from GitHub (old history kept in $clone as $witness)"
  return 1
}

# remember_history CLONE COMMIT: the newest commit this clone has seen.
remember_history() {
  echo "$2" >"$1/.git/zempire-last-seen"
}

# build_status CLONE: the overview as Markdown. One row per machine (every
# machine in allowed_signers, plus any report file), then FAIL/WARN details.
build_status() {
  local clone=$1 host file sig age stale
  local -a hosts
  mapfile -t hosts < <({
    signer_hosts
    for file in "$clone"/reports/*.json; do
      [[ -f $file ]] && basename "$file" .json
    done
  } | sort -u)

  cat <<'EOF'
# Zempire Wall

Every machine's latest security audit. Machines audit daily.
Signature: VERIFIED means signed by that machine's own key. Anything else
means don't trust that row. For a view re-verified on your own machine, run
rook/security/bin/zempire-wall.

| Machine | Signature | Last report | Fail | Warn | Pass | Failing checks |
|---|---|---|---|---|---|---|
EOF
  for host in "${hosts[@]}"; do
    file=$clone/reports/$host.json
    if [[ ! -f $file ]]; then
      echo "| $host | | **never reported** | | | | |"
      continue
    fi
    sig=$(report_signature "$clone" "$host")
    age=$((($(date +%s) - $(date -d "$(jq -r .time "$file")" +%s 2>/dev/null || echo 0)) / 86400))
    stale=""
    if ((age > 2)); then
      stale=" **(stale: $age days)**"
    fi
    jq -r --arg sig "$sig" --arg stale "$stale" '
      "| \(.host) | \($sig) | \(.time[0:16] | sub("T"; " "))\($stale) | \(.summary.FAIL // 0) | \(.summary.WARN // 0) | \(.summary.PASS // 0) | \([.results[] | select(.status == "FAIL") | .id] | join(", ")) |"' "$file"
  done

  for host in "${hosts[@]}"; do
    file=$clone/reports/$host.json
    [[ -f $file ]] || continue
    jq -r '"\n## \(.host)\(if .description != "" then ": " + .description else "" end)\n\nAudited \(.time) as \(if .root then "root" else "user" end), baseline `\(.baseline_commit)`\n"
      + ([.results[] | select(.status == "FAIL" or .status == "WARN") | "- **\(.status)** \(.message)"] | join("\n"))' "$file"
  done
}
