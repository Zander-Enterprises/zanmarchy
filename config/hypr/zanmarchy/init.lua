-- Omarchy loads its defaults first. Bindings use the shared workspace functions.
require("hypr.zanmarchy.workspaces")
require("hypr.zanmarchy.input")
require("hypr.zanmarchy.bindings")
require("hypr.zanmarchy.looknfeel")
require("hypr.zanmarchy.autostart")

-- MEGAsync leaves a hidden 1x1 XWayland popup at the secondary monitor's corner
-- that steals focus and drags the cursor to the top. Never let it take focus.
o.window({ class = "^MEGAsync$", title = "^MEGA$", xwayland = true, float = true }, { no_focus = true })

-- Zanmarchy: Super+Space falls back to a launcher that doesn't need the Omarchy
-- shell. pcall, so a problem in it leaves the normal binding in place.
pcall(dofile, (os.getenv("HOME") or "") .. "/.local/lib/zanmarchy/super-space.lua")

-- Reload private settings each time. Errors may contain personal values.
local path = (os.getenv("HOME") or "") .. "/.config/zanmarchy/hypr.lua"
local file = io.open(path, "r")
if file then
  file:close()
  if not pcall(dofile, path) then
    print("Zanmarchy could not load ~/.config/zanmarchy/hypr.lua. Check your local settings.")
  end
end

-- Mark this instance only after all required imports returned. A missing
-- runtime directory disables snapshot updates without interrupting startup.
pcall(function()
  local runtime = os.getenv("XDG_RUNTIME_DIR")
  local instance = os.getenv("HYPRLAND_INSTANCE_SIGNATURE")
  if not runtime or not instance or not instance:match("^[%w_-]+$") then return end
  local path = runtime .. "/hypr/" .. instance .. "/zanmarchy-loaded"
  local temp = path .. "." .. math.random(0x7fffffff)
  local marker = io.open(temp, "w")
  if marker and marker:close() then os.rename(temp, path) end
end)
