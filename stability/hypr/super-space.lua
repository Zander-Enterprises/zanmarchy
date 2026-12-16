-- Super+Space: open the Omarchy menu and, if the shell that draws it doesn't
-- answer, the emergency launcher. Loaded with pcall from hypr/hyprland.lua.

local launcher = (os.getenv("HOME") or "") .. "/.local/lib/zanmarchy/emergency-launcher"
local menu_command = "omarchy-menu toggle root"

-- The shell's own shortcut costs no process per keypress, but only exists
-- while Omarchy lists it.
local function menu_shortcut()
  local file = io.open((os.getenv("OMARCHY_PATH") or "/usr/share/omarchy") .. "/default/omarchy/shortcuts", "r")
  if not file then
    return nil
  end
  local text = "\n" .. file:read("*a")
  file:close()
  return text:find("\nmenu%s+root%s*\n") and hl.dsp.global("omarchy:menu.root") or nil
end

local shortcut = menu_shortcut()

local function open_menu()
  -- The check goes first, so nothing about the menu can stop it.
  hl.exec_cmd(launcher .. " if-frozen")
  if shortcut then
    hl.dispatch(shortcut)
  else
    hl.exec_cmd(menu_command)
  end
end

-- So the keybindings menu can still run and describe it.
o.bind_commands[open_menu] = menu_command

o.window("^zanmarchy\\.launcher$", { float = true, center = true, size = { 760, 520 }, stay_focused = true })

-- The old binding goes last: anything that fails above leaves it in place.
o.bind("SUPER + CTRL + ALT + SPACE", "Emergency launcher", launcher .. " open")
o.rebind("SUPER + SPACE", "Omarchy menu", open_menu)
