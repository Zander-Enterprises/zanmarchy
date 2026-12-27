# Rook's memory (issue #211)

Each new chat starts empty, so the owner explains the same things again. Memory
is a set of short notes that belong to Rook, the same whichever engine answers.

**So far the notes are only kept.** No chat gets a note and none is saved from
one. The Memory page says so. The backend is `rook/app/src-tauri/src/memory/`
and `store/notes.rs`, the page `rook/app/src/lib/memory/Memory.svelte`.

## What a note is

Its text, when it was made and last changed, the chat it came from (none if it
was typed), where it belongs (everywhere, or one project folder) and whether
cloud engines may get it. Notes are in Rook's database, `rook.db`, on this PC.

- A note is **for local models only** until the owner allows it for cloud
  engines (Claude, Codex, DeepSeek). The yes is for the text on the screen: if
  the note reads otherwise by then, nothing is allowed. A changed text is for
  local models only again.
- A note from a chat **stays when the chat is deleted**, and says the chat is gone.
- A deleted or replaced text is overwritten in the database file, the same way a
  deleted chat is (`secure_delete`). As there, that does not reach the removed
  rollback journal, filesystem snapshots or other copies of the file.

## Rules for every note

`memory/rules.rs` checks each note that is saved or edited. It refuses:

- an empty note;
- one over 500 characters. Every note a chat gets takes room from the
  conversation, and local models have little of it;
- what looks like a password, key or token: a private key's first line, the
  known beginnings of service keys (`ghp_`, `sk-`, `AKIA` and others), a JSON
  web token, a password in an address, and a value written after `password`,
  `secret`, `token`, `api key` and the like.

**The check cannot catch every secret.** It misses one written with no such word
and no known beginning ("the wifi is correcthorse"), a password of letters only
after "is", one after a word in another language, one that is split or encoded,
and card numbers or other personal data. Don't write secrets in a note. It also
refuses some harmless notes, such as "secret: none".

## Which notes a chat would get

`memory::for_chat` is what the part that sends notes will call. It gives the
everywhere notes and those of the chat's own project, never another's; Home gets
only the everywhere notes. A cloud engine gets only allowed ones, with a count of
those held back. With memory off it gives none. Today only the page uses it, to
say how many notes a chat would get.

## The switch

"Memory" on the page is saved with Rook's other settings
(`settings.json`), and is on until turned off. Unlike the others it fails to
**off**, since the owner may have turned it off: with a file that can't be read
or parsed, is a link, or holds something other than true or false for `memory`,
memory is off. With no file, or a sound one that doesn't name it, it is on.

## Limits

- A note can't be moved to another place. To do that, delete it and add it again.
