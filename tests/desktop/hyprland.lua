-- The nested Hyprland in the test desktop (tests/desktop/harness). Loads
-- nothing from the owner's config: no autostart, no binds, no XWayland.

hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })

hl.config({
    xwayland  = { enabled = false },
    misc      = { disable_hyprland_logo = true, disable_splash_rendering = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
    animations = { enabled = false },
})

-- The target window opens on workspace 2, so the canary on workspace 1 keeps focus.
hl.window_rule({
    name      = "nested-desktop-target",
    match     = { class = "^zanmarchy\\.target$" },
    workspace = "2 silent",
})
