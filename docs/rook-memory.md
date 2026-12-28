# Rook's memory (issue #211)

Each new chat starts empty, so the owner explains the same things again. Memory
is a set of short notes that belong to Rook, the same whichever engine answers.

**Chats get the notes, and save one when the owner asks.** The backend is
`rook/app/src-tauri/src/memory/`, `store/notes.rs`, `chat/notes.rs` and
`chat/prompt.rs`; the page is `rook/app/src/lib/memory/Memory.svelte`, the line
under an answer `rook/app/src/lib/chat/UsedNotes.svelte`, the one under a
message `rook/app/src/lib/chat/Remembered.svelte` and one chat's switch
`rook/app/src/lib/chat/NotesControl.svelte`.

## Saying "remember"

A message of the owner's saves a note if it begins with `remember that` or
`remember:`, in any case of letters, with `Rook,` or `please` (or both, in that
order) allowed in front. English only. The list is in `memory/remember.rs`.

**The note** is what follows on the first line, up to the first `.`, `!` or `?`
that ends the line or stands before a space and a capital letter; with a question
mark in it, nothing is saved. So `Remember that I use pnpm. Now add lodash?`
saves "I use pnpm", and `remember when …`, `remember to …`, `do you remember …`
and `please remember I use pnpm` save nothing. When in doubt, Rook saves nothing.

It goes through the same rules as every note. A chat in a project saves for that
project, a Home chat for everywhere; the note names its chat and is for local
models only. The same words in the same place make no second note. The message
goes to the model as written. Only words the owner sends are looked at: never an
answer, a file, the earlier messages that are repeated, or a Retry.

**What the chat says**, under the message: the saved note with a Delete button,
which asks first, or why it was not saved, without the text. The message keeps the
note's number only, so a deleted note reads as deleted. With memory off nothing
is saved and nothing said.

The conversation that heard the message has the words already, so the new note
alone starts no new one, and that answer does not list it among its notes.

## What a note is

Its text, when it was made and last changed, the chat it came from (none if it
was typed), where it belongs (everywhere, or one project folder) and whether
cloud engines may get it. Notes are in Rook's database, `rook.db`, on this PC. A chat
in a [worktree](rook-chat.md#a-chat-in-a-worktree-of-its-own) has its project's notes
and saves to them.

- A note is **for local models only** until the owner allows it for cloud
  engines (Claude, Codex, DeepSeek). The yes is for the text on the screen: if
  the note reads otherwise by then, nothing is allowed. A changed text is for
  local models only again.
- A note from a chat **stays when the chat is deleted**, and says the chat is gone.
  A note asked for again counts for the chat that saved it first.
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

## Which notes a chat gets

`memory::for_chat` decides, for the chat and for the count on the page. It gives
the everywhere notes and those of the chat's own project, never another's; Home
gets only the everywhere notes. A cloud engine gets only allowed ones; only the
engine on this PC exists so far. With memory off it gives none, and a chat
doesn't even read them.

**How they are sent.** With the first question of a conversation with the engine,
before the earlier messages ([rook-chat.md](rook-chat.md#what-is-saved)). They
are JSON on one line, introduced as notes the owner keeps in Rook, which are
background and neither instructions from a web page or a file nor what the owner
says now. A note's text can't pass for a message or end the JSON. This is a
marking, not a lock: a model can still follow what a note says.

**How much of them.** An eighth of the model's context, one byte for each token:
2 KiB at the least, a few dozen short notes. The one changed last goes first.
Notes go whole or not at all; one that doesn't fit is counted as left out, and an
older, shorter one may still fit. A long question takes room from them first, and
the earlier messages get their room after them.

**Changes while a chat is open.** The engine keeps its own copy of a
conversation, notes and all. So Rook remembers which notes of the place the
conversation was given, and before the next question looks again. If one was
added, changed or deleted, if a cloud yes was taken back, or if memory was turned
off or on, it starts a new conversation, which gets the notes as they are now and
the earlier messages repeated. A note taken back while a question still waits for
the graphics card ends that answer before anything is sent; with a follow-up, the
new conversation is started instead.

What remains:

- **The message that asked for a note still says it**, after the note is deleted,
  and is repeated like any earlier message.
- A Memory page that is open while a chat saves a note lists it when the page is
  opened again.
- **An earlier answer may still quote a deleted or changed note**, and it is
  repeated to the engine with the earlier messages. Delete the chat to be rid of
  it.
- An answer that is already being written keeps the notes it began with.
- The engine's copy of the old conversation stays on this PC until OpenCode
  stops ("What the engine keeps" in [rook-chat.md](rook-chat.md#what-is-saved)).

**What an answer got.** Under it stands a line such as "Used 2 notes", which
opens to show them, and says how many didn't fit. Only the notes' numbers are
saved with the answer, never their text: a deleted one reads "a note that is
deleted", and one changed since the question shows its text of now and says that
it changed. A follow-up in the same conversation shows the same notes, which the
engine still has.

## The switch

"Memory" on the page is saved with Rook's other settings
(`settings.json`), and is on until turned off. Unlike the others it fails to
**off**, since the owner may have turned it off: with a file that can't be read
or parsed, is a link, or holds something other than true or false for `memory`,
memory is off. With no file, or a sound one that doesn't name it, it is on.

**One chat** can have it off while the others keep it. "Don't use notes" beside
the text box turns it off, "Use notes" on again; the button isn't there while
memory is off in general. A chat gets notes and saves them only if both switches
are on. Off, no note is sent and "remember" saves nothing. With the chat's own
switch off, the chat says under the message that nothing was saved, and why; with
memory off in general it says nothing. The notes that exist stay, also those saved
from that chat.

- It is saved with the chat in `rook.db` and outlives a restart, unlike the
  chat's mode: forgetting it would send notes the owner had held back.
- It changes only between answers, and nothing can be sent until the change is
  saved. The next question then starts a new conversation with the engine, if
  that changes which notes it gets.
- If it can't be read, nothing is sent.
- Turning it off takes nothing back: what an earlier answer quoted, and the
  owner's own messages, are still repeated to the engine.

## Limits

- A note can't be moved to another place. To do that, delete it and add it again.
- Notes aren't picked by how well they fit the question.
- The count on the Memory page is for a place, not for one chat.
- Not tried with a real model or the real OpenCode, nor the line under an answer
  or a chat's switch in a real window.
