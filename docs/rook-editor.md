# Rook's editor backend (ED3)

The editor's three commands are in `rook/app/src-tauri/src/editor/`. All run off
the main thread. The page names a session and a path relative to the session's
project; it never supplies the project's folder. The policy entry point is
`rook/app/src-tauri/src/policy/editor.rs`, which uses the engines' `resolve`,
`Secrets::refuse`, and sign-in ask list. The editor page is a later step.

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
  chat's own tests cover most of these. The editor page and everything from ED4
  onward are not part of this step.
