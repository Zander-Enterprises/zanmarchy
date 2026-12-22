#!/bin/bash

# Zanmarchy: kept for reference while `zanmarchy apply` replaces it. Its paths
# still describe the old dotfiles layout, so it must not run from here.
echo "$(basename "$0"): reference only; it is replaced by 'zanmarchy apply'" >&2
exit 1
# Link these dotfiles into place and apply them. Safe to re-run.
#
# Existing real files/folders are moved aside to <name>.bak.<timestamp> before
# being replaced with a symlink (a fresh Omarchy install already has
# ~/.config/omarchy, ~/.config/hypr, ... as real folders, and `ln -sfn` alone
# would just create a link inside them).

set -euo pipefail

DOTFILES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# login-guard, which keeps logins working, only protects ~/dotfiles.
if [[ $DOTFILES != "$(readlink -f "$HOME/dotfiles")" ]]; then
  echo "Not installing: ~/dotfiles must lead to $DOTFILES first (see README.md, Status)." >&2
  exit 1
fi
STAMP=$(date +%s)
export PATH="/usr/share/omarchy/bin:$HOME/.local/bin:$PATH"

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

# Configs
for dir in hypr omarchy alacritty foot ghostty git lazygit default-apps apps mise xdg-desktop-portal fontconfig; do
  link ".config/$dir"
done
link .config/starship.toml
link .local/bin/default-app
link .local/bin/apps-sync
link .local/bin/zans-skills
link .local/bin/hypr-errors-ai
link .local/bin/claude-keep-sessions
link .local/bin/dev-tools
link .local/bin/agent-activity
link .local/bin/google-search
link .local/bin/boot-branding
link .local/bin/login-guard
link .local/bin/close-app

# MEGAsync: don't start on login
link .config/autostart/megasync.desktop

# Fonts the terminals and fontconfig use (Roboto Mono, Roboto)
omarchy pkg add ttf-roboto ttf-roboto-mono-nerd
fc-cache -f >/dev/null

# Keep this machine's monitor layout (not committed)
if [[ ! -f $HOME/.config/hypr/monitors.lua ]]; then
  if [[ -f $HOME/.config/hypr.bak.$STAMP/monitors.lua ]]; then
    cp "$HOME/.config/hypr.bak.$STAMP/monitors.lua" "$HOME/.config/hypr/monitors.lua"
  else
    cp /usr/share/omarchy/default/hypr/monitors.lua "$HOME/.config/hypr/monitors.lua"
  fi
fi

# Keep logins working if ~/dotfiles is ever moved or broken
login-guard install

# Keep Super+Space working when the Omarchy shell freezes; weekly update check
"$DOTFILES/../stability/install"

# Rules every AI agent reads (Forgejo first, then GitHub; never break a login)
link .config/agents/AGENTS.md .claude/CLAUDE.md
link .config/agents/AGENTS.md .codex/AGENTS.md
link .config/agents/AGENTS.md .qwen/QWEN.md

# Wallpaper portal (for apps that use it, such as Nautilus' "Set as Background")
python3 -c 'import gi' 2>/dev/null || omarchy pkg add python-gobject
link .local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.omarchy.service
link .config/systemd/user/xdg-desktop-portal.service.d/omarchy-wallpaper.conf
busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig >/dev/null
systemctl --user daemon-reload
pkill -f '^python3 .*omarchy-wallpaper-portal' || true
systemctl --user restart xdg-desktop-portal

# Claude Code: keep background sessions until `claude rm` -- pin every session,
# run the supervisor as a service (starts on next boot so it doesn't replace a
# running one), and never auto-delete transcripts.
for unit in claude-supervisor.service claude-keep-sessions.service claude-keep-sessions.timer; do
  link ".config/systemd/user/$unit"
done
systemctl --user daemon-reload
systemctl --user enable claude-supervisor.service
systemctl --user enable --now claude-keep-sessions.timer
loginctl enable-linger "$USER"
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

# Idle (omarchy/plugins/zan.idle): screensaver 10 min, display off + lock
# 20 min, suspend 30 min -- but while Claude Code or Codex is working, only the
# screensaver. Its hooks tell `agent-activity` when they're working.
agent-activity install || echo "Skipped registering agent-activity hooks"
# While Tailscale is connected the suspend waits too (SSH stays reachable); the
# idle service reads `tailscale status --json` with jq.
omarchy pkg add jq

# Theme recorded in the repo, then our background for it. `omarchy theme set`
# advances to the next background when re-run, so set ours explicitly.
THEME=$(cat "$DOTFILES/.config/omarchy/theme")
omarchy theme set "$THEME"
BACKGROUND=$(find "$DOTFILES/.config/omarchy/backgrounds/$THEME" -maxdepth 1 -type f 2>/dev/null | sort | head -n1)
[[ -n $BACKGROUND ]] && omarchy theme bg set "$HOME/.config/omarchy/backgrounds/$THEME/$(basename "$BACKGROUND")"

hyprctl reload >/dev/null && hyprctl configerrors

# Rainbow ZANDER OS logo on the disk-unlock and login screens (rebuilds the
# initramfs the first time; sudo asks). hooks/post-update.d keeps it after updates.
boot-branding || echo "Skipped applying the ZANDER OS boot logo"

# Match the apps recorded in apps/: install what's missing (asks first,
# removes nothing). Then the CLI tools pinned in mise/config.toml.
apps-sync apply || echo "Skipped syncing apps"
mise install || echo "Skipped installing mise tools"

# Dev toolchains for Syrinx and Terra: WebKitGTK build deps, Rust 1.97.1 (rustup), Godot 4.7.2
dev-tools || echo "Skipped installing dev toolchains"

# Corsair keyboard/mouse lighting (ckb-next): the daemon drives the RGB
if pacman -Q ckb-next >/dev/null 2>&1; then
  sudo systemctl enable --now ckb-next-daemon || echo "Skipped enabling ckb-next-daemon"
fi

# Zan's skills (zans-skills submodule) for Claude Code, Codex and Qwen Code
zans-skills || echo "Skipped installing Zan's skills"

# Install any missing default apps (asks first), then make them the system defaults
default-app install-missing || echo "Skipped installing missing default apps"
default-app apply

echo "Done. If Nautilus is installed, close and reopen it for \"Set as Background\" to pick up the portal."
