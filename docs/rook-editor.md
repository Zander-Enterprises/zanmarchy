# Rook's editor backend (ED2)

The editor's two commands are in `rook/app/src-tauri/src/editor/`. Both run off
the main thread. The page names a session and a path relative to the session's
project; it never supplies the project's folder. The policy entry point is
`rook/app/src-tauri/src/policy/editor.rs`, which uses the engines' `resolve`,
`Secrets::refuse`, and sign-in ask list. Save and the editor page are later
steps.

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
- Saving files, the editor page, and everything from ED3 onward are not part
  of this step.
