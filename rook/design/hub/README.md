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

## The web hub's tokens

`tokens.css` holds only the design tokens: colour, type, spacing, radius, motion,
focus and layers, in dark and light. The web hub on a server takes it to look like
Rook (#158). Without it, the web hub would keep a copy that nothing checks, and the
two would drift apart. Rook's app has the dark ones in `rook/app/src/lib/tokens/`.

- **Where the values come from:** the dark ones from `../rook.css`, the light ones
  and the taller controls for touch from `hub.css`. Change them there first, then
  here. A test in Rook's app (`rook/app/src/lib/tokens/tokens.test.ts`) fails while
  they differ.
- **How a web hub takes it:** put the file's text in a `<style>` element, in place
  of the page's own `:root` and light-theme colours. Any left later in the page
  would win over it. Linking the file works too, if the server serves it.
- **Fonts:** the file names Geist and GeistMono but does not load them. A page
  without its own `@font-face` rules for them shows the device's fonts instead.
- **Choosing a theme:** `data-theme="light"` or `data-theme="dark"` on the `html`
  element. Without either, the device's own choice counts.
- **Not in it:** the sizes of the sidebar, rows and bars, which stay in `hub.css`.

## Only hosted apps

On 2026-12-24 the owner decided that the hub shows only apps hosted and running on
the connected server, never an outside site. The merged hub code (#156) refuses
any other address, and `docs/rook-hub.md` states the rule. An earlier version of
this design drew Library as a public book site marked "On another site". That
mark and the "Opens in a new tab" screen are gone: a builder following them would
have made screens for apps that Rook refuses to add. Library stays as the example
of an added app, now hosted on the server. To have a public site's content in the
hub, host a copy of it there and add that.

## The Files look

The layout and shapes now follow the owner's Files page, a page they already use
on another machine, so that the two feel like one product. Colours, fonts,
spacing and radii already matched. A labelled sidebar replaced the 64 px icon
rail, the panes run flat to the edges with a thin line between them instead of
rounded boxes, each pane has one 52 px title bar, and lists are rows with thin
lines instead of cards. Cards remain for things that are separate objects:
launcher tiles, dialogs, the lock form and messages. Without this, the web hub
and Rook would be built from a look the owner has already moved away from.

### Sidebar

From top to bottom:

1. **Hub**, which returns to `#hindex` in this viewer, and the collapse button.
2. **Search**, which opens Commands. It is a sidebar row, not a text
   field like the one on Files: a field that opens a dialog on focus would trap
   a keyboard user who only tabbed past it, and a screen reader would announce a
   text box that takes no text.
3. **Home**, which shows the empty workspace's launcher as a tab, then the apps
   in a branch: Notes, Mail, Git, Photos, Books, Passwords and added apps, and
   **Add an app** last. Only this branch scrolls. In a window too short for the
   fixed rows, the whole sidebar scrolls so that Lock stays reachable.
4. **Drives** and **Server**, under a thin line.
5. The main drive's name, a thin bar and the free space, from the same sample
   figures as Drives. It appears only when the server reports storage. It is
   left out when the server can't be reached (`#h18`, `#h19`).
6. **Lock** and, on the web, **Theme**.

The open app is the chosen row. Marks are written out on each row: **Running**
for an app open in a pane (never on Drives or Server, where it would read as a
backup) and **Update waiting**. Spaces stay under **This space** in the footer.

### Collapsed sidebar

The button beside the name, or **Ctrl + Alt + B**, turns the sidebar into a
64 px icon strip and back. Without a choice it starts collapsed from 681 to
1000 px of window width and wide above that. A choice lasts until the page is
reloaded. In the strip, Running is a bar at the left edge and an update is
a dot; the words stay in each icon's accessible name and tooltip. The storage
block has no room there and is hidden. Rook shows the tooltip in the footer,
because it can't draw over an app view. Frames `#h52`
(dark), `#h53` (light) and `#h54` (Rook) start collapsed, and show a sample
update waiting on Git.

### Room

The sidebar is 254 to 308 px wide (21% of the window), and 226 px at 1050 px
and narrower. Panes are at least 320 px wide, and dividers 1 px on the web and
9 px in Rook (17 px there on touch and in windows of 900 px or less).

| Window | Sidebar | Left for panes | Needed (web / Rook) |
| --- | --- | --- | --- |
| 1280 px | 269 px | 1011 px | Two panes: 641 / 649 px |
| 1440 px | 302 px | 1138 px | Three panes: 962 / 978 px |

Three panes side by side fit beside the wide sidebar from 1218 px (1238 px in
Rook), and beside the strip from 1026 px (1042 px in Rook). Below that the desk
scrolls.

## How to look at it

Open `Hub.html` in a browser, with this folder still inside `rook/design/`. Start at `#hindex`. Choose **Hub** to return, or **More → All screens** on a phone. Browser Back follows frame changes. The gallery at `#hcomponents` uses static specimens. Use the indexed frames for interaction.

All names, figures, messages and times are samples. Leave passwords blank. This local viewer illustrates states only. It makes no network requests, launches no apps and performs no authentication, validation, backups or server operations. It stores nothing. Opening a frame resets its example. The add flow advances through a fixed address error and the Library example regardless of input. The wait, warning and copy progress are frozen.

## Revision

- Passwords uses a key and opens in a pane. The padlock is reserved for locking the Hub. Server reports health for the six built-in web apps only. The empty desk keeps eight built-ins in a centred four-by-two grid that becomes two columns in a narrow pane.
- Library is an added app, hosted on the connected server like the built-in ones. Its shelf differs from the open book for Books. It opens in a pane on the web and in Rook, with no mark of its own.
- Add an app stays last. The picker offers all eight built-in icons, a shelf and a globe. The invalid address sheet pairs a warning icon with an alert linked to Address. Its sample selects the shelf for Library.
- A direct child of the desk grows to fill it. Nested splits keep their own ratios and divider handlers. Each pane scrolls independently. Deep splits can scroll the desk at the 320 × 180 px pane minimum. A divider is a thin line that turns bright and thicker on hover and focus. On the web its grab area reaches a few pixels into the neighbouring pane. In Rook an app view would cover that, so the divider itself is wider. Among several panes, the current one has a bright top edge and a bold, underlined tab.
- Drives leads with the actual backup situation. The Main SSD figures are rows above the two backups, which are rows too. Server pairs resource figures with app health. Below 761 px of **pane width**, the two columns stack. Labels and values are separate terms and descriptions, with quiet values on the right. Long values can wrap onto a right-aligned line. App names start beside their icons.
- Back up now and the palette ask about the selected drive and show its last good copy. Back up previews copying on that drive. The example assumes one copy at a time, so both buttons explain the wait and the palette omits those commands during a run. Both confirmation actions are outlined and Cancel has initial focus. In `#h17` the server refuses a new copy during a read check. The alert sits beside Backup A’s button and is linked to it with `aria-describedby`. The two recent backups and the drive’s Up to date status still stand. Reload on either connection error shows a successful retry.
- Web uses the device theme by default. Commands can restore it. Rook is dark only. The Rook privacy screen hides the workspace while sessions stay signed in. The computer lock provides protection. The web lock has its own password states.
- In production, reserve the entire body for a titled app frame on the web or a separate browser view in Rook. The shared placeholder marks that rectangle. Hide Rook views before showing a menu, sheet, palette, confirmation or lock. Restore them after dismissal and recompute their bounds after layout changes, including collapsing the sidebar. Keep drag cues on title bars, notices in the workspace flow and Rook hints in the footer. The host must forward drag and shortcut events from native views.

## Frame index

Each entry uses the viewer hash, for example `#h14`.

| Frames | Examples in order |
| --- | --- |
| `#hindex`, `#hcomponents` | All screens, component gallery |
| `#h1`, `#h2`, `#h3`, `#h4`, `#h4a` | Empty workspace, Notes placeholder, two panes, three panes, tab drag |
| `#h5`, `#h6` | Library in a web pane, Mail load failure |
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
| `#h28` | Library added to the web sidebar, with the drawer open on a phone |
| `#h29` | Library in a dark Rook pane |
| `#h54` | Collapsed sidebar in Rook, three panes, with the hint in the footer |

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
| `#h52` / `#h53` | Collapsed sidebar, two panes |

## Keyboard, focus and dismissal

- **Alt + number** follows the current sidebar order up to **Alt + 9**. Home has no number. The default order is Notes, Mail, Git, Photos, Books, Passwords, Drives and Server. Added apps come after Passwords and shift Drives and Server along. In `#h5`, `#h28` and `#h29`, Alt + 7 opens Library, Alt + 8 opens Drives and Alt + 9 opens Server. Removing Mail in `#h8a` moves Git to Alt + 2. The drawer, palette and shortcut hints follow the sidebar.
- **Ctrl + Alt + B** collapses or expands the sidebar. It is also in Commands.
- **Alt + backslash** splits right. **Alt + minus** splits down. **F6** advances to the next pane and wraps. **Alt + W** closes the selected tab. **Alt + Shift + W** closes the pane. Closing the last one returns to the launcher.
- **Left / Right** on a tab select adjacent tabs, wrapping at either end. Drag before a tab to insert, or onto a pane to append. Commands offers move left, move right and move to next pane. Drag a divider or focus it and use arrows in five percentage point steps. Escape clears drag cues.
- **Ctrl + K** opens Commands with search focused. Type to filter. Up / Down move through results. Enter runs the focused result or the first match from search. **Ctrl + Alt + L** shows the appropriate lock. The browser or OS may reserve shortcuts.
- **Desktop order** is Hub, collapse button, Search, Home, the apps, Add an app, Drives, Server, Lock and Theme. Then, within the split tree, the selected tab, pane tools, body and its controls. Dividers sit between their branches. Notices, This space and Commands follow the desk. Only the selected tab is a Tab stop. Opening or changing a pane focuses that tab. Shift + Tab reverses the order.
- **Narrow title bars** replace five tools with one button at 440 px or less. Tabs stay on one scrolling row with the scrollbar hidden. A faded edge marks more tabs on that side. Scroll with the wheel, trackpad or touch, or select with Left / Right. Labels truncate at 200 px or the strip width, retain their full accessible name and title, and scroll into view on selection. Drive names, health names and errors wrap without truncation.
- **Phone order** at 680 px or less is Show the sidebar, Tabs, More, active body, its controls, any notice and This space. The drawer is the same sidebar, with a Close button in place of the collapse button. App and tab selection focuses the body. The drawer also closes with a left swipe or a tap on the dimmed page. Phone and coarse-pointer targets use 44 px, and so do windows of 900 px or less.
- **Dialogs** contain Tab and Shift + Tab. Add and Save focus the first text field. Validation focuses the invalid field. Remove and backup confirmation focus Cancel. Other menus and the drawer start at Close. Escape cancels the sheet, confirmation, palette, spaces list, sidebar, switcher or overflow without applying a choice. Close, Cancel and Save return focus to the original trigger, including when one panel replaced another. If the trigger is gone or a frame opened directly, focus returns to the active tab or phone body. Actions changing the workspace focus the resulting pane.
- **Outside dialogs**, Escape hides hints and dismisses a notice. The web warning focuses Stay unlocked. A key, including Escape, or pointer movement dismisses it. The web lock starts at Password, or Theme while entry is disabled. Rook starts at Show the Hub. Escape never unlocks either screen.

## Visual system and verification

Rook tokens are unchanged. Dark uses #000, #111, #191919, #232323, #303030, #787878, #B5B5B5 and #FAFAFA. Light uses #fff, #f6f6f6, #eee, #e4e4e4, #d4d4d4, #737373, #555 and #111. Geist and Geist Mono are local variable fonts covered by `../assets/OFL.txt`. Type is 12/13/15/18/26 px (21 px for the name), spacing 4/8/12/16/20/24/32, radii 8/14/pill and desktop controls 34 px. The sizes taken from Files are named at the top of `hub.css`: sidebar width, row height (32 px, 29 px in windows 750 px high or less, 44 px on touch), title bar (52 px), side room (20 px, 16 px at 1050 px and narrower) and footer (38 px). Motion is 140 ms or zero with reduced motion. Status pairs text with shape and icons.

File-only checks of this layout ran the script in Node against a small stand-in for the browser's page, not a real one: every frame in the index, `#hindex` and `#hcomponents` at wide, 681–1000 px and phone widths, and each button once. They found no script error, unnamed control, missing icon, repeated id or unbalanced tag. They can't see layout or colour. Text colours and surfaces are unchanged: calculated minimum text contrast against canvas, surface, soft and hover is 7.66:1 dark and 5.86:1 light, and control outlines reach 3.56:1 and 3.73:1. Divider lines and row lines use the quiet line colour, as before.

Checked in a Chromium browser on 2026-12-24. By eye: one and two panes, Drives, Server, the launcher, the lock, an added app in the sidebar and the collapsed strip at 1440 × 900 in dark, two panes in light, a few at 1040 × 720, and the drawer, Drives and the launcher at 375 × 812. By a script at 1440, 1280, 1020, 834 and 375 px wide: every frame opens, with no sideways overflow, no missing icon and no button without a name. The same script ran again after the hosted-only change, at the same five widths, with the same result; `#h5`, `#h7a` and `#h29` were looked at again at 1440 px, and `#h7a` at 375 px. The check of 2026-12-23 was of the previous layout, with the icon rail and cards.

**Not checked:** by eye, the other frames and most of the light theme; a sidebar with more apps than fit; dragging tabs and dividers, and whether a divider is easy to grab over a real app frame; focus outlines and tooltips; the drawer's slide and swipe; a screen reader, a real phone or touch screen, every keyboard path, whether a browser or desktop takes Ctrl + Alt + B first, WebKitGTK (the browser engine Rook uses), Rook's separate app views, and full WCAG conformance.
