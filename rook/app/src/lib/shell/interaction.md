# Keys, focus and motion in the shell

What the built shell does. It follows the pattern of the Git screens' spec in
`rook/design/handoff-git-readme.md`. The handoff has no such spec for the main
screens; it gives each component one line of keys in `rook/design/Rook.html`
(`#vcomponents`).

## Focus order

Tab goes through the sidebar (the button that folds it, Find, then Chat, Editor, Git and
the groups, or the pages of the group that is open, then Notifications and Settings), the
bar about a waiting permission if there is one, and the page. On the chat page that is the
header's buttons (Sessions, Git, Files), the conversation, Approvals if there are any, the
composer's text box, the composer's tools and the status line, where the chat's folder is
a button: it opens the system's folder chooser and starts a new chat in the folder picked
there, and never gives the open chat another folder. While the sessions panel is
open, only it can be reached: Close sessions, New session, the search box, the list of
sessions as one stop, and Show more sessions if there are more. While something is searched
for, each result and Show all chats stand in place of the list and Show more.
Shift+Tab goes back. This is document
order. The logo and the breadcrumb are not controls. The conversation sets
`tabindex` to 0, so that the arrow keys, Page Up and Page Down can scroll it. In
it, each list of what an answer read without asking is a stop as well, since a
long one scrolls by itself. In the session list only one button has 0: the one
with the focus, or else the open session, or the first folder if that session is
hidden.
The composer's tools are the mode's button, "Read without asking" or "Always
ask", where the chat offers it, then the model's button at the end of the row.
After it the row ends with Stop, while an answer is written, and Send; both are
round buttons with a drawing, named by their word. The text box shows its focus
as a line around the whole composer.

The model's button opens a list above it. The focus goes to the model in use;
Up and Down move among the models, Enter or Space chooses one, Tab goes on to
"Pin for this chat", and Escape closes the list and returns to the button. A
press or the focus anywhere else closes it too.

## Keys

| Surface | Keys |
|---|---|
| Sidebar item, button | Enter or Space activates |
| Sidebar | F, wherever it isn't a letter to type, goes to Find, and unfolds a folded sidebar until the search is over. Typing there narrows the pages, Enter opens the first one, and Escape empties the box, then leaves it. Enter or Space on a group (This PC, Systems, Hub, Settings) opens its first page and shows its pages; the group's name on top, or Escape, leads back to the whole list. The button beside the logo folds the sidebar to icons. In a narrow window it folds by itself |
| Going to the chat | Ctrl+J goes to the chat page's text box from every page, and closes the sessions panel. In an open dialog it does nothing |
| Sessions panel | Ctrl+K opens it from every page with the focus in its search box; so does "Sessions" in the chat's header. "Editor" opens it too, while the open chat has no project folder. Escape and Close sessions close it and give the focus back. Escape in a field or a question inside is theirs first |
| Bar about a permission | While the chat with the card is out of sight, or when another chat waits. Its button only shows that chat. It answers nothing |
| Chat beside the code | On the editor's page, its button at the end of the top bar or Ctrl+Shift+J shows the chat to the right of the code, with the focus in its text box, and closes it again. Closed with the focus inside it, the focus goes back to the code, or else to the file tree. Escape in its text box does the same without closing it, and answers nothing; an Escape that ends an input method's word is left to it. In a window under 1100 px both lead to the chat page, and a chat that is in use when the window gets that narrow goes there by itself, focus and all. Ctrl+Shift+J does nothing on other pages, under the sessions panel or in an open dialog, and held down acts once |
| The chat, from anywhere in the window | Ctrl+N is "New session": it opens the sessions panel and in it the choice of the folder with the focus in it, and starts nothing by itself. Ctrl+Shift+S stops the answer being written in the chat on the screen, also on another page. Alt+PageDown opens the chat below the open one in the list and Alt+PageUp the one above, also in a folder that is closed, and past either end does nothing; while something is searched for, they still walk the whole list. A chat opens as at a click on it, unsent text and all; the focus stays, or goes to the text box if it was in a card or what had it went away. None of them does anything while a dialog is open. While a card waits in the chat on the screen, only Ctrl+Shift+S is off; the others answer nothing, and the card waits in its chat. While a chat is being opened, Alt+PageUp and Alt+PageDown do nothing. A key held down acts once. None of them sends a message or answers a card. The tooltips of "New session", Stop and the chats in the list name them |
| A link in an answer | A button, so a stop for Tab; Enter, Space or a click asks "Open this link?" with the whole address. The question starts on Cancel, and Cancel and Escape open nothing. Enter never says yes, also on "Open in the browser": Space or a click does. Enter held down and the second click of a double click do nothing. An address that is refused is said to be refused, in the question |
| Composer | Enter sends, Shift+Enter makes a new line. Enter that ends an input method's word doesn't send, and Enter held down sends once. While nothing can be sent, Enter does nothing and the text stays; the hint under the box, read out with it, says why. After text from `rook --ask` came, Enter doesn't send until you press Send or empty the box, and Send does nothing for the first second. Both do nothing for a second after another session came on the screen, if the box holds text or you were typing; if you type on, until you pause for a second. |
| List of sessions | Up and Down move by one through the folders, their "New session in …" buttons and the sessions, Home and End to the first and last one shown. Enter or Space opens a session, starts one, or hides and shows a folder's sessions. Right goes from a session to its "Delete chat: …" button and Left back; Up and Down pass those buttons by. Enter or Space on one asks. The button (×) is seen on the open chat, and on a row under the pointer or with the focus, so that choosing a chat doesn't hit it. F2 renames the chat; its ✎ button, seen where × is, does the same for the mouse |
| Name of a chat | It opens with the old name selected. Enter keeps it, Escape leaves the old one, and both put the focus on the chat. Going to another control leaves the old name too. An empty name brings the automatic title back |
| Search box over the chats | Typing searches after a moment. Down goes to the first result, Up and Down move between the results and the box, Enter or Space opens one, and the search stays. Escape, the box's own × and "Show all chats" bring the whole list back, with the focus in the box |
| The question about deleting a chat | Tab moves between Cancel and Delete chat. Enter never says yes, also on Delete chat: Space or a click does. Enter held down and the second click of a double click do nothing |
| Git page | Host: radio buttons, one stop for Tab, and the arrow keys choose. Repository: Enter or Space opens the list, typing in its search narrows it, Tab goes to the repositories, Enter or Space chooses one. The edge of the left pane is a button: Left and Right make the pane narrower or wider, Home gives it its own width back. The ⓘ buttons show a note and Escape closes it |
| Git from and to a chat | The chat's header has a Git button, before Files. "Chat about this repository" is on the Git page under its bar. Both are buttons |
| Question while a model works | It comes before a Git action that asks nothing else. It starts on Cancel, Escape means the same, and Enter never says yes: Space or a click does. The warning in it, and in the other Git questions, goes and comes by itself |
| Branch menu | As the repository list. Tab also goes to a branch's Delete button and to the field for a new branch, where Enter makes it |
| Clone dialog | It opens from the repository list or the page with no repository. Host: radio buttons, as on the Git page. Typing in the search narrows the list, Tab goes to the repositories, Enter or Space chooses one. Enter held down and the second click of a double click do nothing |
| Fetch, pull and push | Buttons. In this control and the branch menu, Enter held down and the second click of a double click do nothing |
| Questions about Git: before a force-push, a deletion, a pull that Forgejo can't be asked about, the first push to GitHub, amending or undoing the last commit, discarding, deleting a stash, and closing Rook during a push | Tab moves between the safe choice and the action. Enter on a new question means the safe choice: Cancel, or Keep Rook open. A discard never confirms with Enter, and neither does deleting a stash |
| Merge view | Buttons, and a native select for the branch in the merge dialog. Stepping through that select with the arrow keys or letters looks at no branch: Enter does, or leaving the select. Ctrl+Enter in the title or description of the merge commit finishes the merge, if the button is on. In the merge view's questions Enter never says yes, also on the yes button: Space or a click does. Enter held down and the second click of a double click do nothing |
| Connect a server, in Settings | Enter in a field of the form does what its button does, once however long it is held. Buttons: Enter held down and the second click of a double click do nothing |
| Question before a disconnect | As the questions about Git: Enter on a new one means Cancel, and Escape does too |
| Apps, in Settings | Buttons: Enter held down and the second click of a double click do nothing. In the form, Enter in a field or on an icon does what its button does, once however long it is held. The icons are radio buttons: one stop for Tab, and the arrow keys choose. Escape in the form is Cancel, unless a save is running. The question before a removal is as the one before a disconnect |
| Changed files | One stop for Tab. Up and Down move between files, Home and End to the first and last one shown, Left to the file's box, which stages or unstages it, and Right back. Enter or Space opens the file, or stages or unstages it. A right click, Shift+F10 or the Context Menu key opens a file's discard menu; Up and Down move in it, Escape closes it and gives the focus back. Enter held down and the second click of a double click do nothing, on every button of the Changes view |
| Stashes | "Put changes aside…" opens a name field; Enter in it or the button puts the changes aside, Cancel closes it. A stash opens and closes by its button, and each of its files is a button. Restore and Delete are buttons; Delete asks first |
| Notifications, and Appearance in Settings | The notification switch is a checkbox: Space turns it on or off. Smaller, Larger and Normal size are buttons |
| Editor look, in Settings | Theme, size of code and tab width are native selects; wrapping, line numbers and indent guides are checkboxes: Space turns one on or off. A choice applies and is saved at once. "Back to the usual" is a button. The preview is the editor, read-only: Tab goes in and on |
| Anywhere | Ctrl with plus or equals makes everything larger, with minus smaller, with 0 normal, on the number pad too. It works with the focus in a text box or the editor, and with a dialog open |
| The open file | It scrolls by itself: a stop for Tab, with the arrow keys, Page Up and Page Down |
| Lines of a diff | One stop for Tab on each side, "Not staged" and "Staged". Up, Down, Home and End move between the changed lines, a click, Space or Enter marks one or takes the mark away, Shift with Up or Down marks this one and the next. S stages or unstages the marked lines, or the one with the focus if none is marked |
| Editor's file tree | One stop for Tab. Up, Down, Home and End move, Right opens a folder or goes into it, Left closes it or goes to the one that holds it, a letter jumps to the next name that starts with it. Enter or Space opens a file and puts the focus in it, or opens and closes a folder |
| Editor's tabs | One stop for Tab on the open tab; the × is for the mouse only and is out of the tab order. Left, Right, Home and End switch, Delete and Ctrl+W close. Each tab controls the editor's tab panel and says that Delete or Ctrl+W closes it |
| The editor | Ctrl+S saves, from anywhere in the window. With the focus on the editor's page, Ctrl+W closes the open file and Ctrl+PageUp and Ctrl+PageDown switch. Tab leaves the text. Ctrl+S and Ctrl+W do nothing while a dialog is open |
| The editor's questions | About a file that may hold secrets: starts on Cancel. About closing unsaved text: Cancel, Save and close, Discard changes; it starts on Cancel, and Enter never discards. While the file is being saved: Cancel and Close when saved, with no discard. When the save ends and text is still unsaved, the usual question comes, or, after Close when saved, the tab stays open; if nothing is unsaved, the tab closes only after Close when saved. Escape means Cancel |
| Right-click | The window's menu opens only over something that can be edited (including the editor in its shadow root) or when text is selected; elsewhere it is prevented, as it can hold Reload, which drops unsaved text. Whether it holds Reload over editable text was not tried in the built app |
| Commit box | Ctrl+Enter in the title or description commits, if the button is on. Enter alone doesn't |
| Last commit | Amend and Undo are buttons. Amend opens a form with the old message and puts the focus in its title; Ctrl+Enter there asks, if "Amend commit" is on, and "Keep the commit" closes the form and puts the focus on Amend, or on the section if Amend is off by then. Both ask before doing anything, and Enter on a new question means Cancel |
| Approval card | Shift+Tab from the text box leads into it from its end: first to Refuse, then to Allow this once, then to what the call asks for, which the arrow keys scroll. The buttons stand in the same order on screen, Refuse last. Enter or Space presses the button with the focus. A new card takes no focus, so a key pressed while it appears answers nothing, and Allow this once is off for its first second. Enter held down and the second click of a double click do nothing. Escape does nothing: it neither allows nor refuses |
| Card for a change | Its buttons are Review changes and Refuse. A change with no lines to review, because nothing would change or Rook can't show it, has only Refuse. Review changes is off for the first second. The yes, Create the file or Change the file, is only in the review, below the last line. To say yes with the keyboard: press Review changes, which puts the focus on the lines, scroll to their end, wait a second, then Tab to the button and press Space. Enter never says yes. The button is off until all of it has been in view for a second, and goes off again when it leaves the view or the window takes the focus back, changes size, or is hidden or shown; if it had the focus then, the lines take it. In the review, Shift+Tab from the text box leads to Refuse, then to the yes (or to Show more lines, while not all lines are shown), then to the lines, then to Back, then to the summary. The lines are one stop, which the arrow keys, Page Up and Page Down scroll. Enter on them does nothing |
| Editor: search in the file | With the focus on the editor's page, Ctrl+F opens a row above the text with the focus in its field, filled with the selection if that is on one line. Enter goes to the next place and Shift+Enter to the previous one, round the end of the file; the count is said. Escape closes the row and gives the focus back to the text |
| Editor: outline | For a Rust file, under the file tree. One stop for Tab; Up, Down, Home and End move, Enter goes to the item in the text, Escape goes back to the text |
| Editor: open by name | On the editor's page, also with the focus in the sidebar, Ctrl+P opens a box over the page with the focus in its text field. Typing parts of a name, split by spaces, narrows the list; Up and Down choose, Enter opens the file and puts the focus in it, and Escape closes the box and gives the focus back. Enter held down opens nothing |
| Commits in the history, and the files of a commit | One stop for Tab each. Up, Down, Home and End move between the rows shown, and Enter or Space opens one. Down on the last commit loads older ones and goes on. The message of a commit and the lines of an opened file only scroll, like the open file above |
| Escape | In the sessions panel and the sidebar: as above. In the folder choice of a new session or a relink, the Git page's repository list, branch menu, a file's discard menu, the questions about Git (a discard and a stash deletion among them), the one about deleting a chat, the one before a disconnect and the one before removing an app: closes it and changes nothing. In the clone dialog it closes it; while a clone runs it stops the clone, and the dialog stays to say how that ended. In a diff it takes away the marks. In the form that adds or changes a hub app it is Cancel, unless a save is running. Elsewhere it does nothing |

## Where focus goes

- **Opening a page from the sidebar:** focus stays on its item. Opening a group leads to the item of the page that opened, and going back to the group.
- **Files, in a chat's header:** to the tree, or to the open file if there is one.
  "‹ Chat" leads to the text box. Opening the chat beside the code leads to its
  text box, never to a card's button; a second starts again for Allow this once,
  Review changes and the yes, as on every move of the chat. Closing a tab, and answering a question of the editor,
  leads to the open file, or else to the tree. Closing a tab that is not shown brings
  it to the screen before it asks.
- **Going to the chat with Ctrl+J or the bar:** to the text box, never to a card's button.
  Allow this once, Review changes and the yes to a change wait their second again, as they
  do whenever the chat comes back on the screen. A card opens no page by itself.
- **Text from `rook --ask` on another page:** the page and the focus stay. Chat is marked
  and the text is said.
- **Choosing or starting a chat in the sessions panel:** the panel closes, and focus goes to
  the text box. If "Editor" opened the panel, the chat's files open, if it has any.
- **Try again on a section that did not load:** the button goes away, so focus
  moves to the current section in the sidebar. This is the handoff's rule for an
  opener that disappears.
- **Send, Stop, Ask again, Try again and the buttons of a notice in the chat:**
  focus moves to the text box, because the button goes away or is turned off. The
  same if the answer ends while Stop has the focus.
- **Read without asking and Always ask:** focus moves to the text box, because the
  button is turned off while the chat is loaded again.
- **A new approval card:** focus stays where it was.
- **Review changes:** to the lines of the change. Back leads to Review changes, which is
  only hidden meanwhile, so that Refuse never moves and no other button takes its place.
  In a window too short for the card, what stands above Refuse scrolls instead, so that
  Refuse and Stop stay where they were. Once Show more lines has shown the last one, to
  the lines.
- **Refuse and Allow this once, and a card that goes away or is replaced while it
  has the focus:** to the text box. So no press meant for one card reaches the
  next.
- **Deleting a chat:** to Cancel. Cancel and Escape lead back to the Delete button,
  and a delete to the session that took the chat's place in the list.
- **New session:** to the folder choice. Cancel and Escape lead back to the button in the panel,
  and Start session to the text box once the session is open. So does "Choose a folder…"
  once a folder was picked in the system's chooser; if the chooser is closed, or the
  folder can't be a project, the form stays and says why.
- **New session in a folder of the list:** to the text box once the session is open.
  If none was started, focus stays.
- **Relink…:** to the folder choice of the form that takes the notice's place, and back to it if the relink fails or once
  the system's chooser of "Choose a folder…" has closed. Relinking, Cancel and Escape
  lead to the text box, and so does a folder that comes back while its notice has the
  focus.
- **Show more sessions:** to the first one that was added.
- **Go to the newest message, and Show earlier messages once all are shown:**
  focus moves to the conversation.
- **Repository on the Git page:** to the search. Choosing one and Escape lead back to
  the button.
- **Git in a chat's header:** to the Git item of the sidebar. If nothing opens, it stays.
- **Chat about this repository:** to the text box.
- **Try again on the Git page:** stays, or moves to the host switcher if the button
  goes away.
- **The questions about Git:** to the safe choice, and back to what had the focus. A discard question and a stash-deletion question do the same.
- **Opening a file's discard menu:** to its first item, and Escape back to the file.
- **Putting the changes aside, and Cancel:** to the name field, and Cancel back to the button.
- **Connect a server:** Change connection… leads to the address, and Cancel back to the
  button. A connect or a disconnect that takes away what had the focus leads to the
  line that says whether a server is connected. A refused address or token takes it to
  that field. The question before a disconnect starts on Cancel, and Cancel and Escape
  lead back to Disconnect…. So does a disconnect that fails and leaves the button. A
  button that waits for something to run looks disabled and keeps the focus. If focus has
  moved elsewhere meanwhile, it stays there.
- **Connect a server, when the setting can't be read:** after a connect or a disconnect,
  focus goes to the heading of the block. After "Try again" it goes to the line that says
  how the setting stands, or stays on "Try again" if reading fails once more.
- **Apps:** Edit… and Add an app… lead to the name, and Cancel and a save back to the
  button. While a form is open the other buttons of the block are gone. A refused name or
  address takes focus to its field. The question before a removal starts on Cancel, and
  Cancel and Escape lead back to Remove…, as does a removal that fails. A removal leads to
  Edit… of the app now in its place, of the last app if that place is gone, or to Add an
  app… if none is left. A button that waits for something to run looks disabled and keeps
  the focus. If focus has moved elsewhere meanwhile, it stays there. After "Try again" it
  goes to the heading of the block, or stays on "Try again" if reading fails once more.
- **The clone dialog:** to the search. A chosen repository takes it to its name, Back to
  the list to the search, a running clone to the line that says what is cloned, and a
  clone with submodules to Close. Try again goes to the search once its button has gone.
  Closing leads back to what opened the dialog, or to the repository button if that has
  gone.
- **Fetch, pull, push and their Stop:** to the whole control, because the button goes
  away, and never to a button that does something else.
- **The merge dialog:** to the branch select if no branch is chosen yet, else to Cancel.
- **A step of a merge:** to the whole control if its button goes away, never to a button
  that does something else, with two exceptions. A settled file leaves the list, and
  focus goes to the first button of the file now in its place, or to the count of files
  when none is left. A merge that has just stopped takes it to the count.
- **Branch menu:** to the search. A switch, a new branch and Escape lead back to the
  button. If the switch to a new branch is refused, focus stays in the menu.
- **Opening a changed file:** stays in the list.
- **Staging or unstaging lines or a part:** to the changed line that is now in the
  place of the one that had the focus. If there is none, to that side of the diff, or
  to the view if the side has gone.
- **Staging a file from the list:** stays on its button.
- **Commit, Stop and I have looked:** to the title, because the button is turned off or
  goes away.
- **Show more files, and Show more lines:** to the first one that was added.
- **A stash opened, a file in it, restore and delete:** opening a stash or a file stays on its button. After a restore it stays on Restore, and after a delete it goes to "Put changes aside…".
- **After a discard:** to the line or file that is in its place, or to the view. A discard that has to be asked about again starts on Cancel.
- **In the history:** opening a commit or a file stays in the list, and the page scrolls
  the list to the top, so that what opened below it is seen. Show older commits
  and Show more files go to the first one that was added. Show more lines stays, or
  moves to the lines once all are shown. Back to the commits goes to the chosen
  commit. If older commits can't be loaded, or a new history takes away what had the
  focus, it goes to the list of commits. The rest of a double click, and Enter held
  down, do nothing on a button, because the first press can have moved the list.

## What a screen reader is told

That an answer begins, waits for a permission or has ended, and how, and that
`rook --ask` added text. On another page, the sidebar's Chat is described, and
it is said, that Rook is answering or waits for a permission; Chat is marked for both,
and for text that was not sent. The rest of the above, such as how an answer
ended or that a chat was deleted, is said there too, and not
again when the chat opens. The sentence that says which reads ask first, when it
changes; the mode's button is read with it. An approval card is a group named by what it asks, in the
region "Approvals"; Refuse is read with that name, and Allow this once with what a
yes does. Review changes is read with how many lines would be added and removed, what they
don't show, the warning if there is one, and that the yes is below the last line. The yes to a
change, Create the file or Change the file, is read with the same, then what it lets Rook
write, and "It turns on after a second fully in view.", which is also written above it. The
lines
are a group named "What would change in" and the file's name; each says whether it is added
or removed and its number, and a marked character is read as what it is, such as "hidden
character U+202E". After a session is opened: its title, its folder or Home
with broad access, and whether it is answering. After a chat is deleted: its title, and the
session that opened in its place, if it was the open one. The question about deleting is read
out with the chat's title, its folder and what goes. An editor tab says that Delete or Ctrl+W
closes it. An answer's text isn't read out while it is
written; it is in the conversation to be read.

On the Git page: that a model works in the folder, in a question, and that it no longer
does; why no chat was opened; the chosen repository and host after each change, how many
repositories or branches a search leaves, what is wrong with a host, the next step, what
runs and what came of it, but not each percent. In the clone dialog: how many repositories
a search leaves, that a chosen one is being checked, with a chosen one's name what each
host offers, such as that it is already on this PC or why it can't be cloned, what is wrong
with a host, which part of the clone runs but not each percent, why it failed, and that a
finished one is there when the dialog stays. In the merge view: what a merge would do
before it starts, how many files are left to settle, the next step once none is, and that a
refused merge did nothing. Finish the merge is read out with the reason why it is off. In
its Changes view: what
was staged, that a file is open, changed or has no changes any more, why something was
refused, that something else changed what is staged, that a commit runs or stops, and
what became of it, the same for an amend and an undo, and that the last commit has changed
while its new message was being written. Title, description and Commit are read out with the
reason why Commit is off, and Commit with what goes into it. The amend form's fields and
button are read out with the reason why it is off, and Amend and Undo with why they are off,
or with what they do. Of what a failed hook
wrote only the first line is read out; the rest is a stop of its own. In its History
view: how many commits are listed, that a commit or file is open, that the history has
changed (not when only marks did), and whether the identifier was copied.

On the Settings page: that the setting is being read, connected or disconnected; the
line that takes the focus then says how it stands. Why something failed, and why a
saved connection can't be used. The notes about an unencrypted address and about
removing the saved token are read with their fields, and the first also with the
line that says which server is connected. Under Apps: that a save or a removal runs,
then the app's name and that it is saved or removed, from a live region that is there
before its words change; and why something failed. What an address may be, what emptying
it does and that the saved one can't be used are read with the address field.

## Motion

- Hover and press backgrounds fade over `--ease`: 140 ms, or 0 under reduced
  motion.
- The loading ring turns once a second and stands still under reduced motion.
  The text beside it says what is loading.

- The sessions panel appears and goes at once.

## Not specified yet

Focus and Escape for menus, other pickers, dialogs, drawers and quick ask are
written with the views that build them.
