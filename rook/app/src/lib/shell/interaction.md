# Keys, focus and motion in the shell

What the built shell does. It follows the pattern of the Git screens' spec in
`rook/design/handoff-git-readme.md`. The handoff has no such spec for the main
screens; it gives each component one line of keys in `rook/design/Rook.html`
(`#vcomponents`).

## Focus order

Tab goes through the sidebar (Sessions if there is one, then Chat and each
section), the content, Approvals if there are any, the composer's text box, the
composer's tools and the status line. Shift+Tab goes back. This is document
order; nothing sets `tabindex`. The logo and the breadcrumb are not controls.

## Keys

| Surface | Keys |
|---|---|
| Sidebar item, button | Enter or Space activates |
| Composer | Enter adds a line, because nothing can be sent yet. The design's Enter to send and Shift+Enter for a new line come with sending (#58). Until then a hint under the box, read out with it, says that nothing typed is sent or saved. |
| Escape | Does nothing: the shell has no menu, picker, dialog or drawer to close |

## Where focus goes

- **Opening a section or Chat:** focus stays on the sidebar item.
- **Try again on a section that did not load:** the button goes away, so focus
  moves to the current section in the sidebar. This is the handoff's rule for an
  opener that disappears.

## Motion

- Hover and press backgrounds fade over `--ease`: 140 ms, or 0 under reduced
  motion.
- The loading ring turns once a second and stands still under reduced motion.
  The text beside it says what is loading.

## Not specified yet

Focus and Escape for menus, pickers, dialogs, drawers, approval cards and quick
ask are written with the views that build them.
