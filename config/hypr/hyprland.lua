-- Learn how to configure Hyprland: https://wiki.hypr.land/Configuring/Start/

-- Omarchy's bootstrap keeps path setup out of this user config.
dofile((os.getenv("OMARCHY_PATH") or "/usr/share/omarchy") .. "/default/hypr/bootstrap.lua")

-- Disable all Omarchy default bindings. Add your own in hypr/bindings.lua.
-- omarchy_default_bindings = false
--
-- Or disable only bindings for Omarchy's preinstalled apps/web apps while
-- keeping core window-manager bindings:
-- omarchy_preinstalled_bindings = false

-- Load Omarchy defaults.
require("default.hypr.omarchy")

-- Put your personal overrides in these files. They're loaded after Omarchy's
-- defaults so package updates can improve the defaults without rewriting your
-- ~/.config/hypr files.
require("hypr.monitors")
require("hypr.workspaces")
require("hypr.input")
require("hypr.bindings")
require("hypr.looknfeel")
require("hypr.autostart")

-- Toggle config flags dynamically.
require("default.hypr.toggles")

-- Add any other personal Hyprland configuration below.
-- o.window("qemu", { workspace = "5" })

-- MEGAsync leaves a hidden 1x1 XWayland popup at the secondary monitor's corner
-- that steals focus and drags the cursor to the top. Never let it take focus.
o.window({ class = "^MEGAsync$", title = "^MEGA$", xwayland = true, float = true }, { no_focus = true })

-- Zanmarchy: Super+Space falls back to a launcher that doesn't need the Omarchy
-- shell. pcall, so a problem in it leaves the normal binding in place.
pcall(dofile, (os.getenv("HOME") or "") .. "/.local/lib/zanmarchy/super-space.lua")
