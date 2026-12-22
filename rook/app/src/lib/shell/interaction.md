# Keys, focus and motion in the shell

What the built shell does. It follows the pattern of the Git screens' spec in
`rook/design/handoff-git-readme.md`. The handoff has no such spec for the main
screens; it gives each component one line of keys in `rook/design/Rook.html`
(`#vcomponents`).

## Focus order

Tab goes through the sidebar (Sessions if there is one, then Chat and each
section), the content, Approvals if there are any, the composer's text box, the
composer's tools and the status line. Shift+Tab goes back. This is document
order. The logo and the breadcrumb are not controls. Only the conversation sets
`tabindex` (to 0), so that the arrow keys, Page Up and Page Down can scroll it.
The composer's row ends with Stop, while an answer is written, and Send.

## Keys

| Surface | Keys |
|---|---|
| Sidebar item, button | Enter or Space activates |
| Composer | Enter sends, Shift+Enter makes a new line. Enter that ends an input method's word doesn't send, and Enter held down sends once. While nothing can be sent, Enter does nothing and the text stays; the hint under the box, read out with it, says why. After text from `rook --ask` came, Enter doesn't send until you press Send or empty the box, and Send does nothing for the first second. |
| Escape | Does nothing: the shell has no menu, picker, dialog or drawer to close |

## Where focus goes

- **Opening a section or Chat:** focus stays on the sidebar item.
- **Try again on a section that did not load:** the button goes away, so focus
  moves to the current section in the sidebar. This is the handoff's rule for an
  opener that disappears.
- **Send, Stop, Ask again, Try again and the buttons of a notice in the chat:**
  focus moves to the text box, because the button goes away or is turned off. The
  same if the answer ends while Stop has the focus.
- **Go to the newest message, and Show earlier messages once all are shown:**
  focus moves to the conversation.

## What a screen reader is told

That an answer begins, waits for a permission or has ended, and how, and that
`rook --ask` added text. An answer's text isn't read out while it is written; it
is in the conversation to be read.

## Motion

- Hover and press backgrounds fade over `--ease`: 140 ms, or 0 under reduced
  motion.
- The loading ring turns once a second and stands still under reduced motion.
  The text beside it says what is loading.

## Not specified yet

Focus and Escape for menus, pickers, dialogs, drawers, approval cards and quick
ask are written with the views that build them.
