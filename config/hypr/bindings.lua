-- Keep only your personal keybinding overrides here. Add new bindings or
-- unbind defaults before replacing them.

-- See current bindings and descriptions:
--   omarchy menu keybindings --print

-- To disable every Omarchy default binding, set this in
-- ~/.config/hypr/hyprland.lua before require("default.hypr.omarchy"), then add
-- only the bindings you want below:
--   omarchy_default_bindings = false

-- To disable all preinstalled app/webapp bindings, set:
--   omarchy_preinstalled_bindings = false

-- Add a new binding.
-- o.bind("SUPER + SHIFT + R", "SSH", "alacritty -e ssh your-server")

-- Change an existing binding by unbinding it first, then binding the key again.
-- This example changes SUPER+SPACE from the launcher to the Omarchy root menu.
-- hl.unbind("SUPER + SPACE")
-- o.bind("SUPER + SPACE", "Omarchy menu", "omarchy-menu toggle root")

-- Disable a default binding without replacing it.
-- hl.unbind("SUPER + SHIFT + B")

-- Logitech MX Keys examples:
-- o.bind("SUPER + SHIFT + S", nil, "omarchy-capture-screenshot")
-- o.bind("SUPER + H", nil, "voxtype record toggle")
-- o.bind("SUPER + PERIOD", nil, "omarchy-shell shell toggle omarchy.emojis")

-- Keep the scrolling layout everywhere: disable the per-workspace dwindle/scrolling toggle.
hl.unbind("SUPER + L")

-- Default apps go through default-app, which offers to install the app (sudo
-- prompts for your password) when it's missing, e.g. on a fresh machine.
-- The apps themselves are listed in ~/.config/default-apps/apps.conf.
local default_app = (os.getenv("HOME") or "") .. "/.local/bin/default-app launch "
for keys, app in pairs({
  ["SUPER + RETURN"] = { "Terminal", "terminal" },
  ["SUPER + SHIFT + RETURN"] = { "Browser", "browser" },
  ["SUPER + SHIFT + B"] = { "Browser", "browser" },
  ["SUPER + SHIFT + ALT + B"] = { "Browser (private)", "browser --private" },
  ["SUPER + SHIFT + N"] = { "Editor", "editor" },
  ["SUPER + SHIFT + F"] = { "File manager", "files" },
}) do
  hl.unbind(keys)
  o.bind(keys, app[1], default_app .. app[2])
end

-- Workspace binds: Hyprland 0.56.2's Lua parser registers Omarchy's "code:NN"
-- keys with keycode 0, so they never fire (not re-tested on 0.57.2). Rebind
-- them using plain number keys.
for workspace = 1, 10 do
  local code = "code:" .. tostring(workspace + 9)
  local key = tostring(workspace % 10)
  for _, mods in ipairs({ "SUPER + ", "SUPER + SHIFT + ", "SUPER + SHIFT + ALT + " }) do
    hl.unbind(mods .. code)
  end
  -- Global workspaces 1-10 (see hypr/workspaces.lua).
  o.bind("SUPER + " .. key, "Switch to workspace " .. workspace, o.workspaces.focus(workspace))
  o.bind("SUPER + SHIFT + " .. key, "Move window to workspace " .. workspace, o.workspaces.move_window(workspace))
  o.bind("SUPER + SHIFT + ALT + " .. key, "Move window silently to workspace " .. workspace, o.workspaces.move_window(workspace, false))
end

-- Closing a window closes the app: when it's the app's last window, close-app
-- ends all of the app's processes too (nothing left running unseen).
local close_app = (os.getenv("HOME") or "") .. "/.local/bin/close-app"
o.rebind("SUPER + W", "Close app", close_app)
o.rebind("SUPER + Q", "Close app", close_app)
