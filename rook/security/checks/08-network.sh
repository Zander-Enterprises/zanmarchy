# 8. Firewall on, no unexpected open ports, remote access as intended,
# results reported centrally.
# Read-only. Sourced by bin/security-audit, which calls run_check.

run_check() {
  section "8. Network and monitoring"

  # Firewall: running, and dropping incoming connections by default.
  if [[ $FIREWALL == ufw ]]; then
    if systemctl is-active ufw &>/dev/null && grep -q '^ENABLED=yes' /etc/ufw/ufw.conf 2>/dev/null; then
      local policy
      policy=$(sed -n 's/^DEFAULT_INPUT_POLICY="\(.*\)"/\1/p' /etc/default/ufw 2>/dev/null)
      if [[ $policy == DROP || $policy == REJECT ]]; then
        result PASS firewall "Firewall (ufw) is on and blocks incoming connections by default"
      else
        result FAIL firewall "Firewall (ufw) is on but allows incoming connections by default ($policy)"
      fi
    else
      result FAIL firewall "Firewall (ufw) is not running" "Run: sudo ufw enable"
    fi
  fi

  # Open TCP ports: anything listening outside the allowlist in baseline.conf.
  # Process names are only visible for your own processes unless run as root.
  local state recv send local_addr peer proc pattern
  local unexpected=0
  # A list that couldn't be read is not an empty one.
  local tcp udp ran=yes
  tcp=$(ss -tlnpH 2>/dev/null) || ran=no
  udp=$(ss -ulnpH 2>/dev/null) || ran=no
  while read -r state recv send local_addr peer proc; do
    [[ -n $state ]] || continue
    for pattern in "${ALLOWED_TCP_LISTEN[@]}"; do
      [[ $local_addr =~ $pattern ]] && continue 2
    done
    proc=$(sed -n 's/.*(("\([^"]*\)".*/\1/p' <<<"$proc")
    result WARN open-port "Unexpected listening TCP port: $local_addr${proc:+ ($proc)}" \
      "Reachable from your network unless the firewall blocks it. Stop it, or allow it in the machine file."
    ((unexpected++))
  done <<<"$tcp"

  # Low UDP ports (under 1024) are server-style services; higher ones are
  # mostly browser/app traffic and are ignored.
  local port
  while read -r state recv send local_addr peer proc; do
    [[ -n $state ]] || continue
    port=${local_addr##*:}
    ((port < 1024)) || continue
    [[ $local_addr =~ ^127\.|^\[::1\]|%lo: ]] && continue
    [[ " $ALLOWED_UDP_PORTS " == *" $port "* ]] && continue
    result WARN open-port "Unexpected listening UDP port: $local_addr"
    ((unexpected++))
  done <<<"$udp"
  if [[ $ran == no ]]; then
    result SKIP open-ports "Couldn't list the listening ports"
  elif ((unexpected == 0)); then
    result PASS open-ports "No unexpected listening ports"
  fi

  # Docker publishes container ports through its own firewall rules, past ufw.
  if is_root && systemctl is-active docker &>/dev/null; then
    local published
    if ! published=$(docker ps --format '{{.Names}} {{.Ports}}' 2>/dev/null); then
      result SKIP docker-ports "Couldn't list Docker's containers"
    elif published=$(grep -E '0\.0\.0\.0:|\[::\]:|:::' <<<"$published"); then
      result WARN docker-ports "Docker containers published to the network (ufw doesn't block these): $published" \
        "Publish on 127.0.0.1 instead, e.g. -p 127.0.0.1:8080:80"
    else
      result PASS docker-ports "No Docker containers published to the network"
    fi
  elif systemctl is-active docker &>/dev/null; then
    result SKIP docker-ports "Docker published ports (needs sudo)"
  fi

  # OpenSSH server.
  local sshd_unit=""
  systemctl is-active sshd &>/dev/null && sshd_unit=sshd
  systemctl is-active ssh &>/dev/null && sshd_unit=ssh
  if [[ -z $sshd_unit && -z $(systemctl is-active sshd 2>/dev/null) ]]; then
    result SKIP sshd "Couldn't tell whether the OpenSSH server is running"
  elif [[ -z $sshd_unit ]]; then
    result PASS sshd "OpenSSH server is off"
  elif [[ $SSHD_ALLOWED != yes ]]; then
    result FAIL sshd "OpenSSH server is running but not expected on this machine" \
      "Stop it, or set SSHD_ALLOWED=yes in the machine file"
  elif is_root; then
    check_sshd_logins
  else
    result SKIP sshd "OpenSSH server running; login settings need sudo to check"
  fi

  # Tailscale SSH: lets your other Tailscale devices open a shell here.
  # Not grep -q: under pipefail it can fail a pipe that matched.
  if command -v tailscale >/dev/null && tailscale debug prefs 2>/dev/null | grep '"RunSSH": true' >/dev/null; then
    if [[ $TAILSCALE_SSH_ALLOWED == yes ]]; then
      result INFO tailscale-ssh "Tailscale SSH is on (expected; access is controlled in the Tailscale admin console)"
    else
      result WARN tailscale-ssh "Tailscale SSH is on but not expected on this machine" \
        "Turn off with: tailscale set --ssh=false, or allow it in the machine file"
    fi
  fi

  # A recorded rewrite still matters after central reporting is turned off.
  if [[ -s $STATE_DIR/tamper-alert && -r $STATE_DIR/tamper-alert ]]; then
    local line
    while read -r line || [[ -n $line ]]; do
      result FAIL history-rewritten "$line" \
        "Find out which machine force-pushed. Once resolved: sudo rm $STATE_DIR/tamper-alert"
    done <"$STATE_DIR/tamper-alert"
  fi

  if [[ -z $STATUS_REPO ]]; then
    result INFO reporting "Audit results stay on this machine (no STATUS_REPO set)"
    return
  fi
  check_wall
}

# "Key logins only" needs sshd to have said so.
check_sshd_logins() {
  local settings
  if ! settings=$(sshd -T 2>/dev/null) || ! grep -qE '^passwordauthentication (yes|no)$' <<<"$settings"; then
    result SKIP sshd "Couldn't tell which logins the OpenSSH server allows" "Run: sudo sshd -T"
  elif grep -qx 'passwordauthentication yes' <<<"$settings"; then
    result FAIL sshd "OpenSSH server allows password logins" "Keys only: PasswordAuthentication no"
  else
    result PASS sshd "OpenSSH server running, key logins only"
  fi
}

# Central reporting and delivery errors only apply with the Wall enabled.
check_wall() {
  if systemctl is-enabled "$REPORT_TIMER" &>/dev/null; then
    result PASS reporting "Audit results are reported centrally ($REPORT_TIMER)"
  else
    result FAIL reporting "Audit results are not reported anywhere yet" "Run: sudo rook/security/bin/install-zempire ($REPORT_TIMER)"
  fi

  # The reporter's state is normally readable by root only.
  if ! is_root; then
    [[ -d $STATE_DIR ]] && result SKIP zempire-wall "Zempire Wall tamper and delivery checks (needs sudo)"
    return
  fi
  if [[ -s $STATE_DIR/report-error ]]; then
    result WARN report-error "Last report didn't reach zempire-wall: $(cat "$STATE_DIR/report-error")" \
      "journalctl -u zempire-audit.service"
  fi
}
