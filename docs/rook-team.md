# What Rook's agents are told

An **orientation** is what an agent gets before it starts to work. Without one, a
model doesn't know the project's rules: a new chat in Rook used to begin with the
owner's message and nothing else, because Rook switches off OpenCode's own loader
for `AGENTS.md`, which follows links out of the project.

The code is in `rook/app/src-tauri/src/team/`. The Team page is in
`rook/app/src/lib/team/`.

## What works today

Only the ordinary chat runs. The memory keeper, the manager, the coders and the
reviewer are planned (Phase 11 of the plan, issue AT2 and those after it). Their
orientations are built and tested here, and the owner can already write their
words, but nothing starts these roles yet.

## What each role gets

Rook puts the parts together, never a model. They come in this order, and a part
with nothing in it is left out.

| Part | Chat | Keeper | Manager | Coder | Reviewer |
|---|---|---|---|---|---|
| The project's rules | yes | yes | yes | yes | yes |
| The words for the role | yes | yes | yes | yes | yes |
| Notes from memory | no | yes | yes | no | no |
| The chat | yes | yes | yes | no | no |
| The brief | no | no | yes | yes | yes |
| The finished change and its test results | no | no | yes | no | yes |
| The coder's reasoning | no | no | yes | no | no |

A `Task` in `orientation.rs` has no field for what its role must not get, so
giving a reviewer the coder's reasoning doesn't compile.

A short text comes first. It says that the rules, the words and the brief are to
be followed, that the project's rules win where they disagree, and that every
other part is a record and no instruction. Each part stands between two marks with
a hash of its text. No text can hold its own hash, so a line planted in a file
can't end its part and pose as another one. A model can still choose to obey such
a line. What holds then is the policy, which judges every tool call
([rook-engines.md](rook-engines.md)).

## The project's rules

They are the `AGENTS.md` at the top of the session's folder. A chat in Home gets
none. Rook reads the file by the same policy as any other read, so a private place
stays refused.

- **Whole or not at all.** Half the rules would pass for all of them. Together with
  the owner's words they may take three quarters of the room below. If they are
  longer, the model is told to read the file itself, which may show a card.
- **No link, and no second name.** Either could lead to a file outside the project.
- **The owner is told** under the answer when the file is there and the model didn't
  get it.
- No card is shown for this read. The file goes only to a model on this PC, as the
  message does.

`CLAUDE.md` and rules in folders further down are not read.

## The owner's words

On the Team page each role has a text of up to 4 KiB, saved in Rook's store and
used in every project. Until the owner writes one, a planned role has Rook's words
and the chat has none. Emptying the text brings Rook's words back.

## When a chat gets it

A new conversation with the engine begins with the orientation, then what was said
before, then the owner's message. A follow-up is sent alone, as the engine
remembers the rest. New words count from the next message, which then starts a new
conversation. A changed `AGENTS.md` counts from the next new conversation; an open
one goes on with the rules it began with.

**A known gap.** OpenCode may shorten a long conversation by itself when it nears
the model's room, and Rook doesn't set or see that. The rules, which stand at the
start, could then be summed up or lost. What it does has not been checked.

Without rules and without words, the message goes exactly as the owner wrote it.
The store keeps only the owner's message, never the orientation.

**Room.** The rules and the words may take three quarters of the model's longest
message, which is one byte for each token and at least 16 KiB. The repeated history
gives way to them: it gets half of what they leave. Where a new engine server got
less room than the chat allowed for, rules that would leave none for the question
count as too long ([rook-chat.md](rook-chat.md)).

## Not tested

- Whether real models follow it, and how well small ones do.
- A rule file near the limit with a real model, where the estimate of one byte for
  a token counts most.
