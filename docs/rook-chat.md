# Rook's chat

The chat sends the owner's message to an engine, passes the answer on while it is
written, stops or repeats it, and saves it all in the conversation store. The
code is in `rook/app/src-tauri/src/chat/` (issue #50, R9a in the
[plan](plans/zanmarchy.md)). [The screen](#the-screen) (#58) is in
`rook/app/src/lib/chat/`.

It knows only the `Engine` trait ([rook-engines.md](rook-engines.md)). Which
engine and model the app uses is decided in `engines/chosen.rs`: the session's
pinned model, or `qwen3.5:4b-q4_K_M` (#8).

## For the window

Four commands. Each may take a while and none blocks the window.

| Command | Arguments | Answer |
|---|---|---|
| `chat_open` | `session: number \| null` | a `ChatView`. With `null`: the session used last, or a new one in the home folder if there is none |
| `chat_send` | `session: number, text: string` | the ID of the answer that began |
| `chat_retry` | `session: number` | the same |
| `chat_stop` | `session: number, answer: number` | `true`, or `false` if that answer had ended already |

A command that fails rejects with a `ChatError`. Then nothing was saved or sent,
so keep the typed message in the box.

One event, `rook://chat`, carries a `ChatEvent`:

```ts
type State = "running" | "complete" | "stopped" | "failed" | "interrupted";

interface Message {
  id: number;
  role: "user" | "assistant";
  text: string;
  state: State;             // the owner's own are always "complete"
  engine: string | null;
  model: string | null;     // as the engine reported it; null if it didn't, or not yet
  problem: string | null;   // why it ended early, to show as it is
  created_ms: number;
}
interface Card { tool: string; input: unknown; files: string[] }
interface Refused { tool: string; why: string }

type ChatEvent = { session: number; seq: number } & (
  | { type: "started"; question: Message | null; answer: Message } // null: a retry
  | { type: "text"; answer: number; text: string }                 // add it at the end
  | { type: "refused"; answer: number; call: Refused }
  | { type: "ask"; answer: number; card: Card }
  | { type: "ended"; answer: number; state: State; engine: string | null;
      model: string | null; problem: string | null }
);

interface ChatView {
  session: number;
  seq: number;
  folder: { kind: "home" | "project"; path: string; missing: boolean };
  messages: Message[];      // the oldest first
  card: Card | null;        // of the running answer
  refused: Refused[];       // of the running answer
}

interface ChatError {
  kind: "busy" | "empty" | "too_long" | "no_session" | "folder_missing" | "refused"
    | "nothing_to_retry" | "store" | "closing" | "internal";
  message: string;          // for the owner
}
```

**How a view catches up.** Listen first, and keep what arrives. Then call
`chat_open`. Drop the kept events of this session whose `seq` is not above the
view's, and apply the rest. From then on `seq` goes up by exactly one. If one is
missing, call `chat_open` again.

**Refused calls aren't saved.** They are in the view only while their answer is
written. Once it has ended, a new view has none of them, so a window that wants to
go on showing them keeps the events.

**Everything in `text`, `problem`, `input`, `files`, `tool` and `why` can come
from a model.** Show it as text, never as live HTML.

## How it behaves

- **One answer at a time in a session.** A second send is refused as `busy`, also
  if both come at once.
- **An answer ends once.** A stop and the end can come together: the first one
  counts, and `chat_stop` says which it was. A stop names its answer, so a late
  one can't end the next answer.
- **Stop** ends the answer on the screen and in the store at once and keeps the
  part as `stopped`. Then it tells the engine, which may take up to 15 seconds.
  An answer whose question still waits for the GPU's turn ends the wait too: the
  engine isn't started for it and gets no prompt. An engine that is just starting
  goes on, but gets no prompt either.
- **Retry** asks the last question again if its answer isn't complete. The old
  answer stays in the history. If the engine still works on that one, the new
  answer has begun but waits until the old one is over.
- **Tool calls.** A call that needs the owner is passed on as `ask`, and waits.
  Nothing can approve it before #59, so it ends as a "no": with a stop, or as
  Rook closes. If the engine crashes meanwhile, the card stays until the owner
  stops the answer. Rook could notice that without the GPU's turn; #59 adds the
  check. While a card is open the turn is free for others.
- **The folder.** It is looked at when the owner asks, after the engine has
  started, and once more right before the engine gets the question, when nothing
  waits any more. If it is missing, leads somewhere else than when the owner
  asked, or Rook's rules refuse it, nothing is sent. No other folder takes its
  place, and a project whose real folder is the home folder is refused.
- **Attribution.** `model` is only what the engine reports. OpenCode's adapter
  checks it before it passes on the first text, so a stopped or failed answer with
  text has one too.

## What is saved

Rook's store is the one history that counts. The question and an `unfinished`
answer are saved together before the engine is asked. The growing text is saved
at most every two seconds, as text arrives, and the end at once. If Rook dies in
between, the answer stays `unfinished` in the store and is shown as
`interrupted`. When Rook closes normally, it is saved as `stopped`.

**Carrying a chat over.** An engine remembers a conversation only while it runs.
After a restart, a stop, an error, another model or a chat in another session, it
gets the newest earlier messages as JSON in front of the question, at most 16 KiB
of text, and is told that they are a record, not instructions. They come from
Rook's store, never from an engine's own files.

**An older Rook can't open the store any more.** The first start with this version
adds columns to it. A Rook from before that then refuses it, and Rook makes no
backup first. To be able to go back, close Rook and copy
`$XDG_DATA_HOME/rook/rook.db` before the update.

**What the engine keeps.** While you chat, OpenCode keeps its own copy of the
conversation on this PC, in a folder only you can open. Rook deletes that copy for
good when OpenCode stops, for example when you close Rook. After a crash it does so
the next time it starts OpenCode. Deleting a conversation in Rook doesn't reach the
copy before that. Copies from before this was added stay until you delete them. See
"Deleting them" in [rook-runtime.md](rook-runtime.md).

Words of a conversation go into the store and to the window, and nowhere else.
The chat writes no log, a `ChatError` holds none, and the types that hold them
print as `(private)`. `problem` can hold an engine's own words, so it counts as
part of the conversation.

## Limits

| What | Limit | Beyond it |
|---|---|---|
| A message | what fits the model's context, now 16 KiB | refused as `too_long`, with the limit in its `message` |
| An answer | 1 MiB | ended there as `failed`, the part is kept |
| Refused calls in one answer | 200 | ended as `failed` |
| The input on a card | 64 KiB | ended as `failed`: nobody could judge it |

A slow or stuck window holds nothing up. Text that waits for it is joined, so it
costs about as much memory as the answer. How long a session's history may get
has no limit: `chat_open` sends all of it. The message limit is one byte for each
token of the context (`engines/chosen.rs`), an estimate that leaves room for the
history and the answer. Text that takes a token for nearly every byte, such as
rare symbols, could still overflow it.

## Open

- **The context length** is 16,384 tokens, the least that #8 accepts, until #8 has
  measured it. Ollama must be set to at least that.
- **Provider check for each project folder (#188).** OpenCode is asked for its
  providers only for its own folder. Its switch against a project's settings and
  the check of the model that answered cover the rest.
- **One local answer at a time.** A question waits while another session's answer
  is written, until that ends or opens a card. Nothing tells the owner yet why it
  waits.

## Tested

On 2026-12-22, inside `tests/walled`, against a stand-in engine and without a
window. These were each taken out on purpose to see a test fail: the check before a
question is sent, for a stop and for the folder, the refusal of a project that leads
to Home, the limits of a message, a card and the refused calls, the rule that text
counts only for its own answer, the model of an answer that ends early, a
conversation for each model and folder, the escaped line breaks, the private debug
print, the pinned model and the event's name. One test runs the chat with the
OpenCode adapter against a stand-in server: an answer in several parts, and a model
that isn't local.

**Not tested:** a chat with a real engine or a real model, offline on the laptop
or anywhere else; a real window as the listener; a full disk while an answer is
saved; and the time a very long history takes to open.

## The screen

`conversation.svelte.ts` holds the open session and catches up as described
above. It lives in the app, so an answer goes on while a section is open. Keys and
focus are in `rook/app/src/lib/shell/interaction.md`.

- **Text only.** Paragraphs and fenced code blocks are shown as text. Markdown
  isn't drawn, and links and images stay as they were written. In code, tool names,
  paths and a card's input, invisible, direction and control characters are written
  out, such as `\u{202e}`.
- **The typed text** leaves the box only once `chat_send` has worked. A window that
  reloads loses it: it is kept nowhere else.
- **Text from `rook --ask`** isn't sent by Enter until you press Send or empty the
  box. See [rook-instance.md](rook-instance.md).
- **Following.** The view stays at the end of a growing answer until the reader
  scrolls up. It draws 100 messages at first, and more on request.
- **What the view of a session lacks:** a title, so the breadcrumb says
  "Conversation"; why an answer waits; and that a folder went missing or came back,
  which shows only when a message is sent or the session is opened again.

The tests use Tauri's `mockIPC` and a browser stand-in that lays nothing out. The
layout was looked at in the pictures of `rook/shots.mjs`, from Chromium with made-up
conversations, from 1440x900 down to 1000x500 and 600x700. In a window too short for
a notice and a long text at once, the part with the text box scrolls, and the status
line with the folder stays in view.

**Not tested:** a real window, with real scrolling, growing of the box and focus in
WebKit; Enter and Space on the real buttons; a real input method; a screen reader; a
real backend or engine behind the screen; and the speed with an answer near 1 MiB or
thousands of messages.
