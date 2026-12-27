# Rook's editor (ED3 and ED4)

## The page (ED4)

A chat that works in a project folder has a **Files** button in its header. A Home
chat and a chat whose folder is gone have none. The button opens the editor
(`rook/app/src/lib/editor/EditorPage.svelte`), and so does "Editor" in the sidebar.
If the open chat has no files to show, "Editor" asks for a chat that has.
"‹ Chat" and Ctrl+J lead back.

The button at the end of the top bar, and Ctrl+Shift+J, show the same chat beside
the code, and close it again. It is closed until the owner opens it. Escape in its
text box goes back to the code. In a window under 1100 px the button leads to the
chat page. What this means for approval cards is in
[rook-chat.md](rook-chat.md#the-screen). The column is laid out by
`shell/Shell.svelte`; its width is `--editor-chat` in `tokens.css`. No test lays a
window out. By eye, in Rook's own window, a card that asks to read a file fits the
column down to a window 600 px high.

All logic is in `editor/files.svelte.ts`: tabs, unsaved text, saving, the
questions and "changed on disk". It outlives the page, so leaving loses nothing.
Open files are kept by chat and folder. If the chat gets another folder, tabs with
unsaved text come along, marked as changed on the disk. A tab whose file
is being saved cannot be discarded until the save ends.
`CodeEditor.svelte` keeps each tab's cursor, scroll place and undo history.

The open files and the tree are read again when the page opens, when the window
gets the focus, and after each write or undo of any chat (`editor/chatWrites.ts`
hears the chat's `changed` event). The last one is needed with the chat beside the
code: a yes to a change never takes the focus from the window. A file without
unsaved text shows the new version at once; one with unsaved text keeps it.

A tab whose file changed on the disk offers "Keep mine", "Take the disk's" and
"Compare". After taking the disk's text, Undo brings the owner's text back; it
then counts as unsaved, and a save goes by the disk's new stamp. A carriage return
inside a line (mixed line breaks or a lone CR) is marked, and End, Shift+End
and a click behind the line stop before it, while other keys can pass it;
what is saved is byte for byte what the file held, plus what was typed.

Ctrl+P opens a file by parts of its name (`editor/OpenByName.svelte`). The list
comes from `editor_files` each time the box opens, and the page searches it: every
part must be in the path, files whose own name holds them all come first, then
shorter paths. The first 50 matches are drawn.

Ctrl+F searches in the open file (`editor/FindBar.svelte`), whatever the case of
the letters, and counts up to 10,000 places. It only reads the text.

A file is coloured by its name (`editor/language.ts`), with CodeMirror's list of
languages (`@codemirror/language-data`); `.svelte` is coloured as HTML. The list and
each language are loaded from Rook's own files only when a file needs them. The text
shows at once, plain, and the status bar names the language once it is there, or says
that it did not load. Only the colouring, indenting and folding of a language are
used, not its own keys or typing habits.

Blocks fold where the language can tell them apart, but not in Compare, where a fold
could hide a marked line. A Rust file has an outline under the file tree
(`editor/outline.ts`): its functions, types, constants and modules with their lines,
from the parser that also colours the code.

The look is the owner's choice (`editor/look.svelte.ts`), and open editors follow it
at once: a colour theme, the size of code, a tab's width, wrapping, line numbers and
indent guides. The usual theme is "Dark"; "Rook" is the earlier look. A theme is a
set of tokens at the end of `tokens/tokens.css`, and a test holds every code colour
to a contrast of 4.5 to 1. Guides (`editor/guides.ts`) step by the smallest indent in
the file's first 200 lines. The bracket beside the cursor and its partner are marked.

"Compare" marks each line that only one side has: a `+` beside it, a frame round
it, and "Only in yours:" or "Only on the disk:" for a screen reader. The lines
come from `editor_compare(mine, disk)`, which uses the line search of the chat's
change cards (`change/diff.rs`) and answers `{ kind: "marked", mine, disk }`
with line numbers, or `{ kind: "too_much", reason }` when more than 2,000 lines
differ or the search would take too long. Then nothing is marked and Compare
says why. A line's ending is part of the line, so a line that differs only in
that is marked.

Beside the line numbers, marks show what differs from the last commit
(`editor/gitMarks.ts`): a solid bar for an added line, a broken bar for a changed
one, and an arrowhead where lines were removed, each also in words for a screen
reader. They compare the text in the editor, saved or not, and follow typing
after a short pause, a tab switch and the window getting the focus. Where there
is nothing to compare with, there are no marks and no message
(`editor_marks` below). Compare has its own marks and none of these.

On the Git page, a chosen changed file has "Open in the editor" when a chat's
project folder holds it and the file is there. It shows that chat's files with
the file open; if several chats hold it, the one used last. A deleted file, a
submodule, a repository inside this one, and a name that isn't UTF-8 don't have
it (`editor/fromGit.ts`).

Keys are in `rook/app/src/lib/shell/interaction.md`.

### Settings

"Editor look" in the Settings group sets the theme, the size of code, the tab width,
wrapping, line numbers and indent guides, shows them on a made-up sample, and has
"Back to the usual". The look is kept in Rook's `settings.json` under `editor`
(`editor/look.rs`, commands `editor_look` and `editor_look_set`); a value that
makes no sense gives the usual one for that setting alone. The window reads it
once as it opens (`settings/lookSettings.svelte.ts`). A save that fails is said,
and the choice holds until Rook closes.

### Limits

- Unsaved text is only in memory. Closing Rook's window asks first, but a crash, a
  signal or a restart of the PC loses it.
- A file whose name the list of languages doesn't know is plain text.
- Only Rust files have an outline.
- How fast typing is in a large file has not been measured. CodeMirror parses in
  steps and the guides are worked out only for the lines in sight.
- Compare marks whole lines only, not what differs inside one. When the disk's
  version asks first, Compare only says it can't show it; "Take the disk's" asks.
- After taking a disk version with other line breaks (Windows or Unix), the text
  that Undo brings back has the disk's kind.
- A refused entry in the tree has one general reason, since the listing gives none.
- A file Rook refuses is not offered to Sublime Text, which the plan asked for:
  there is no command for that.
- When a chat gets another folder, an unsaved tab stays with the old one if the new
  one has unsaved text under the same name; it shows again only there. A save already
  sent before the folder changed can still reach the backend; one that has not yet
  been sent is refused once its folder is no longer the chat's.
- Not tried with a screen reader. Scroll place is kept by
  CodeMirror's own snapshot and no test covers it, since the test window has no
  layout.

## The backend (ED3)

The editor's commands are in `rook/app/src-tauri/src/editor/`. The file commands
run off the main thread. The page names a session and a path relative to the session's
project; it never supplies the project's folder. The policy entry point is
`rook/app/src-tauri/src/policy/editor.rs`, which uses the engines' `resolve`,
`Secrets::refuse`, and sign-in ask list.

## `editor_list(session, folder)`

- `session` is a store session number.
- `folder` is a path relative to that session's project; `""` means the
  project's folder itself. An absolute path or one with `..` is refused.
- The session must be a project session whose folder is neither Home nor a
  folder that holds Home, and still is the project of that name: one replaced by
  a link is refused by the chat's own rule (`check_project`). The folder comes from the store, never from the page;
  a link in it that leads into another session's project is outside the folder
  and is refused.
- The answer is `{ entries: [{ name, path, kind, refused? }], cut }`. `path` is
  relative to the project, `kind` is `"file"` or `"folder"`, and `.git` is left
  out. Folders come first, then names in byte order. `refused` is left out
  unless it is `true`.
- Entries the policy refuses have `refused: true` and cannot be opened. An
  entry whose link leads outside the project (always shown as a file, since
  nothing outside is looked at), or whose name is not UTF-8 or
  cannot be shown faithfully, is also refused.
- At most 5,000 entries are returned. If there are more, `cut` is `true` and
  the rest are left out.

## `editor_files(session)`

The names for "open by name": `{ files: [path], cut }`, the shallow ones first.
Each folder is judged as `editor_list` judges it, and refused entries are left
out. Files that would ask first, such as `.env`, are named; opening one asks.

- `.git` is left out, and so is what Git ignores, as `git ls-files --others
  --ignored` tells it in the project's folder.
- **Limit:** where Git can't say (no repository, repository settings Rook won't
  run Git with, more than 3 seconds, or a project that a repository around it
  ignores as a whole), folders named `node_modules` or `target` are left out
  instead. A repository inside the project keeps its own ignored files in the list.
- **Limit:** a folder reached through a link is not entered. What it holds is
  named where it really is, if that is in the project.
- At most 20,000 files, 32 folders deep, in 5 seconds. `cut` says that a limit
  was reached or a folder could not be read.

## `editor_open(session, path, confirmed)`

- `session` and `path` are as above; `path` may not be absolute, contain `..`,
  or be empty. Each part of `path` must also be a name Rook can show faithfully.
- The answer is `{ kind: "text", text, stamp }`, `{ kind: "ask", file }`, or an error
  with a plain reason.
- `stamp` is one opaque string holding the device, inode, size, change time in
  nanoseconds, and a SHA-256 of the bytes read. It changes when the file's text
  changes.
- Refusals include: a Home session or a folder holding Home; a path outside the
  session's project after following links; a file on the policy's deny list
  (by name, real path, identity, or a link to it); a device or pipe; a folder;
  a missing file; non-UTF-8 bytes or a NUL byte; and a file larger than 2 MiB.
- A file that may hold a sign-in, such as `.env`, or one with a second name,
  returns `{ kind: "ask", file }`. After the owner's yes, send that `file` as
  `confirmed` (else `null`). It names that very file: if the path leads to
  another one by then, the answer is a new question. The deny list still applies.
- The file is opened from the judged identity without following a last link
  or blocking on a pipe. Files of exactly 2 MiB open; text is returned byte for
  byte, including Windows line endings.

## `editor_marks(session, path, text)`

- The answer is `{ added, changed, removed }`, lists of line numbers of `text`
  from 1, or `null`. `removed` names the line that committed lines were removed
  just before, one past the last line at the end. A block that both removes and
  adds lines counts its added lines as changed. No committed text is returned.
- `path` is judged as `editor_open` judges it, with no yes: a file that is
  refused or asks first gives `null`. So do a missing file and a folder. For a
  link within the project, the file it leads to is compared.
- The committed text is read by `git/committed.rs` with `ls-tree` and
  `cat-file`, under the rules in `docs/rook-git.md`: no hook, filter or text
  converter runs, nothing is fetched, and a repository whose own config names a
  program is not read.
- `null` also when the project's folder is not itself the top of a repository
  (Git is not let look above it, and repositories inside the project are not
  entered); the path isn't a plain file in `HEAD` (new, renamed or not yet
  committed); either side is over 2 MiB; the committed file holds a NUL byte or
  is a Git LFS pointer; more than 2,000 lines differ; or Git is missing, fails,
  or takes more than 3 seconds. The first request also looks for Git, which may
  take up to 10 seconds of its own; the Git found is kept while Rook runs.
- Where the committed file has no Windows line breaks, `\r\n` in `text` counts
  as `\n`, since Git may check files out that way. Other conversions that Git
  would make (`working-tree-encoding`, filters set for the whole PC) are not
  made, so such a file can show every line as changed.
- As on the Git page, a `.git` file in the project that names a repository
  elsewhere is followed, which is how a linked working tree works. Only line
  numbers of the given text come back from it.

## `editor_save(session, path, text, stamp, confirmed)`

- `session`, `path` and `confirmed` are as in `editor_open`. `text` is the
  whole new text; `stamp` is the string `editor_open` or the last save gave.
  The bytes written are exactly the bytes of `text`: no line ending is changed
  and none is added.
- The answer is `{ kind: "saved", stamp, file }`, `{ kind: "changed" }`,
  `{ kind: "ask", file }`, or an error with a plain reason. Only `"saved"` means
  that the new text is on the disk. `stamp` names the new version. A save makes a
  new file, so after a yes `file` is what to send as `confirmed` from then on;
  otherwise every save would ask again. It is null when nothing was asked.
- The project folder is found as `editor_open` finds it, then the path is judged
  by `Policy::judge_editor`, a folder is refused, the file is read through the
  judged handle and its whole stamp is compared with `stamp`. A different file,
  a changed file, or a deleted file gives `"changed"`. A file that may hold a
  sign-in asks first, by the same rule as `editor_open`; the yes is only for
  that `file`.
- Refusals, with nothing changed: a file with more than one hard link; anything in
  a `.git` folder; text over the 2 MiB limit; text holding a NUL byte; a file named
  like Rook's own or Git's leftovers (`.rook-*`, by the rule in
  `policy/changes.rs`); a file a login uses, which could stop signing in to the PC
  (`policy/login.rs`); a file with a
  group, access list or other attribute that the new one can't be given. Where a swap isn't safe is decided by the chat's own rule
  (`change/place.rs`): another drive than Home's, a network folder, a read-only
  file or folder, another user's file, a special permission such as setuid. The
  engine-only rules (links through the project, agent instruction files,
  `starts_programs`, Home chats) are left out, since here the owner types.
- The write is the swap in `replacer.rs`, with the new file beside the old one.
  The old version is looked at again just before it is taken out and, if it
  isn't the version that was read, the swap is put back. The saved file keeps
  its permissions, group, owner (the same user) and extra attributes, as the
  replacer does.
- When the swap was made but Rook can't tell that the new text is in its place,
  the error says so, says to keep the text in the editor, and names where the old
  version is if it was kept. The page must not drop its text then.
- **Known limit:** if Rook or the PC stops in the middle of a save, the file holds
  the old or the new text, never half of one, but a hidden file beside it,
  `.rook-write-…`, can stay with the other text or
  a part of the new one. Nothing tells the owner of it, and the
  editor keeps no record, unlike the chat's changes.

## `editor_unsaved(count)`

The page sends how many files, over all sessions, have text that isn't saved, once
at its start and whenever that number changes. The backend only keeps the number;
`closing::ask_first` holds the window open while it is not zero and asks before
closing, but a crash, a signal or a logout still loses unsaved text.

## What is not tested

- A file changed between the policy judgment and the open is refused if its
  identity is no longer the judged one, and a change during the read is
  refused. No test swaps the file at either of those moments.
- A real device node cannot be made in a temporary folder without root; the
  tests use a pipe and a link to `/dev/null` for non-plain files.
- Listing a real folder with more than 5,000 entries is tested for its count
  and `cut` flag, not for a stable choice of which entries remain when the
  directory is larger than the limit.
- Non-UTF-8 file names and unreadable folders are not tested.
- The folder that was judged is held and listed, also if a link takes its place, which is
  tested. Swaps of single entries during a listing are not.
- That the commands run off the main thread is not timed; they use
  `spawn_blocking`.
- Saving does not test a swap that can't be taken back, a failed write of the new
  file, a full disk, another drive, a file of another user, or an
  error of the system while Rook looks at the file again. The replacer's and the
  chat's own tests cover most of these.
