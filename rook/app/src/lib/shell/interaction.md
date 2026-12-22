# Keys, focus and motion in the shell

What the built shell does. It follows the pattern of the Git screens' spec in
`rook/design/handoff-git-readme.md`. The handoff has no such spec for the main
screens; it gives each component one line of keys in `rook/design/Rook.html`
(`#vcomponents`).

## Focus order

Tab goes through the sidebar (New session, the list of sessions as one stop, Show
more sessions if there are more, then Chat and each section), the content, Approvals if there are any, the composer's text box, the
composer's tools and the status line. Shift+Tab goes back. This is document
order. The logo and the breadcrumb are not controls. The conversation sets
`tabindex` to 0, so that the arrow keys, Page Up and Page Down can scroll it. In
the list only one button has 0: the one with the focus, or else the open session, or
the first folder if that session is hidden.
The composer's row ends with Stop, while an answer is written, and Send.

## Keys

| Surface | Keys |
|---|---|
| Sidebar item, button | Enter or Space activates |
| Composer | Enter sends, Shift+Enter makes a new line. Enter that ends an input method's word doesn't send, and Enter held down sends once. While nothing can be sent, Enter does nothing and the text stays; the hint under the box, read out with it, says why. After text from `rook --ask` came, Enter doesn't send until you press Send or empty the box, and Send does nothing for the first second. Both do nothing for a second after another session came on the screen, if the box holds text or you were typing; if you type on, until you pause for a second. |
| List of sessions | Up and Down move by one through the folders, their "New session in …" buttons and the sessions, Home and End to the first and last one shown. Enter or Space opens a session, starts one, or hides and shows a folder's sessions |
| Git page | Host: the keys of a native select. Repository: Enter or Space opens the list, typing in its search narrows it, Tab goes to the repositories, Enter or Space chooses one |
| Escape | In the folder choice of a new session or a relink, the Git page's repository list and its GitHub-only question: closes it and changes nothing. Elsewhere it does nothing |

## Where focus goes

- **Opening a section or Chat:** focus stays on the sidebar item.
- **Try again on a section that did not load:** the button goes away, so focus
  moves to the current section in the sidebar. This is the handoff's rule for an
  opener that disappears.
- **Send, Stop, Ask again, Try again and the buttons of a notice in the chat:**
  focus moves to the text box, because the button goes away or is turned off. The
  same if the answer ends while Stop has the focus.
- **Opening a session from the list:** focus stays on it.
- **New session:** to the folder choice. Cancel and Escape lead back to the button,
  and Start session to the text box once the session is open.
- **New session in a folder of the list:** to the text box once the session is open.
  If none was started, focus stays.
- **Relink…:** to the folder choice of the form that takes the notice's place, and back to it if the relink fails. Relinking,
  Cancel and Escape lead to the text box, and so does a folder that comes back while
  its notice has the focus.
- **Show more sessions:** to the first one that was added.
- **Go to the newest message, and Show earlier messages once all are shown:**
  focus moves to the conversation.
- **Repository on the Git page:** to the search. Choosing one and Escape lead back to
  the button.
- **Try again on the Git page:** stays, or moves to the host switcher if the button
  goes away.
- **The GitHub-only question:** to Cancel, and back to what opened it.

## What a screen reader is told

That an answer begins, waits for a permission or has ended, and how, and that
`rook --ask` added text. After a session is opened: its title, its folder or Home
with broad access, and whether it is answering. An answer's text isn't read out while it is written; it
is in the conversation to be read.

On the Git page: the chosen repository and host after each change, how many
repositories a search leaves, and what is wrong with a host.

## Motion

- Hover and press backgrounds fade over `--ease`: 140 ms, or 0 under reduced
  motion.
- The loading ring turns once a second and stands still under reduced motion.
  The text beside it says what is loading.

## Not specified yet

Focus and Escape for menus, other pickers, dialogs, drawers, approval cards and quick
ask are written with the views that build them.
