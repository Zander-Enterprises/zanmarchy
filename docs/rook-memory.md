# Rook's memory (issue #211)

Each new chat starts empty, so the owner explains the same things again. Memory
is a set of short notes that belong to Rook, the same whichever engine answers.

**Chats get the notes; none is saved from a chat yet.** The backend is
`rook/app/src-tauri/src/memory/`, `store/notes.rs`, `chat/notes.rs` and
`chat/prompt.rs`; the page is `rook/app/src/lib/memory/Memory.svelte`, and the
line under an answer `rook/app/src/lib/chat/UsedNotes.svelte`.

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

## Limits

- A note can't be moved to another place. To do that, delete it and add it again.
- Notes aren't picked by how well they fit the question, and a chat has no switch
  of its own.
- Not tried with a real model or the real OpenCode, nor the line under an answer
  in a real window.
