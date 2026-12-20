#!/bin/bash

# Zanmarchy: kept for reference while `zanmarchy apply` replaces it. Its paths
# still describe the old dotfiles layout, so it must not run from here.
echo "$(basename "$0"): reference only; it is replaced by 'zanmarchy apply'" >&2
exit 1
# Keep Claude Code background sessions alive until `claude rm`, on any Linux
# machine with systemd (e.g. an Ubuntu server). Safe to re-run.
# install.sh already does this on Omarchy machines.
#
#   git clone https://github.com/ZanderOfficial/dotfiles.git ~/dotfiles
#   ~/dotfiles/install-claude-sessions.sh

set -euo pipefail

DOTFILES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
STAMP=$(date +%s)
export PATH="$HOME/.local/bin:$PATH"

link() {
  local src="$DOTFILES/$1" dest="$HOME/${2:-$1}"

  if [[ -L $dest && $(readlink "$dest") == "$src" ]]; then
    return
  fi

  mkdir -p "$(dirname "$dest")"
  if [[ -e $dest || -L $dest ]]; then
    mv "$dest" "$dest.bak.$STAMP"
    echo "Backed up $dest -> $dest.bak.$STAMP"
  fi
  ln -s "$src" "$dest"
  echo "Linked $dest"
}

# Claude Code itself
if ! command -v claude >/dev/null; then
  curl -fsSL https://claude.ai/install.sh | bash
fi
if ! grep -q '^ *run' <<<"$(claude daemon --help 2>&1 || true)"; then
  echo "This Claude Code ($(claude --version)) has no 'claude daemon run'; update it and re-run." >&2
  exit 1
fi

link .local/bin/claude-keep-sessions
for unit in claude-supervisor.service claude-keep-sessions.service claude-keep-sessions.timer; do
  link ".config/systemd/user/$unit"
done

# Rules every AI agent reads (Forgejo first, then GitHub; never break a login)
link .config/agents/AGENTS.md .claude/CLAUDE.md
link .config/agents/AGENTS.md .codex/AGENTS.md
link .config/agents/AGENTS.md .qwen/QWEN.md

# Never auto-delete transcripts
python3 - <<'EOF'
import json, os
path = os.path.expanduser("~/.claude/settings.json")
os.makedirs(os.path.dirname(path), exist_ok=True)
try:
    settings = json.load(open(path))
except (OSError, ValueError):
    settings = {}
settings["cleanupPeriodDays"] = 100000
json.dump(settings, open(path, "w"), indent=2)
EOF

# Keep user services running after logout and across reboots
loginctl enable-linger "$USER"

systemctl --user daemon-reload
systemctl --user enable --now claude-keep-sessions.timer
# Starting the supervisor would replace an already-running daemon and kill its
# sessions, so then it only takes over on next boot.
if grep -q '^pid:' <<<"$(claude daemon status 2>/dev/null || true)"; then
  systemctl --user enable claude-supervisor.service
  echo "A Claude daemon is already running; claude-supervisor takes over on next boot."
else
  systemctl --user enable --now claude-supervisor.service
fi

claude-keep-sessions
echo "Done. Pinned sessions: $(cat "$HOME/.claude/jobs/pins.json" 2>/dev/null || echo none yet)"
