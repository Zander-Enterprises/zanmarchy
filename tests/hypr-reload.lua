-- Exercise the actual Omarchy bootstrap and user entry point with no compositor.
local home = assert(os.getenv("HOME"))
local entry = home .. "/.config/hypr/hyprland.lua"
local private = home .. "/.config/zanmarchy/hypr.lua"
local function identity(value) return value end
local function reload(override)
  local file = assert(io.open(private, "w"))
  file:write(override)
  file:close()
  local bindings, rules, starts = {}, 0, 0
  for _, key in ipairs({ "RETURN", "SHIFT + RETURN", "SHIFT + B", "SHIFT + ALT + B",
      "SHIFT + N", "SHIFT + F", "SPACE", "W", "Q", "L" }) do
    bindings["SUPER + " .. key] = "stock"
  end
  local function unbind(keys) bindings[keys] = nil end
  local function bind(keys, _, action)
    assert(not bindings[keys], keys)
    bindings[keys] = action
  end
  hl = {
    config = function() end, unbind = unbind, get_monitors = function() return {} end,
    dsp = { focus = identity, window = { move = identity }, global = identity },
  }
  o = {
    bind = bind, rebind = function(keys, name, action) unbind(keys); bind(keys, name, action) end, bind_commands = {},
    window = function() rules = rules + 1 end,
    launch_on_start = function(name) assert(name == "hypr-errors-ai"); starts = starts + 1 end,
  }
  package.preload["default.hypr.omarchy"] = function() end
  package.preload["default.hypr.toggles"] = function() o.finished = true end
  dofile(entry)
  assert(o.finished and starts == 1 and rules == 2 and not bindings["SUPER + L"])
  assert(type(bindings["SUPER + SPACE"]) == "function")
  assert(bindings["SUPER + W"]:match("/close%-app$"))
  assert(bindings["SUPER + RETURN"]:match("default%-app launch terminal$"))
  for number = 1, 10 do
    local key = tostring(number % 10)
    assert(bindings["SUPER + " .. key].workspace == tostring(number))
    assert(bindings["SUPER + SHIFT + " .. key].follow)
    assert(not bindings["SUPER + SHIFT + ALT + " .. key].follow)
  end
end
reload("assert(o.workspaces); o.local_setting = 1")
assert(o.local_setting == 1)
reload("o.local_setting = 2")
assert(o.local_setting == 2)
reload("error('private detail')")
assert(not o.local_setting)
print("ok    reloads register keys once and tolerate a broken private override")
