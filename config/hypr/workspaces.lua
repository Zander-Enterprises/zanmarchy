-- One global set of workspaces 1-10 shared by every monitor, instead of
-- Omarchy's per-monitor blocks (default/hypr/monitor-workspaces.lua, which has
-- no opt-out). Super+N / Super+Shift+N go to the one workspace N, wherever it is.

-- Omarchy before 4.5 has no o.workspaces.
o.workspaces = o.workspaces or {}

-- Stop Omarchy renumbering workspaces into per-monitor blocks on start,
-- config reload and monitor hotplug.
o.workspaces.reconcile = function() end

-- Workspace N is just workspace N; the bar and helpers call these.
o.workspaces.workspace_id = function(_, slot)
  return slot
end
o.workspaces.focus = function(slot)
  return hl.dsp.focus({ workspace = tostring(slot) })
end
o.workspaces.move_window = function(slot, follow)
  return hl.dsp.window.move({ workspace = tostring(slot), follow = follow ~= false })
end

-- The bar reads each monitor's block from this file; put every monitor in
-- block 0 so all bars label workspaces 1-10 by their real number.
local state = (os.getenv("XDG_STATE_HOME") or ((os.getenv("HOME") or "") .. "/.local/state")) .. "/omarchy/monitor-workspaces"
local file = io.open(state, "w")
if file then
  for _, monitor in ipairs(hl.get_monitors()) do
    file:write(string.format("0\t%s\t%s\n", monitor.name, monitor.description or monitor.name))
  end
  file:close()
end
