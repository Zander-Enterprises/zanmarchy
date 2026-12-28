# What Rook's agents are told

An **orientation** is what an agent gets before it starts to work. Without one, a
model doesn't know the project's rules: a new chat in Rook used to begin with the
owner's message and nothing else, because Rook switches off OpenCode's own loader
for `AGENTS.md`, which follows links out of the project.

The code is in `rook/app/src-tauri/src/team/`. The Team page is in
`rook/app/src/lib/team/`.

## What works today

The ordinary chat, and a [job](#a-job) with a manager, coders and a reviewer. The
memory keeper is planned (Phase 11 of the plan, AT6 and AT7). Its orientation is
built and tested here, and the owner can already write its words, but nothing
starts it yet.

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
| What was wrong in the tries before | no | no | no | yes | no |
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

## A job

A long piece of work goes wrong when one model has to hold all of it. So a job
splits it: small models do small, clear tasks, and nothing counts before another
session has checked it. The owner begins one on the Team page. **Start is the
owner's yes to the whole job**, for all that is listed here and nothing else.

1. Rook makes a branch, `rook/job-<number>`, at the project's last commit, and a
   copy of the project for it. What the owner hasn't committed is not in it.
2. The **manager** reads that copy and answers with a plan: tasks with their
   files, their size, a brief, and which tasks each one waits for.
   `team/plan.rs` checks it and trusts none of it. A plan that can't be used goes
   back once, with the reason.
3. Each free **coder** takes a task that waits for nothing (`team/job.rs`). It
   works in a copy of its own, a Git worktree, and starts fresh.
4. Rook commits the coder's files, and the **reviewer** compares the change with
   the brief and the project's rules. It never sees what the coder said.
5. What passes goes onto the job's branch. What doesn't goes back to a coder with
   the findings. After two tries the task needs the owner, and the tasks that wait
   for it stay undone. The others go on.

At the end the branch is there to look at and merge on the Git page. Rook pushes
and merges nothing. Pause lets what was begun finish. Stop ends it at once, and
what was kept stays on the branch.

**A coder hands its files in as text**, whole, and Rook writes them
(`team/hand_in.rs`). An engine may offer a job's agent its `write` tool, as it
does in a chat, but there each write needs the owner's yes
([rook-engines.md](rook-engines.md)). A job has nobody to ask, so Rook refuses
every one. Text needs no tool, and a small model has less to get wrong. Each file
has to be named in the brief, and then goes the way of a change in a chat: the
same rules, the same writer. What those refuse, a brief can't allow: an
`AGENTS.md`, hooks, login files, names that may hold a sign-in. The other choice
was to say yes to a job's writes by itself, but then a file outside the brief
would be changed before anyone could compare it with the brief.

**A job is refused password lists.** A job's agent reads in its folder without
asking, and a read that [needs a card](rook-engines.md#reading-without-a-card),
such as one of `passwords.csv`, gets a no, since there is nobody to ask.

**Only Rook runs Git**, and in a job never with a hook, neither from a file nor
from Git's settings: a coder could have changed what a hook runs
(`git/copies.rs`). A commit holds the brief's files and no others. It has the
owner's name and is never signed, also where Git is set to sign: asking for a key's
password would stop a job that nobody watches.

**Where the copies are:** `~/.cache/rook-jobs`, or below `$XDG_CACHE_HOME`. Rook
keeps every engine out of `~/.local` for the login's sake, so no coder could have
changed a file there. A copy goes once its task is on the branch. One with
unfinished work stays, and the page says where. If Rook ends in the middle of a
job, the next job in that project removes the old branch's copy, so that the owner
can switch to that branch again, and leaves the copies of tasks alone.

**Who works when.** Rook runs one OpenCode, and a new conversation takes it from
the one before. So the models behind it take turns, one agent at a time, and an
agent keeps it until its answer is complete. The owner's chats go first: no agent
begins while a chat is being answered or waits at a card, and a chat that is sent
meanwhile comes after the agent that is at work. The loop itself runs every source
at once. A model on another PC or in the cloud will work beside these as soon as
Rook can reach one (AT5, AT11).

### What a job can't do yet

- **Run the project's tests** (AT10). The reviewer is told that none ran.
- **Use a model that isn't in Ollama on this PC**: the mini PC (AT5), the cloud
  (AT11), Claude (#70).
- **Change a long file with a small model.** The whole file has to fit into one
  answer.
- **Delete or rename a file**, or change one that isn't text. A file's line ends,
  and a missing line break at its end, stay as they are.
- **Go on after Rook was closed.** The branch and unfinished copies stay.
- Push the branch and open a pull request (AT15).

No real model has done a job yet. The tests use stand-in models with the real Git,
the real rules and the real writer.

## Another machine of yours

On the Team page you can choose a second computer, such as a mini PC with more
memory, and look at the models its Ollama has. Jobs don't use them yet. Which
machines count as yours, and what you do once on that machine, is in
[rook-runtime.md](rook-runtime.md#your-other-machines).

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
