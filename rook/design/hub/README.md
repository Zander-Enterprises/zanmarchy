# Hub design handoff

The look of the hub: the owner's self-hosted web apps side by side in panes, plus
the Drives and Server screens (issue #154, decision P-D27). Rook's hub views are
restyled from it (#166), and the web hub on the server takes its tokens (#158).
Without it, each would invent its own style.

## What arrived

- **When and how:** made with ChatGPT on 2026-12-21 from the owner's prompt, then
  revised twice with Codex on 2026-12-23 after a check in a browser. The owner
  keeps the first version outside this repository.
- **Format:** static HTML and CSS, SVG icons, and one inline script that switches
  between the screens. Nothing to build or install.
- **Taken out, by the owner's decision:** the apps PDF, Terminal, and Files and AI;
  every mock-up of an app's own screen, now one plain frame that reads "App
  content shows here"; and "Browse old files", which is not built.
- **Changed when it was added here:** its Geist fonts are the same files as Rook's,
  so `hub.css` loads the ones in `../assets/` instead of a second copy.
- **The light theme is for the web hub.** Rook stays dark.

## How to look at it

Open `Hub.html` in a browser, with this folder still inside `rook/design/`. Start at `#hindex`. Choose **Hub** to return, or **More → All screens** on a phone. Browser Back follows frame changes. The gallery at `#hcomponents` uses static specimens. Use the indexed frames for interaction.

All names, figures, messages and times are samples. Leave passwords blank. This local viewer illustrates states only. It makes no network requests, launches no apps and performs no authentication, validation, backups or server operations. It stores nothing. Opening a frame resets its example. The add flow advances through a fixed address error and the Library example regardless of input. The wait, warning and copy progress are frozen.

## Revision

- Passwords uses a key and opens in a pane. The padlock is reserved for locking the Hub. Server reports health for the six local web apps only. The empty desk keeps eight built-ins in a centred four-by-two grid that becomes two columns in a narrow pane.
- Library is an added public book site. Its shelf differs from the open book for Books. A small arrow marks another site in the rail and drawer. The web Hub offers a new tab because Library blocks embedding. Rook can display Library in its own browser view and keeps **On another site** beside the name in the header.
- Add an app stays last. The picker offers all eight built-in icons, a shelf and a globe. The invalid address sheet pairs a warning icon with an alert linked to Address. Its sample selects the shelf for Library.
- A direct child of the desk grows to fill it. Nested splits keep their own ratios and divider handlers. Each pane scrolls independently. Deep splits can scroll the desk at the 320 × 180 px pane minimum.
- Drives leads with the actual backup situation. On wide panes the Main SSD figures form a compact row above two backup cards. Server pairs resource figures with app health. Below 761 px of **pane width**, both layouts stack. At 540 px and below, SSD figures use two columns. Labels and values are separate terms and descriptions. Long values can wrap onto a right-aligned line. App names start beside their icons.
- Back up now and the palette ask about the selected drive and show its last good copy. Back up previews copying on that drive. The example assumes one copy at a time, so both buttons explain the wait and the palette omits those commands during a run. Both confirmation actions are outlined and Cancel has initial focus. In `#h17` the server refuses a new copy during a read check. The alert sits beside Backup A’s button and is linked to it with `aria-describedby`. The two recent backups and the drive’s Up to date status still stand. Reload on either connection error shows a successful retry.
- Web uses the device theme by default. Commands can restore it. Rook is dark only. The Rook privacy screen hides the workspace while sessions stay signed in. The computer lock provides protection. The web lock has its own password states.
- In production, reserve the entire body for a titled app frame on the web or a separate browser view in Rook. The shared placeholder marks that rectangle. Hide Rook views before showing a menu, sheet, palette, confirmation or lock. Restore them after dismissal and recompute their bounds after layout changes. Keep drag cues on headers, notices in the workspace flow and Rook hints in the footer. The host must forward drag and shortcut events from native views.

## Frame index

Each entry uses the viewer hash, for example `#h14`.

| Frames | Examples in order |
| --- | --- |
| `#hindex`, `#hcomponents` | All screens, component gallery |
| `#h1`, `#h2`, `#h3`, `#h4`, `#h4a` | Empty workspace, Notes placeholder, two panes, three panes, tab drag |
| `#h5`, `#h6` | Library opens separately on the web, Mail load failure |
| `#h7`, `#h7a`, `#h8`, `#h8a` | Add app, invalid address, remove Mail, removed with saved tabs dropped |
| `#h9`, `#h9a`, `#h10`, `#h10a` | Commands, no matches, spaces, save space |
| `#h11`, `#h11a`, `#h11b`, `#h11c` | Web lock, wrong password, too many tries, inactivity warning |
| `#h12`, `#h12a` | Rook privacy lock, dark workspace with reversible privacy lock |
| `#h13`, `#h13a`, `#h13b` | Phone sidebar, tab switcher, More |
| `#h14`, `#h15` | Drives, Server |
| `#h16`, `#h17` | Confirm Backup A, server refusal with reason |
| `#h18`, `#h19` | Cannot reach the server from Drives, from Server |
| `#h20` | Quarter-width Drives with a long drive name and seven tabs beside Server |
| `#h21`, `#h22`, `#h23` | Copy in progress, last run failed, no good copy in 36 hours |
| `#h24`, `#h25`, `#h26`, `#h27` | Disconnected, setup required, failing, health unknown |
| `#h28` | Library added to the web rail, with the drawer open on a phone |
| `#h29` | Library in a dark Rook pane with the site label |

Theme pairs open dark first and light second. A pinned frame temporarily overrides the web preference. Leaving the preview restores the previous choice, including device theme. Changes made inside a pinned preview stay local to that preview.

| Dark / light | Example |
| --- | --- |
| `#h30` / `#h31` | One pane |
| `#h32` / `#h33` | Two panes |
| `#h34` / `#h35` | Three panes |
| `#h36` / `#h37` | Web lock |
| `#h38` / `#h39` | Wrong password |
| `#h40` / `#h41` | Too many tries |
| `#h42` / `#h43` | Inactivity warning |
| `#h44` / `#h45` | Phone workspace |
| `#h46` / `#h47` | Phone sidebar |
| `#h48` / `#h49` | Phone tabs |
| `#h50` / `#h51` | Phone actions |

## Keyboard, focus and dismissal

- **Alt + number** follows the current rail order up to **Alt + 9**. The default order is Notes, Mail, Git, Photos, Books, Passwords, Drives and Server. Added apps come after Passwords and shift Drives and Server along. In `#h5`, `#h28` and `#h29`, Alt + 7 opens Library, Alt + 8 opens Drives and Alt + 9 opens Server. Removing Mail in `#h8a` moves Git to Alt + 2. The drawer, palette and shortcut hints follow the rail.
- **Alt + backslash** splits right. **Alt + minus** splits down. **F6** advances to the next pane and wraps. **Alt + W** closes the selected tab. **Alt + Shift + W** closes the pane. Closing the last one returns to the launcher.
- **Left / Right** on a tab select adjacent tabs, wrapping at either end. Drag before a tab to insert, or onto a pane to append. Commands offers move left, move right and move to next pane. Drag a divider or focus it and use arrows in five percentage point steps. Escape clears drag cues.
- **Ctrl + K** opens Commands with search focused. Type to filter. Up / Down move through results. Enter runs the focused result or the first match from search. **Ctrl + Alt + L** shows the appropriate lock. The browser or OS may reserve shortcuts.
- **Desktop order** starts with Hub, rail apps and Add an app. Within the split tree, visit the selected tab, pane tools, top-right workspace group if present, body and its controls. Dividers sit between their branches. Notices, This space and Commands follow the desk. Only the selected tab is a Tab stop. Opening or changing a pane focuses that tab. Shift + Tab reverses the order.
- **Narrow headers** replace five tools with one button at 440 px or less, or 600 px with workspace controls. Tabs stay on one scrolling row with the scrollbar hidden. A faded edge marks more tabs on that side. Scroll with the wheel, trackpad or touch, or select with Left / Right. Labels truncate at 200 px or the strip width, retain their full accessible name and title, and scroll into view on selection. Drive names, health names and errors wrap without truncation.
- **Phone order** at 680 px or less is Apps, Tabs, More, active body, its controls, any notice and This space. App and tab selection focuses the body. The drawer also closes with a left swipe. Phone and coarse-pointer targets use 44 px.
- **Dialogs** contain Tab and Shift + Tab. Add and Save focus the first text field. Validation focuses the invalid field. Remove and backup confirmation focus Cancel. Other menus start at Close. Escape cancels the sheet, confirmation, palette, spaces list, sidebar, switcher or overflow without applying a choice. Close, Cancel and Save return focus to the original trigger, including when one panel replaced another. If the trigger is gone or a frame opened directly, focus returns to the active tab or phone body. Actions changing the workspace focus the resulting pane.
- **Outside dialogs**, Escape hides hints and dismisses a notice. The web warning focuses Stay unlocked. A key, including Escape, or pointer movement dismisses it. The web lock starts at Password, or Theme while entry is disabled. Rook starts at Show the Hub. Escape never unlocks either screen.

## Visual system and verification

Rook tokens are unchanged. Dark uses #000, #111, #191919, #232323, #303030, #787878, #B5B5B5 and #FAFAFA. Light uses #fff, #f6f6f6, #eee, #e4e4e4, #d4d4d4, #737373, #555 and #111. Geist and Geist Mono are local variable fonts covered by `../assets/OFL.txt`. Type is 12/13/15/18/26 px, spacing 4/8/12/16/20/24/32, radii 8/14/pill and desktop controls 34 px. Motion is 140 ms or zero with reduced motion. Status pairs text with shape and icons.

File-only checks covered JavaScript parsing, balanced HTML, routes, template and action references, SVGs, local paths, launcher order and drive examples. Calculated minimum text contrast against canvas, surface, soft and hover is 7.66:1 dark and 5.86:1 light. Control outlines reach 3.56:1 and 3.73:1 respectively.

Checked in a Chromium browser on 2026-12-23. By eye: the main screens and every drive state at 1440 × 900 in dark, a few in light, and a few at 834 × 1194 and 375 × 812. By a script at 834 × 1194: `#h1` to `#h51` all open, with no sideways overflow, no missing icon and no button without a name.

**Not checked:** a screen reader, a real phone or touch screen, every keyboard path, WebKitGTK (the browser engine Rook uses), Rook's separate app views, and full WCAG conformance.
