# Rook's chat

The chat sends the owner's message to an engine, passes the answer on while it is
written, stops or repeats it, and saves it all in the conversation store. The
code is in `rook/app/src-tauri/src/chat/` (issue #50, R9a in the
[plan](plans/zanmarchy.md)). [The screen](#the-screen) (#58) is in
`rook/app/src/lib/chat/`.

It knows only the `Engine` trait ([rook-engines.md](rook-engines.md)). Which
engine and model the app uses is decided in `engines/chosen.rs`: the session's
pinned model, else the one the owner chose for every chat, or else the best one
installed: see [rook-runtime.md](rook-runtime.md#which-model). If there is none,
or the pinned or chosen one is gone, `chat_send` fails with `no_model` and says
what to do.

## For the window

Ten commands, and more about [sessions and folders](#sessions-and-folders).
Each may take a while and none blocks the window.

| Command | Arguments | Answer |
|---|---|---|
| `chat_open` | `session: number \| null` | a `ChatView`. With `null`: the session used last, or a new one in the home folder if there is none |
| `chat_send` | `session: number, text: string` | the ID of the answer that began |
| `chat_retry` | `session: number` | the same |
| `chat_stop` | `session: number, answer: number` | `true`, or `false` if that answer had ended already |
| `chat_decide` | `session: number, answer: number, number: number, decision: "approve" \| "deny"` | `true`, or `false` if nothing happened: see [Answering a card](#answering-a-card) |
| `chat_set_mode` | `session: number, mode: Mode` | nothing: see [Reading without asking](#reading-without-asking) |
| `chat_set_memory` | `session: number, on: boolean` | nothing: turns memory off or on for this chat, only between answers ([rook-memory.md](rook-memory.md#the-switch)) |
| `model_list` | none | the models that can be used now, best first: `{ name, engine, place: "this_pc" }[]` |
| `chat_choose_model` | `session: number, model: string` | nothing: loads the model, then saves it as the choice for every chat |
| `chat_pin_model` | `session: number, model: string \| null` | nothing: the same for this chat only; `null` unpins |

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
  problem: string | null;   // to show as it is: that its model is slow or didn't
                            // get the whole chat, why it ended early, what
                            // became of its files
  notes?: NotesUsed;        // the notes an answer got; left out without any
  // of the owner's: the note its "remember" made, or why none (rook-memory.md)
  remembered?: { saved: number } | { refused: string };
  cloud?: true;             // asked or answered in the cloud; left out otherwise
  created_ms: number;
  thinking_since_ms?: number; // while the model thinks: since when
}
// By number only (rook-memory.md), and how many didn't fit.
interface NotesUsed { used: number[]; left_out: number }
interface Card {
  number: number;           // counts up while Rook runs; an answer to the card names it
  tool: string;
  action: "read" | "write" | "search" | "shell"; // what the tool does with the files
  input: unknown;           // the whole input, as the engine sent it; null for a change
  files: { path: string; kind: "file" | "folder" | "missing" }[];
                            // real paths, links followed
  also: string[];           // files the engine reads with the call, which it doesn't name
  change: CardChange | null; // only for a change: see "A card for a change"
  can_allow: boolean;       // whether "approve" is taken: see "Answering a card"
}
type CardChange = CardLines | UnshownChange;
interface UnshownChange {   // no lines on the card: it can only be refused
  why_unshown: string;      // why, for the owner; the model isn't told
  is_impossible?: true;     // because Rook could never make the change
}
interface CardLines {
  added: number;            // lines
  removed: number;
  before: Form | null;      // null: the file would be created
  after: Form;
  kept: { windows_endings: boolean; start_mark: boolean }; // what Rook kept of the file's style
  starts_programs: boolean; // it can start programs later, as far as Rook can tell
  hunks: Hunk[];            // as the Git page's, but each line's text as the
}                           // file has it: the window marks what can't be seen
interface Form {
  bom: boolean;             // starts with a byte-order mark
  ending: "none" | "unix" | "windows" | "mixed";
  final_newline: boolean | null; // null: the text is empty
}
interface Refused { tool: string; why: string }
type Mode = "ask_always" | "read_in_folder";

type ChatEvent = { session: number; seq: number } & (
  | { type: "started"; question: Message | null; answer: Message } // null: a retry
  | { type: "text"; answer: number; text: string }                 // add it at the end
  | { type: "refused"; answer: number; call: Refused }
  | { type: "ask"; answer: number; card: Card }
  | { type: "thinking"; answer: number; since_ms: number | null }  // null: it stopped
  | { type: "answered"; answer: number; number: number }           // that card is gone
  | { type: "notes"; answer: number; notes: NotesUsed }            // after "ended" too, on a stop
  | { type: "slow"; answer: number; warning: string }              // its model is slow
  | { type: "unasked"; answer: number; files: ReadFile[] }         // read without a card
  | { type: "ended"; answer: number; state: State; engine: string | null;
      model: string | null; problem: string | null }
  | { type: "changed"; answer: number; file: ChangedFile }        // how a write went
  | { type: "told"; answer: number; problem: string }             // under an ended answer
);

interface ChatView {
  session: number;
  seq: number;
  folder: {
    kind: "home" | "project";
    path: string;
    missing: boolean;       // not there, or no project folder any more: nothing can be sent
    problem?: string;       // why a folder that is there can't be used
  };
  messages: Message[];      // the oldest first
  card: Card | null;        // of the running answer
  refused: Refused[];       // of the running answer
  mode: Mode;
  can_read_unasked: boolean;  // whether this chat can be set to "read_in_folder"
  unasked: { [answer: number]: ReadFile[] }; // read without a card, by answer
  changed: { [answer: number]: ChangedFile[] }; // written or tried after a yes
  pinned_model: string | null;  // to this chat
  chosen_model: string | null;  // for every chat
  memory_on: boolean;       // whether memory is on for all chats
  memory_off: boolean;      // whether the owner turned it off for this one
  cloud?: true;             // what is sent next goes to the cloud model
}

interface ChangedFile {
  id: number;               // a later word of the same change takes its place
  path: string;
  added: number;            // lines
  removed: number;
  // "unknown": Rook can't tell whether it was written; "undo_unknown": undone
  state: "written" | "not_written" | "unknown" | "undone" | "undo_unknown";
  note: string | null;      // what the owner was told of it
  no_undo?: string;         // why a written change can't be undone
}

// A file of a card, and what the tool did with it: "read" or "search".
type ReadFile = Card["files"][number] & { action: Card["action"] };

interface ChatError {
  kind: "busy" | "empty" | "too_long" | "no_session" | "folder_missing" | "refused"
    | "nothing_to_retry" | "other_chat" | "no_model" | "changed" | "store" | "closing" | "internal";
  message: string;          // for the owner
  chat?: number;            // only with "other_chat": the session that stands in the way
}
```

**How a view catches up.** Listen first, and keep what arrives. Then call
`chat_open`. Drop the kept events of this session whose `seq` is not above the
view's, and apply the rest. From then on `seq` goes up by exactly one. If one is
missing, call `chat_open` again.

**Refused calls aren't saved.** They are in the view only while their answer is
written. Once it has ended, a new view has none of them, so a window that wants to
go on showing them keeps the events.

**Everything in `text`, `problem`, `input`, `files`, `tool`, `why`, `path` and
`note` can come from a model.** Show it as text, never as live HTML.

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
- **A slow model is said.** A model that doesn't fit on the graphics card still
  answers ([rook-runtime.md](rook-runtime.md), "Context"). As soon as that is
  known, usually before the first word, a `slow` event says what is slow and what
  you can do.
  The same sentence is saved in the answer's `problem`, so it stands under it
  when the chat is opened again, also under an answer that is complete. An answer
  that also fails has both sentences there.
- **Thinking is said, and its words are dropped.** While the engine says that the
  model thinks, a `thinking` event and the running answer's `thinking_since_ms`
  say since when. The words of the thinking don't leave the adapter: they are not
  shown, saved, logged or repeated with the history. Whether to show them is not
  decided.
- **An answer at its longest length.** An answer may take a quarter of the
  context. OpenCode has a model that stops there go on by itself, and an answer
  that then ends well is complete, with nothing under it. One that keeps reaching
  that length ends as `failed`: its text stays, and `problem` says in Rook's
  words that it may be incomplete and that you can ask it to go on. Your next
  message starts a new conversation with the engine, which gets the earlier
  messages again, this answer marked as only a part, and its end if it doesn't
  fit whole ("Carrying a chat over" under [What is saved](#what-is-saved)).
- **Retry** asks the last question again if its answer isn't complete. The old
  answer stays in the history. If the engine still works on that one, the new
  answer has begun but waits until the old one is over.
- **Tool calls.** A call that needs the owner is passed on as `ask`, and waits for
  its [answer](#answering-a-card). While a card is open the turn is free for
  others, such as ComfyUI. Rook looks once a second whether the engine behind it
  still runs. If it crashed, the answer ends and says so.
- **One chat's answer never ends another's.** Rook runs one engine server, and a
  new conversation replaces it, so only one chat at a time asks the engine. A
  chat that is idle may lose its server; one with an answer under way never does.
  - While a chat waits at a card, a send or retry in another chat is refused as
    `other_chat`. Nothing is saved or sent, the text stays in the box, and the
    window names that chat and offers to go there.
  - While a chat is writing, a message in another chat is accepted and waits: the
    engine hears nothing of it until the first answer has ended. If the first
    answer opens a card meanwhile, the waiting one ends as `failed` and says why.
    Answer or stop the card, then press Retry.
  - Only one chat waits this way. A third one is refused as `other_chat`.
  - Stop, deleting a chat (which is refused until it is stopped) and closing Rook
    leave nothing in the way.
- **The folder.** It is looked at when the owner asks, after the engine has
  started, and once more right before the engine gets the question, when nothing
  waits any more. If it is missing, leads somewhere else than when the owner
  asked, or Rook's rules refuse it, nothing is sent. No other folder takes its
  place, and a project whose real folder is the home folder is refused. If the
  conversation is relinked to another folder while a send, a retry or a mode
  change is under way, the command is refused and nothing is done. It can be
  tried again in the new folder.
- **Attribution.** `model` is only what the engine reports. OpenCode's adapter
  checks it before it passes on the first text, so a stopped or failed answer with
  text has one too.

## Answering a card

The card is where the owner decides, so what a yes reaches is narrow.

- **A yes allows one call, once.** It is the call on the card: its tool, its input,
  the files it names, and the files the card lists as read with them. With OpenCode
  those are the `AGENTS.md` files in the folders between the file and the session's
  folder. The engine's next call is judged anew, also for the same file. Nothing
  remembers a yes: there is no "always allow". Only the chat's
  [mode](#reading-without-asking), which the owner sets, lets a read go without a
  card.
- **A yes does not** widen what the engine can see or do. The deny list and the
  sandbox hold as before. A call for anything outside the session's folder gets no
  card at all, and neither does a private place: Rook refuses it, and the answer
  lists it with its refused calls
  ([what is refused](rook-engines.md#what-is-refused)). A read's card shows the
  path, not the content. What the engine then reads is what its sandbox shows, which for
  a file saved by rename since the engine started can still be the old content
  ([what stays open](rook-engines.md#opencode)).
- **Said beside the buttons.** When a yes also covers files read along, the
  sentence by the buttons says so and how many, since the list itself may be
  scrolled out of sight.
- **One card, one answer.** `chat_decide` names the session, the answer and the
  card's number. Anything that doesn't fit the open card returns `false` and
  changes nothing: a second click, an old card's number, another session.
- **Judged again.** After a yes the engine first takes its turn, which another
  answer may hold for long, and checks that its server is the one the call came
  from. Then the policy judges the call once more, the engine lists again what it
  would also read, and only then is the yes sent. A file or link that changed in
  between is refused, and so is a list that is no longer the card's.
- **What can be allowed** (#59). A read, and a write whose card shows its lines
  and that makes a new file or adds or removes at least one line. For everything
  else `"approve"` returns `false`: a change whose lines the card doesn't show, a
  change of nothing, a command, since no card shows what it would do, and a
  search, which only reads but whose card can't show yet which files it would go
  through. The backend decides this and says it in the card's `can_allow`; the
  window only shows it. Behind that, an answer's own thread turns a yes for any
  card that can't be allowed into a no.
- **A change to a file** (#59) gets [its card](#a-card-for-a-change), and after
  the yes Rook [writes the file](#writing-a-file). The policy gives no `Pass` for
  a change: an engine never writes. Some changes are refused without a card,
  among them every change from a Home chat, to `AGENTS.md`, to a name such
  as `.env`, and to a file that could stop the desktop from logging in ([what is
  refused](rook-engines.md#what-is-refused)).
- **Everything else is a "no":** Refuse, Stop, closing Rook, a window that loads
  its page again while the card is open, and an engine that crashed or was
  replaced. A refusal lets the answer go on; the others end it. A stop that comes
  after the yes, while the engine still waits for its turn, keeps the yes from
  being sent. A page that loads again after the owner pressed Allow does not take
  back the yes to a read. It does take back the yes to a change, until [the last
  look](#writing-a-file) before the file goes in.

## A card for a change

The owner sees exactly what a change would do before they can allow it. Rook reads the file itself and compares it with the new text the call holds
(`change/`); it never shows the engine's own account of the change.

- **The file's Windows line breaks are kept** (the owner's decision on #59).
  Engines tend to send plain line breaks (LF) for a file that has Windows ones
  (CRLF). If every line break in the file is CRLF, and the new text has line
  breaks and none of them is CRLF, Rook turns each into CRLF before it compares
  (`change/style.rs`). So the card, and a later write, have the same bytes, and
  the card says that Rook kept the line breaks. In every other case the text is
  taken as sent: a file with both kinds or without a line break, a new file, and a
  text that holds a CRLF. A line break at the end is never added or removed. So an
  engine can't change such a file from CRLF to LF.
- **The file's invisible start mark is kept** (the owner's decision on #59). Some
  files, often from Windows, start with a byte-order mark: three bytes that no
  editor shows and that some programs need. If the file has one and the new text
  doesn't, Rook puts it in front before it compares, and the card says so. A text
  with a mark of its own is taken as sent, and the card says if that adds one. A
  new file is taken as sent. So is an empty text, which the owner's decision
  doesn't speak of: nothing is left for a mark to describe, a file asked to be
  empty should be empty, and the card says that the mark would be removed. That
  is the only way an engine can remove it. A mark anywhere else is an ordinary
  invisible character. In the lines, the mark has its box at the start of the
  first line. A mark that the file has and keeps doesn't count for the card's
  sentence about hidden characters, so that the sentence still tells whether
  there is another one.
- **First view.** Whether the file would be changed or created, its path,
  whether a name in that path holds hidden or look-alike characters or ends in a
  blank (a screen reader also hears this with **Review changes**), how many lines
  would be added and removed, and what the lines don't plainly show: hidden or
  look-alike characters in them, kept or other line breaks, the line break at the
  end, an invisible mark at its start (a byte-order mark) that was kept or would
  be added or removed. The blanks at a line's end have a box in the review but
  are not announced, as they are common and on most lines harmless. A file that
  can start programs later, such as a `Makefile`, gets a warning, which says that
  Rook's list of them is not complete. The buttons are **Review changes** and
  **Refuse**.
- **Review changes** shows every changed line with three lines around it, long
  lines in full, and takes the focus, so that the arrow keys scroll it. **Back**
  is above the lines, then the file's name, which stays while the lines scroll.
  **Refuse** stays where it was: Review changes is only hidden, so that no other
  button takes its place. As on every card, a new one takes no focus, and Review
  changes is off for its first second.
- **The yes is below the very last line** (`YesButton.svelte`): **Create the
  file** or **Change the file**, inside the box that scrolls, so it comes into
  sight only at the end of the change. A long change shows 500 lines at first,
  and there is no yes until **Show more lines** has shown them all. It is never
  where Review changes was, so a double click can't say yes. A change that [takes
  no yes](#answering-a-card) has no such button.
- **It is off until all of it has been in view for one second**, and says so
  above itself, since a button that is off can't. A button that scrolls in under
  the pointer may meet a press already on its way, so putting it on the card
  isn't enough. Scrolled partly out of view, it goes off again, and the second
  starts over when all of it is back. It starts over too when the window takes
  the focus back or changes size, and none runs while the window is hidden. A
  window that can't tell what is in view leaves it off.
- **Enter never says yes.** With the keyboard: press **Review changes**, which
  moves the focus to the lines, scroll to their end with the arrow keys or End,
  wait a second, then press Tab to reach the button and Space to press it. From
  the text box, Shift+Tab reaches **Refuse** first and the button next.
- **A short window.** Beside the lines, the warning is said in fewer words,
  and the box of lines is smaller, so that the name, the lines and Refuse are all
  in sight at 500 px. The box is never lower than about three buttons, so that the
  yes can't be reached where it can't be seen.
- **What can't be seen is marked.** A character that is invisible or reorders
  text is written out, as `\u{202e}`, in a box. A screen reader says
  "hidden character U+202E" for it, and hovering shows the same. So are spaces
  other than the ordinary one and
  characters drawn as nothing, such as U+2800, also in the path. So is a U+FE0F
  that changes nothing: one after no emoji, or after a digit, `#` or `*` that no
  keycap follows. Text that only reads like that has no box. Spaces and tabs at
  the end of a line get a box too. So do those at the end of a file's or a
  folder's name in a card's path, since the name would else read as the one
  without them; in why a change can't be shown, such a name stands in quotes and
  its blanks have no box.
  A `\r` with no line break after it is written out: it ends no line as Windows
  does. Letters written from right to left are kept apart from what stands around
  them, so that no two parts of a line swap places. Each run of tabs is tinted and
  starts with an arrow, which a screen reader calls "tab", so that it can't pass
  for spaces.
- **Letters that pass for others are marked.** The letter stays as it is, so that
  a word such as `Δt` can still be read, in a box with a line under it. A screen
  reader says "look-alike letter U+0430" for it, and hovering shows the same. In
  a word that also has Latin letters, the letters of Greek, Coptic, Cyrillic,
  Armenian, Cherokee and Lisu are marked: the Cyrillic `а` in `pаypal`.
  Full-width letters and digits, and mathematical letters, are marked wherever
  they stand. A word is a run of letters of the Latin alphabet and of those six,
  full-width and mathematical ones, digits, `_`, marks on letters and characters
  that can't be seen. The `n`, `r` or `t` after a `\` is not counted as Latin, so
  that `"\nИтого"` in code stays readable. Paths and file names on the card get
  the same marks.
  **This misses**: letters of the Latin alphabet that pass for each other (`ɑ`,
  `ɡ`, `ı`, or `l`, `I` and `1`), a whole word in another alphabet, alphabets not
  listed, Roman numerals and other signs that look like letters, punctuation
  that looks like other punctuation, and a combining mark from outside the usual
  blocks, which ends a word for this rule, so that the letters on its two sides
  are judged apart. A Greek letter used as a unit or in a name, as in `μs` or
  `Δt`, is marked although nothing is wrong.
- **A very long line** is shown in stretches of about 2,000 characters, one below
  the other. A browser can take minutes to lay out one long run of Chinese or
  Hebrew words, and Refuse and Stop are in that window. A marked box is kept
  whole, and blanks stay with what stands before them, so that no stretch is only
  empty rows. Either can make a stretch longer.
- **A change of nothing.** If the file holds exactly the new text already, a chat
  that asks before each read gets a card that says so, with only Refuse. Being
  told so at once would confirm a guess about the file without the owner seeing
  anything. A chat that reads without asking tells the model at once. A new file
  with nothing in it is a change.
- **A change Rook can't show whole.** The old text is over 1 MiB or is no plain
  UTF-8 text; more than 2,000 lines would be added and removed together;
  comparing the two would take too long; the lines of the change hold more than
  10,000 characters that can't be seen or only look like others, as each gets a
  box, or more than 30,000 groups of tabs or of right-to-left letters, as each is
  drawn on its own and many more froze the window; the new text is over 1 MiB
  only with what Rook keeps of the file, its Windows line breaks or its start
  mark; or the file changed or couldn't be read while Rook looked. Each of these
  can depend on what the file holds, so a chat that asks before each read gets a
  card that says why in place of the lines, with only **Refuse**. Its title says
  that the change can't be shown, and nothing on it can allow the change: Rook
  takes no yes for it. The model hears nothing until the owner refuses, and then
  the same words as for any refused card, whatever the file holds. So it can't
  confirm a guess about the text by watching which changes Rook shows. A chat
  that reads without asking tells the model at once, and what to do instead.
  For a list of passwords, which such a chat
  [reads only after a yes](#reading-without-asking), both this and a change of
  nothing are handled as in a chat that asks before each read.
- **A change Rook could never make** (#59). The card says why in one sentence,
  in place of the lines, and has only **Refuse** (`change/place.rs`). The reasons:
  - the file is on another drive than the home folder. The owner decided that
    at first Rook changes only the drive that holds the home folder, so a second
    built-in drive is refused too (#59, comment 8296). To tell drives apart, Rook
    compares Linux "mounts", so anything mounted on its own counts as another
    drive, also a subvolume or a folder of the same disk. Windows drives and
    network folders get this sentence too, since they are mounted;
  - the drive is not of a kind Rook can swap a file on safely. Btrfs, ext4, XFS,
    F2FS and tmpfs (kept in memory) are. Since the drive is looked at first, this
    sentence shows only where the home folder's own drive is of another kind;
  - the file belongs to another user;
  - the file is read-only for Rook's user. Rook would swap a new file in, which
    the folder alone would allow, and that would walk around the read-only
    setting;
  - the file has setuid, setgid or the sticky bit, which a new file in its place
    could not keep safely;
  - the folder is read-only: the file's own, or for a new file the nearest one
    that is there;
  - another file stands under the name since Rook read it;
  - Rook couldn't check one of these. The change is then not offered either;
  - [the old version](#old-versions) is larger than the room Rook has left to keep
    one (`chat/view.rs`).

  Rook looks without following links: it opens the file's name once, checks that
  this is the file it read, and asks about the file through that handle, and
  about its folder through the folder's. These reasons come
  last, for a change the card could otherwise show, and no answer given at once depends on them: a
  model learns nothing here that it could not learn before. A change of nothing
  to such a file, in a chat that asks before each read, gets the card with the
  reason. At a yes, [Rook asks all of it again](#writing-a-file), since the
  disk can change while a card is open.
- **No card at all** if Rook's rules refuse the change, or if the call alone
  shows that Rook can't show it: the new text is over 1 MiB or holds a NUL byte,
  it lacks the whole new text, or it names more than one file. The model is told
  why and goes on.
- **What a model learns without a card.** Those last answers come from the call
  alone. The rules' answers also reach it without the owner being asked, where
  each read asks too. It may learn from them what kind of thing stands at a path:
  a folder, a link, a file with more than one name, or a file where a folder
  should be. A few rules answer from Git's settings, such as which folder they
  name for hooks, and the login rule says whether a login file or folder links
  into the repository. A value of those settings that Rook can't make sense of is
  told to the owner only. A refusal about a file or folder that a value names can
  still give its path, also where the file the model asks to change is the one
  that holds the value. Otherwise the model learns nothing of that file's text
  beyond what kind of mistake stops Rook reading it. The rules
  [refuse these writes outright](rook-engines.md#what-is-refused), so no card
  could allow them. In a Home chat every write is refused at once, without a card.
  In any other chat that asks, a plain file and nothing at all both get a card, so
  the model can't tell them apart.
- **What it costs.** Rook compares on the answer's own thread, holding no lock,
  and passes at most 100 million lines in doing so, so Stop and other chats go on
  and one call can't keep a processor busy for long. In the window, opening the
  review of one line of 1 MiB took up to 1.5 seconds in headless Chromium. Runs of
  tabs or of right-to-left letters cost more, as each is drawn on its own: 25,000
  opened in under a second, 30,000 together with 10,000 boxed characters in 1.2
  to 1.5 seconds, and 200,000 in 5 to 6 seconds, which is why they have a limit.
  WebKit, which draws the real window, was not measured.
- **The bytes are the call's**, but for the line breaks and the start mark above.
  The CRLFs of a file with both kinds of line break would be lost if the new text
  leaves them out, and the card says so.
- **What is kept, and where.** A card keeps the old file's hash, its permission
  bits and its form, with the new bytes, in memory until it is answered, and not
  the old text. The diff's lines are in that card, which the window gets and the
  running chat holds. A card puts none of it into Rook's database; a file Rook
  writes leaves [a record](#writing-a-file) there, with [the old
  version](#old-versions) of a file it replaces and without the new text.
  OpenCode's own data, in its private folder, holds the conversation with the
  call's input, as it does for every call.

## Writing a file

A model on OpenCode asks with its `write` tool, in any chat that doesn't hold the
home folder (#59). Rook makes a new file or replaces one. It doesn't delete or
rename.

The engine never writes. After a yes, Rook writes the bytes the card showed
(`writer.rs`), and the engine only hears how it went. OpenCode hears it as a
refusal of its own call that says Rook has written the file
([what it is told](rook-engines.md#opencode)). Where OpenCode's running server
would not see the new text, which is directly in a folder that holds something
private or above one, the write is refused and gets no card
([why](rook-engines.md#opencode)).

- **Judged again.** The call is judged as for any yes, its folder is opened without
  following a link, and Rook asks again why it could never make the change. For a
  new file, one that appeared since the card is refused. A file to be replaced must
  still be the one the card was made from: the same file with one name, the same
  permissions and the same bytes.
- **Recorded first.** Before the disk changes, Rook saves in its database which file
  it is about to write, for which chat and answer, the hash of the bytes, the
  temporary name, the folders it will make and the number of lines, and for a file
  it replaces, the old bytes and their hash. Without that record it writes nothing.
  The store saves each commit through to the disk (`synchronous = EXTRA`), so that
  a power cut can't undo the record of a file that made it. Saving the record and
  the result happens inside the chat's one lock, as every save does; Rook's work on
  your files and folders is outside it.
- **Then written.** Rook makes the missing folders and saves which folder takes
  the file, by the folder's number on the drive (its inode), which stays with it
  when it is renamed. If that can't be saved, nothing of the file is written.
  Then it writes the bytes to a file named `.rook-write-…` beside the target and
  saves it to the disk. A new file is moved to its name in one step that never
  replaces anything, so a file that appeared meanwhile stays.
- **Replacing** (`replacer.rs`). The new file gets the old one's permissions, group,
  access list and other attributes; if Rook can't give it all of them, the old
  file stays. The two files then trade names in one step, so the name is never
  empty, and Rook looks at what came out. If it is not the file the card was made
  from, because another program saved in that moment, they trade back and nothing
  is written. If it is that file, Rook removes it, but not in two cases, where the
  old file stays beside the target under its `.rook-write-…` name and you are told
  of it:
  - someone saved at the name after the trade. Their save stays there, not the new
    file;
  - the old file changed just before it was to be removed, for example through a
    program that still has it open. The new file is at the name.

  In both, Rook records that it can't tell how the change ended, and you and the
  model are told to read the file.
- **What remains open.** Nothing locks a file. A program that has the old file open
  can still write to it after Rook's last look at its size and times, just before
  it is removed, or once it is gone, and that write is lost. So can a write that
  keeps the size and comes so soon after the trade that the file's times don't
  change.
- **The last look.** Just before the move or the trade Rook asks once more whether
  the engine is there and the answer still runs, and for a file it replaces, all of
  "judged again" about that file. After a stop, closing Rook, a page that loads
  again or a lost engine before it, nothing is written. After it the write goes on,
  and how it ends is recorded. The engine hears nothing.
- **If it isn't written,** Rook takes away the temporary file only if its bytes are
  the ones it was writing, and the folders it made, only if they are empty. The
  record keeps no old version then. The model is told `Rook did not write "<path>":
  <why> The file was not changed.` After a stop nobody but you is told anything.
- **If Rook can't tell** whether the file was written, the model and you are told
  that. So it is when the file is in its place but that can't be saved: Rook then
  never calls it written, and the record stays for the next start to settle. If
  that start finds the recorded bytes there, it records the file as written and
  says nothing more. A "not written" that can't be saved is still told as not
  written, and its record stays too.
- **What you hear.** Once a change is recorded, why a write failed, or that Rook
  can't tell, comes with the refused call and also stands under the answer, whole,
  for each write of that answer. So you may read it twice: the window keeps refused
  calls only of the chat on the screen, and cuts a long one short. A yes that is
  refused before the record comes with the refused call alone, as nothing on the
  disk changed. A write that the last look holds back, after a stop or a lost
  engine, is no failure: it has no refused call and no reason of its own under the
  answer. The model is never told the
  system's own words or what Rook left behind: a `.rook-write-…` file it can't
  prove is its own or couldn't remove, or an empty folder it made and couldn't
  remove. A folder that holds something else stays without a word.
- **After a crash.** When Rook next opens its store, before it can write or delete
  anything, it looks at each change still recorded as planned, and at no other.
  The chat's folder is opened without following links: if it can't be opened that
  way, the change is unknown and nothing there is touched. A change with no folder
  saved for it is not written, as nothing of a file comes before that. Otherwise,
  if the file's path still leads to the saved folder, a file that holds exactly the
  recorded new bytes is written, one that holds exactly the old bytes is not, nor
  is a new file that is missing, and anything else is unknown. If Rook died after
  the trade and before it could trade back, the file is written, and the one kept
  beside it can be the newer of the two: another program's save from just before
  the trade. Rook names it. If the path no
  longer leads there, because a folder on the way was renamed, moved, replaced or
  removed, the change is unknown too: the file may be somewhere else, and Rook
  doesn't look for it. It then names the `.rook-write-…` file that may be left. On
  btrfs, two subvolumes that have traded places share one folder number, so Rook
  can't tell that they did and may judge such a change wrongly. Of an unknown
  change Rook leaves the file and says so under the answer. The temporary file
  goes only from the saved folder, and only if it holds exactly the new bytes, or
  the old ones where Rook can tell how the change ended. Every empty folder at a
  place Rook recorded goes, also one that someone else made there, after the crash
  or as Rook was about to. Each change is settled by itself, so one that fails
  holds up no other. Of one that Rook can't read or save, it says under the answer
  that it couldn't finish checking; the record stays, and each later start tries
  again. The same words stand under an answer only once. The chats open all the
  same. This happens inside the chat's lock, since nothing else can run yet.
- **Deleting the chat** removes its records, with the old versions in them. The
  files stay.

### Files changed

Under each answer, **Files changed** lists every file it wrote or tried to write
after a yes: the path, the lines added and removed, and whether it was written,
was not, or Rook can't tell, with what you were told about it. The list is read
from the database's records, so it is there after a restart, until the chat is
deleted. It shows no old text. [Undo](#undoing-a-change) is there too.

A `changed` event brings each entry as soon as the write has ended, also after its
answer did: a stop that comes after the last look can't prevent the write, and the
list still shows it. Words added under an answer that had already ended come with
a `told` event, so they show without a reload. A view that is opened while Rook is
writing shows that file as "can't tell" until the `changed` event replaces it.

Not covered yet: a write that was held back before its record was saved is not
listed, as nothing on the disk changed. After a crash, if the list of unfinished
changes can't be read at all, or nothing can be saved under the answer, you are
told nothing: the window has no other place for it yet.

### Old versions

The record of a replaced file holds the bytes it had, Windows line breaks and
byte-order mark included, until its chat is deleted. All old versions together
take at most 100 MB (100,000,000 bytes). When a file's old version doesn't fit,
Rook doesn't change that file: the card says so, and a yes is refused with `Rook
has no room left to keep the old version of this file. Deleting a chat makes
room.` A new file has no old version and is written all the same. Nothing in the
window shows an old version; [Undo](#undoing-a-change) puts one back.

A record counts as keeping a version only when it was saved whole: the database
saves each record in one step. A change that was not written gives its room back.
One that was undone keeps its version until the chat is deleted.

### Undoing a change

**Undo** at a written change (#59) takes back that one change. It asks first, by
file name, and starts on Cancel. A replaced file gets its old version back, byte
for byte, and keeps the permissions it has now. A file Rook created goes to the
Trash: a whole copy first, then the file leaves its place. It is never deleted.
The copy in the Trash has the file's bytes and your permissions on it, but not its
access lists or extended attributes (extra notes a drive keeps about a file).

Only you can do this: it is a button, not a tool, so no engine can ask for it.
The window names the change by its number, never a file. A yes counts once, for
the file as it was when you were asked.

It gets every check a write gets, and it goes through the same swap. It is
refused, and nothing is changed, when:

- the file is not exactly what Rook wrote: it changed since, is gone, or another
  file is at its name, also one with the same text;
- its folder was replaced, or the chat has another folder now;
- Rook may not write it now, as in [Writing a file](#writing-a-file);
- it was undone already, or Rook can't tell how the change or its undo ended;
- an answer is running in the chat. While Rook undoes, no answer begins there and
  the chat can't be deleted;
- an earlier try left a temporary file there. Rook names it, and it has to go
  first, so that it stays listed until then.

A try that stops can leave that temporary file. Rook then names it, and doesn't
say that nothing changed.

Two changes to one file are undone newest first. The button stays after a
refusal, so the older one can be tried again. That works where the newer change
replaced the very file the older one wrote: if another file had taken its place,
also with the same text, the older change stays refused. A change made before
Rook noted which file it wrote can't be undone, and the list says so.

The record says "undoing" before anything on the disk changes, and how it ended
afterwards. After a crash in between, the next start reads the file. The old
version means undone, and what Rook wrote means written. A file Rook created
means undone if it is found under Rook's temporary name. If it is at neither
name, Rook can't tell whether you moved it, and says that it isn't at its place
and that a copy was put in the Trash. Anything else means Rook can't tell, which
it says under the answer.

Not covered: the engine's own conversation is not told of an undo, folders Rook
made for a new file stay, and there is no redo.

## Reading without asking

Each chat has a mode, which the owner switches beside the text box (#59). In
`ask_always` every call gets a card. In `read_in_folder` a read or a search in the
chat's folder gets none. The backend decides; the window only shows the mode and
asks for another.

- **A new chat starts in "always ask"**, as the owner decided. The mode isn't
  saved, so after a restart every chat asks again, and so does a chat that was
  relinked and an unused one that "New session" takes again. A chat with no mode
  kept asks. The one constant is `NEW_CHAT_MODE` in `chat/mode.rs`.
- **It changes only between answers.** While one is written, `chat_set_mode` is
  `busy`, so no open card or running answer changes its mode.
- **A cloud chat always asks.** `read_in_folder` is `refused` there and
  `can_read_unasked` is false; see [Reads for the cloud](rook-cloud.md#reads-for-the-cloud).
- **A chat in the home folder, or in a folder that holds it, always asks.** There
  `read_in_folder` is `refused`: everything the owner has would be one question
  away from a chat.
- **Only reading.** The mode never says yes to a change or a command: either gets
  its card in both modes, unless it is refused. So far OpenCode reads files,
  lists folders and writes whole files; it has no search tool yet.
- **What still gets a card:** a file whose name says it may hold a sign-in, such
  as `.env` or `.npmrc`, or personal data, such as a database file; a list of
  passwords, such as `passwords.csv`; a backup
  whose name doesn't say what it holds, which is `.bak` or `.backup` on a name
  with no other ending, such as `shop.bak`; a file with more than one name (a
  hard link, or a link to one); and a call whose files read along include one of
  these or one outside the folder. The names are listed in
  [rook-engines.md](rook-engines.md#reading-without-a-card). The list goes by
  names: a sign-in or personal data in a file with an ordinary name is read
  without a card, also in an `.sql` export.
- **Refused stays refused**, without a card, in both modes.
- **The same checks.** A yes by the mode goes the way of a yes on a card: the
  engine makes sure that the chat's folder is still the same folder, the policy
  judges the call again, and the engine lists again what it would read along. If
  another folder stands at its path by then, or nothing does, no yes is sent and
  the whole answer ends, with a reason that does not name the file. If instead the
  call's files or what would be read along have changed, that call is refused and
  the answer goes on: it says what changed and which path wasn't read, without
  speaking of a card.
- **Listed.** Each answer shows under "Reads allowed without asking" what it read
  that way, also the files read along, with how many they are. A long list
  scrolls by itself. Each entry says what the tool did, so that a search of a
  folder isn't taken for a list of its files. A file is listed before the yes
  goes out, so a listed file may not have been read: the answer can end or be
  stopped first, and one that the last judgment refused is in both lists, where
  the refusal names the path that was not read. After 200 files in one answer it
  ends as `failed`. The lists last while Rook runs: they aren't saved.

## Sessions and folders

A session works in Home, in one project (#68), or in a
[worktree](#a-chat-in-a-worktree-of-its-own) of a project. The code is in
`chat/folders.rs` and `rook/app/src/lib/sidebar/`. The list of the chats, their search and "New session"
are in a panel that "Sessions" in the chat's header and Ctrl+K open
(`lib/shell/SessionsDialog.svelte`).

| Command | Arguments | Answer |
|---|---|---|
| `session_list` | none | a `SessionView[]`, the one used last first |
| `project_list` | none | a `Projects` |
| `project_choose` | none | a `Chosen`, or `null` if the owner closed the system's folder chooser. It takes no path: Rust opens the chooser and reads the folder from it |
| `project_forget` | `project: number, bound: number[]` | nothing. Takes back a chosen folder. `bound` are the sessions the owner was told work there; with others it answers `changed`, and `busy` while one is at work. One forgotten already is no error |
| `session_new` | `folder: FolderPick, drafts: number[]` | the ID of the session. `drafts` are the sessions with unsent text |
| `worktree_start` | `project: string` | `{ branch, title }`: what a new worktree would start from and that commit's title, or why there can be none |
| `session_relink` | `session: number, from: string, folder: FolderPick` | nothing. `from` is the old path the owner saw. `folder` is of the kind `project` or `picked`; any other is refused |
| `session_kept_files` | `session: number` | a `string[]`: the `.rook-write-…` files Rook may have left for this chat, for the question before a delete |
| `chat_undo_ask` | `session: number, change: number` | `{ file, to_trash, token }` for the question before an [undo](#undoing-a-change), or why it can't be done |
| `chat_undo` | `session: number, change: number, token: string` | nothing; a `changed` event says how the record is now |
| `session_holds` | `session: number` | `{ messages, notes, old_versions }`: the chat's messages, the notes saved from it and the old versions kept for it, for the question before a delete |
| `session_delete` | `session: number, messages: number` | `null`, or what to tell the owner about a copy that stays: see [Deleting a chat](#deleting-a-chat) |
| `session_rename` | `session: number, name: string` | nothing. With an empty `name` the title is automatic again |
| `session_search` | `text: string` | a `SearchResult`: see [Searching the chats](#searching-the-chats) |

```ts
interface SessionView {
  session: number;
  title: string;            // the owner's name for it, or the start of the first question; empty before there is either
  folder: ChatView["folder"];
  doing: "nothing" | "answering" | "asking"; // asking: it waits for a permission
  used_ms: number;          // when it was last used, in milliseconds since 1970
}
interface Projects {
  path: string;             // ~/Documents/Projects, written out
  real: string;             // where that is really: another path if it is a link
  names: string[];
  left_out: number;         // entries that aren't offered
  picked: PickedProject[];  // the folders the owner chose elsewhere that are still there
}
interface PickedProject { kind: "picked"; project: number; path: string } // path: to show only
type Chosen = { kind: "project"; name: string } | PickedProject;
type FolderPick =
  | { kind: "home" }
  | { kind: "project"; name: string }
  | { kind: "picked"; project: number }                      // a folder chosen elsewhere
  | { kind: "worktree"; project: string; name: string }      // one that is there
  | { kind: "new_worktree"; project: string; task: string }; // makes one
```

The `folder` of a chat in a worktree has `worktree: { project, name }` too, and that of
a chat in a chosen project `picked: number`, so that the window can start another
session there by that number.

- **What is offered:** real folders directly in `~/Documents/Projects` that can be
  read. Links, also to another project, and names with characters nobody would see
  are left out and counted. Hidden folders and files are left out silently. The
  choice is checked again when the session starts.
- **A folder elsewhere becomes a project when the owner chooses it** with the
  system's own folder chooser: "Choose a folder…" in "New session" or in the relink
  form, or the folder under the composer, which starts a new chat there and leaves
  the open chat's folder as it is. The chooser is opened from Rust (`project_choose`, with
  `tauri-plugin-dialog`), so the window never names a path: it names a chosen folder
  by its number in the store's `projects` table. The window has no permission of the
  plugin's own.
- **What can be chosen** (`add_project` and `may_be_chosen` in `chat/folders.rs`): a folder a
  session may be bound to by the policy's own rule (`Policy::session_folder`), inside
  the home folder, that is not the home folder and does not hold it, with no hidden
  folder and no name that can't be shown on the way to it. Anything else is refused
  with the reason and nothing is kept. A folder directly in `~/Documents/Projects`
  is a project already, so it is answered by its name and not kept.
- **A chosen folder is kept by its real path.** A session in it works only while the
  path leads to itself (`check_chosen`): a link put in its place is refused, also if
  it leads to another chosen project, or to the folder of the same name in the
  projects folder. Only a folder kept as `~/Documents/Projects/<name>` goes by its
  name. A project session whose folder is neither in the projects folder nor chosen
  can't be used.
- **What may be chosen is asked again at every use**, not only when the folder is
  chosen: the home folder can move, and a row in the store is no proof that the rules
  held. So a row written by hand for a folder outside the home folder starts nothing.
- **One chooser at a time.** While one is open, `project_choose` answers `busy`. A
  chooser that can't be opened is an error, not a closed chooser.
- **The plugin replaces `window.alert` and `window.confirm`** in the page with calls
  the window has no permission for, so both do nothing. Rook's page uses neither.
- **A chosen folder can be forgotten** (`chat/forget.rs`): "Forget this folder…",
  under the list in "New session" and in the relink form when such a folder is picked.
  It removes the row in `projects` and deletes no file and no chat. The question names
  the chats bound to exactly that folder, starts on Cancel and takes no Enter for its
  yes. `project_forget` refuses while one of those chats is at work, and if they are
  no longer the chats it was told of. Their history stays readable, they say that the
  folder can't be used and offer the relink, and nothing is sent in them unless the
  folder is chosen again. An answer that was about to begin anywhere is refused and
  has to be sent again. The engine's conversation for the folder is ended.
- **What forgetting does not do.** A Home chat, or a chat in another chosen folder
  that holds this one, still reaches the files. A yes for the cloud given to the
  folder stays in the store and holds again if the same folder is chosen again. A
  chosen folder that is not there is not listed, so it can't be forgotten until it is
  back.
- **Not done yet for a chosen folder:** more than one folder for a project, and the Git page's list of repositories, the Team page
  and Memory's choice of a project, which still offer only the folders in
  `~/Documents/Projects`.
- **`~/Documents/Projects` may itself be a link**, for example to another disk, but
  not to Home or a folder above it.
- **Home must be asked for by name.** A project that can't be used is an error, never
  a Home session.
- **A new session** is the newest one of that folder without messages, pinned
  model or memory switched off, if there is one and it holds no unsent text. So
  unused ones don't pile up.
- **The real folder must be exactly the bound one:** the real Projects folder and the
  session's own name in it, or for a worktree its `.rook-worktrees/<project>/<name>`
  there. A project that was replaced by a link can't be used, also
  if the link leads to another project or to a hidden folder. The reason says where it
  leads.
- **Another real folder put at the same path is accepted.** Rook knows a project only
  by its path and can't tell the two apart.
- **A folder that is missing or can't be used** leaves the history readable and turns
  sending off. Once it is back, the session works again.
- **A Home chat may read files** in the home folder, as the owner decided (#34),
  but not the private places. So a start of its engine first looks through the
  whole home folder. While an answer is written, the window shows a spinner and
  the time since it was asked for. While no text has come yet, it says that the model
  may be loading or busy, and that a start of the engine looks through the chat's
  folder first; after a tool call or a warning that the model is slow it no longer
  says so. While the model thinks, it says that instead, with the time it has been
  thinking. A limit of that look, passed, is an error that says which, and in
  a Home chat to start a project chat instead (see "The sandbox" in
  [rook-engines.md](rook-engines.md)).
- **A Home session belongs to the home folder it began in.** If that is another one
  now, the session can only be read.
- **Relinking** changes the path of a project session whose folder can't be used, to a
  folder of `~/Documents/Projects` or to a chosen one, with the checks of a new session
  there. "Choose a folder…" in the form only picks: the relink is a press of its own,
  after both paths are shown. A folder picked in the chooser is a project from then
  on, also if the form is cancelled, until it is forgotten. A relink is
  refused for a Home session, while the old folder works, and while an answer is written. It moves no files. Rook can't tell
  whether the new folder is the same project, so the owner sees both paths, and how
  many other sessions use the new one.
- **What the engine remembers after a relink:** nothing. Its conversation is dropped,
  and the next question starts a new one in the new folder, with the earlier messages
  from Rook's store. Those can still name files by their old paths.
- **A title** is the start of the first question, until the owner renames the chat:
  F2 on it in the list, or its ✎ button. Enter keeps the name, Escape or going to
  another control leaves the old one, and an empty name brings the automatic title
  back. A name has at most 80 characters, on one line. It is kept in the store and
  doesn't count as use. No model makes a title.

Not covered: a folder in Projects onto which another one is mounted looks like a real
folder.

A chat's header has a Git button that opens the Git page on its project's repository (for
a Home chat on none), and that page leads back to the repository's chat. The Git page
also warns before an action while a chat works in the same folder, above it or below it:
see [the Git page and the chats](rook-git.md#the-git-page-and-the-chats-116). Neither
changes a chat's folder, mode or unsent text.

### A chat in a worktree of its own

A chat in the project folder shares it with the owner and with every other chat
there. A new chat can get a Git worktree instead: a second working folder of the same
repository, with a branch of its own. The owner chooses it, never a model. The code is
in `git/worktrees.rs`.

- **Where:** `~/Documents/Projects/.rook-worktrees/<project>/<name>`. The folder is
  hidden, so it is not offered as a project. A link or a file in the place of
  `.rook-worktrees` or `<project>` is refused, never followed.
- **Name:** from the owner's words for the task: lowercase ASCII letters and digits
  with `-` between them, at most 40 characters, or `task` if nothing is left. The
  branch is `rook/<name>`. If the folder or the branch is there, `-2` to `-99` is
  added. A name like a team job's, `job-<number>`, gets `task-` in front.
- **Start:** the local default branch: what `origin/HEAD` said when last noted, or
  without that `main`, else `master`. Without that local branch there is no worktree.
  Rook runs no fetch. A Git filter in the owner's own settings still runs, and Git
  LFS may download files that the project's folder doesn't have yet.
- **Not taken along:** what isn't committed, and ignored files such as `.env` and
  `node_modules`. Submodules are empty folders in it. It is whole also where the
  project's checkout is sparse.
- **Refused:** a project that is no Git repository or has no commit, a partial clone
  (the checkout would download files), a repository that reaches `~/dotfiles`, and a
  project with a `:` in its name.
- **No hook runs,** as in the copies of a team job.
- **A start that fails** removes the worktree and branch it made, only while nothing
  was done with them and never by force. What can't be removed stays, and the error
  names it.
- **What counts as one:** a folder of that shape, with no link on the way, which
  shares its Git directory with the project of that name, each naming the other. Any
  other folder there is not used.
- **The rules** are those of any project chat: the worktree is the chat's folder. The
  main checkout, the other worktrees and the shared Git directory are outside it.
- **Project rules** such as `AGENTS.md` are the worktree's own, as committed.
- **Notes** are the project's: a worktree chat gets them and saves to them.
- **It stays when the chat is deleted,** as it may hold work. To remove one, choose it
  on the Git page and press "Remove this worktree…", which names the ignored files
  that go with it and keeps the branch ([rook-git.md](rook-git.md#removing-a-chats-worktree)).
  `git worktree remove` in a terminal **deletes ignored files, such as a `.env`,
  without a word**.
- **If Rook ends in the middle of a start,** the worktree and branch may stay without a
  chat. A finished one is on the Git page, where a chat can be opened in it.
- **Once it has gone,** its chat can be relinked to a project, like any other.

Not tested: the real engine in a worktree, and a project whose Git filters (such as
Git LFS) run at a checkout.

### Searching the chats

The box above the chats searches every chat's title, folder name ("Home", the
project's, or `<project> / <name>` for a worktree) and messages, questions and answers alike. The code is in
`chat/search.rs`, `store/search.rs` and `lib/sidebar/ChatSearch.svelte`.

```ts
interface SearchResult {
  found: { session: number; title: string; folder: ChatView["folder"];
           before: string; found: string; after: string }[]; // the one used last first
  more: boolean;            // more chats match than the 50 that are listed
}
```

- **Upper and lower case are alike**, also outside English, one character for one:
  "ß" doesn't find "SS", and a letter with an accent is found only as it was
  written. A blank and a line break are alike. Every other character is an ordinary
  one.
- **The piece** is around the first message that matches, or else around the title
  or the folder name. At most 200 characters can be searched for.
- **It is a plain scan**, so there is no second copy of the chats that deleting one
  would have to reach. A test searches a thousand chats of eight messages of about
  800 characters, and fails past 5 seconds. The scan holds the chats' lock, so an
  answer that is being written waits for it.
- **Nothing of it is kept or logged**, neither what was typed nor what was found.

### Deleting a chat

Each chat in the list has a Delete button (×), seen on the open chat and on a row
under the pointer or with the focus. It always asks, with the chat's title and
folder. Cancel has the focus, and Enter never says yes. The code is in
`chat/delete.rs` and `lib/sidebar/DeleteChat.svelte`.

- **The question says what is lost and what stays:** how many messages go, how
  many notes saved from the chat stay in [Memory](rook-memory.md), if any, and
  that backups and disk snapshots made earlier may still hold the chat. Rust
  counts in the store, not from what the window has loaded.
- **The yes is for that number.** If the chat holds another number of messages by
  then, nothing is deleted: the question reads the counts and the files again,
  puts the focus back on Cancel and asks again. Without a count there is no "Delete chat"
  button, and Rust deletes nothing it can't count.

- **Refused while the chat answers or waits for a permission** ("stop the answer
  first"), and for the moment after, while Rook still ends that answer. Rust decides
  this under the lock that starts answers, so a message sent meanwhile is either
  answered and the delete refused, or finds no chat.
- **What goes:** the chat, its messages and [the records of files written in
  it](#writing-a-file) in the store, with [the old versions](#old-versions) they
  keep, the mode it was in, what was read without asking, the engine's
  conversation, which is never used again, and the unsent text in its box. Files in
  its folder stay, as they are. Text that `rook --ask` adds after the question
  opened moves to the next chat's box, unsent, since it may have come unseen.
- **Files Rook may have left are named.** After a yes for this chat Rook may have
  left a `.rook-write-…` file beside a file, for example [the old version of a
  file that another program saved over](#writing-a-file). The question lists those
  Rook told you of, and those of a change it never finished checking. They can hold
  your own text, so look before you remove them. A listed file may be gone
  already: Rook doesn't look. It never removes them, and after the delete it has no
  record of them. The list and the counts are read again each time the chat stops
  answering, and the question has no "Delete chat" button until both are in.
- **The engine's own copy goes too.** OpenCode keeps one of the chat it was started
  for, in that start's private folder. Deleting that chat ends that OpenCode and
  removes the folder. If another chat has asked since, that OpenCode has ended
  already and its folder with it, unless removing it failed then, and the other
  chat's answer isn't touched. The question says "Deleting…" until this is done. If
  the folder can't be removed or OpenCode does not end, the chat is deleted all the
  same and the list says that the copy may still be there. Another start of OpenCode
  may be removing it at that very moment. Rook tries again when it next starts
  OpenCode; after an OpenCode that did not end, only once you have closed and
  reopened Rook.
- **If the store fails**, for example because the disk is full, the whole chat stays
  and the question says why.
- **A chat that is gone already** is no error.
- **The open chat** makes room for the one used last, or for a new one in Home if it
  was the only one.

**What stays elsewhere.** Rook can't take a deleted chat back from:

- backups and snapshots made before, and any copy of `rook.db`;
- free blocks of the disk. SQLite overwrites the deleted text in `rook.db`, but the
  journal it keeps during the write is removed, not overwritten, and a copy-on-write
  file system such as btrfs keeps older blocks (`store/mod.rs`);
- OpenCode's own copy, if Rook died, could not remove its folder or could not end
  OpenCode. Rook tries again at a later start of OpenCode, after one that did not
  end only once Rook was closed and reopened. See "What the engine keeps" below.

## Notifications

So that you can leave Rook working and look away, the desktop shows a
notification when an answer is ready, has failed or waits for your permission,
and Rook's window does not have the focus (`notices.rs`). An answer that you
stopped, or that ended because Rook was closed or reloaded, shows none. Settings
has a switch for this. It is on at first and is kept over a restart in
`$XDG_DATA_HOME/rook/settings.json` (`prefs.rs`).

**What it says.** One of "An answer is ready", "An answer failed" and "Rook waits
for your permission", and for a chat in a project the project folder's name.
Never the question, the answer, a file or a path. The chat's title is left out,
because it is the start of the question. **A lock screen may show
notifications**, so anyone who sees the screen can read this.

Rook starts the system's `notify-send`, found in an absolute folder of `PATH`.
Without the program there are no notifications and no error. A later
notification of a chat takes the place of its earlier one.

**A click** on a notification brings Rook's window forward on the chat it is
about, as `rook --ask` brings it forward and as a click on the chat in the list
opens it, so unsent text stays with its chat. It answers no permission card and
sends nothing, and it takes the focus off any button, so that Enter presses
nothing by accident. A chat that was deleted meanwhile is not opened, and while a
dialog is open the chat on the screen stays.

To hear of a click, `notify-send` is given one action (`--action=default=Open`),
which makes it wait until the notification is clicked or closed. Any program can
show or close notifications, so all Rook takes from it is that its notification
was clicked; which chat that was is what Rook itself remembered. Without support
for actions in the desktop, the notification is shown and a click does nothing.

At most one `notify-send` waits for each chat and eight altogether. A newer
notification of a chat ends the older one's program, and a ninth ends the oldest,
whose notification stays but no longer reacts. They all end with Rook, also when
it crashes.

A notification stays until the desktop removes it, also after you have opened its
chat or answered in Rook: `notify-send` has no way to close one. All of this was
tried only with a stand-in for `notify-send`, not on a desktop. Whether the
desktop lets Rook take the focus on a click is also untried.

## Text size

Ctrl with plus, minus or 0 makes everything in Rook larger, smaller or normal,
also with the focus in the text box or the editor and on the number pad.
Appearance, in Settings, shows the size with the same three choices. The steps are 80, 90, 100,
110, 125, 150, 175 and 200 percent (`text_size.rs`). It is the web view's own
zoom, so the window's layout sees a smaller window as it grows, and the narrow
and short layouts in `tokens.css` take over by themselves. The size is kept over
a restart, with the notification switch.

**At 200 percent** a window of 1000 by 700 has the room of 500 by 350. The
narrow and short layouts apply, but none is narrower than that: the sidebar folds
to icons, 58 wide, which leaves 442 for the chat, and the height is below what a card was
laid out for (500). Use a larger window at the large sizes. This follows from the
sizes in `tokens.css`; no size was looked at in a real window, and neither was
the zoom itself or the keys in WebKit.

## What is saved

Rook's store is the one history that counts. The question and an `unfinished`
answer are saved together before the engine is asked. The growing text is saved
at most every two seconds, as text arrives, and the end at once. If Rook dies in
between, the answer stays `unfinished` in the store and is shown as
`interrupted`. When Rook closes normally, it is saved as `stopped`.

**Carrying a chat over.** An engine remembers a conversation only while it runs.
After a restart, a stop, an error, another model, new words on the Team page, a
chat in another session or folder, or a change of
[the notes](rook-memory.md#which-notes-a-chat-gets), it gets the newest earlier
messages as JSON in front of the question, and is told that they are a record,
not instructions. They come from Rook's store, never from an engine's own files.
The project's rules and the owner's words stand before all else
([rook-team.md](rook-team.md)). The notes come after those, as JSON too, and
before the earlier messages.

**How much of them.** Their text may be half as many bytes as the model's
[longest message](#limits), after the rules and the words: the answer may take a
quarter of the context, and the engine's own words and what its tools read need
room too. That whole message, question included, stays within the longest message
as well. Both rules leave at least 16 KiB for the text and the project's rules
together, which is also what a model without a measured size gets. The notes, at
most an eighth of the longest message, count first: the half is less by what they
take, down to that least.
Where a new engine server got less room than that, the history shrinks until the
message fits it, down to none. A message of the owner that doesn't fit whole
keeps its start. An answer keeps its end, since what comes after it, "go on"
above all, builds on where it ended. In the JSON, `beginning_missing` marks an
answer cut like that. `only_a_part` marks an answer that had ended early and a
message of the owner that was cut: what is missing there is the end. An answer
can have both. Where anything was left out or cut, the answer
says under it that the model didn't get all of the earlier messages. That is
saved in its `problem` at once, and the window shows it when the answer ends.

**An older Rook can't open the store any more.** An update can add to it, as the
[memory switch of a chat](rook-memory.md#the-switch) did (schema 11, the column
`sessions.memory_off`), and as the store for the
[cloud model](rook-cloud.md) does (schema 12). A Rook from before the update then
opens no chats and changes nothing in the store, and Rook makes no backup first. To
be able to go back, close Rook and copy `$XDG_DATA_HOME/rook/rook.db` before the
update.

**What the engine keeps.** While you chat, OpenCode keeps its own copy of the
conversation on this PC, in a folder only you can open. Rook deletes that copy for
good when OpenCode stops, for example when you close Rook or delete the chat. After a
crash it does so the next time it starts OpenCode. Copies from before this was added
stay until you delete them. See
"Deleting them" in [rook-runtime.md](rook-runtime.md).

Words of a conversation go into the store and to the window, and nowhere else.
The chat writes no log, a `ChatError` holds none, and the types that hold them
print as `(private)`. `problem` can hold an engine's own words, so it counts as
part of the conversation.

## Limits

| What | Limit | Beyond it |
|---|---|---|
| A message | one byte for each token of the size Rook last found for the model, and 16 KiB while it has none | refused as `too_long`, with the limit in its `message`. A follow-up longer than the room of its conversation's server starts a new one. If a new server gets less room than the limit came from, the repeated history shrinks to it, and project rules too long for it are named instead of sent. Only a message that is longer in bytes than that room by itself, or with the owner's words, fails and says to send it again |
| An answer | 1 MiB | ended there as `failed`, the part is kept |
| Refused calls in one answer | 200 | ended as `failed` |
| Files read without a card in one answer | 200 | ended as `failed` |
| The input on a card | 64 KiB | ended as `failed`: nobody could judge it |
| [Old versions](#old-versions) of replaced files, all chats together | 100 MB | a file whose old version doesn't fit is not replaced; a smaller one that fits still is |

A slow or stuck window holds nothing up. Text that waits for it is joined, so it
costs about as much memory as the answer. How long a session's history may get
has no limit: `chat_open` sends all of it. The message limit is one byte for each
token of the context (`engines/chosen.rs`), an estimate that leaves room for the
history and the answer. Text that takes a token for nearly every byte, such as
rare symbols, could still overflow it.

Neither a chat's mode nor the list of files it read without a card is kept over a
restart of Rook. After one, every chat asks again, and what was read that way is
no longer shown.

## Open

- **The context length** is set by Rook for each model, as large as fits on the
  graphics card, or 16,384 tokens, slowly, where the card can't hold that
  ("Context" in [rook-runtime.md](rook-runtime.md)). It has not been tried with a
  real Ollama.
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

For the approval card (#59), on 2026-12-23, these were each taken out or broken on
purpose, and a test failed for each: that no yes goes out for an answer that has
ended, the second judgment after a yes, what the engine checks before a yes, the
second look for a linked `AGENTS.md`, that a reloaded page is a no, that only a
read can be allowed, that an answer names the open card, that a crashed engine
ends the answer, and in the window the checks before an answer is sent, the first
second without Allow, the dropping of a repeated press, new buttons for each card,
where the focus goes, and a title that claims no more than the action. After its
second review the same was done for: the list of files read along being
taken last, its stopping at the session's folder, a lost second yes in the
confinement test, and the number of files in the sentence by the buttons. After
its first review the same was done for: the order of the two buttons, the judgment
coming after the engine is ready, the engine's turn taken before it, the list of
files read along (on the card, and again at the yes), right-to-left names, the
confinement test's count of yeses that reached the engine, and the word a search
card and a refusal give.

For the card without lines (#59), on 2026-12-24, `engines/opencode/tests/writes.rs`
was seen to fail on the code before it: a right and a wrong guess at a file now
reach the model alike, at the limits of lines, of characters that can't be seen,
of size and of plain text, and for a file that is or isn't there. The limit of the
time a comparison takes got its case later, with a text from `change/testing.rs`,
and that case was seen to fail when this limit alone answered at once. Counting
only added lines' unseen characters was tried too, and a test failed.

For the bytes on a card (#59), on 2026-12-24, these were each taken out or broken
on purpose, and a test failed for each: each condition of the line-break rule, the
size check after it, the card in place of an answer at once, the count of
look-alike letters and the limit on groups, each limit moved by one, the drawing
of tabs and the note about kept line breaks, and keeping a Git setting's value
from the model while the owner still gets it. After the first review, the same was
done for: the tab that ends a word, the full-width digits, the letter staying in
its box, its hover text and accessible name, the marks on names and their layout
from left to right, and the sentence about boxes in the first view. After the
second: the pattern for a word as one class, the sentence about a marked file
name, and a refusal's two parts on their way out of the engine. After the third:
that sentence with **Review changes**, and the blanks at the end of a name.

For the start mark (#59), on 2026-12-24, these were each taken out or broken on
purpose, and a test failed for each: each condition of the rule, the size check
on the bytes with the mark, the warning for a `#!` behind a mark, the card's
sentence, the card in place of an answer at once, both for a text the mark takes
over the limit and for one that only the mark would tell apart, and each
condition under which a kept mark raises no sentence about hidden characters.

For the mode (#59), the tests are in `policy/tests.rs`, `chat/tests/modes.rs` and
`lib/chat/mode.test.ts`.

For [writing a new file](#writing-a-file) (#59), on 2026-12-24, the tests are
in `chat/tests/writes.rs` and `chat/tests/writes/recovery.rs`, through the real
decision path with the stand-in engine, and in `replacer/tests.rs`,
`change/place/tests.rs`, `store/tests.rs`, `policy/tests/write.rs` and
`engines/opencode/tests/writes.rs`. A crash is a panic at one point of the write.
For replacing a file (#59), on 2026-12-25, the tests are in
`chat/tests/writes/replace.rs` and the same other files, with
`lib/sidebar/sidebar.test.ts` for the question before a delete. Each of these was
broken on purpose, and a test failed: each question about the old file, before the
record and again before the swap, and the one byte read past a card's size; what
is asked of the place of a new file; what is asked of the file that came out, and
the answer "can't tell"; a late write to the old file, and that the Git page's
swap doesn't look for one; a lost attribute, a failed hand-over of them and a
stop; what the system said; the permissions of the new file and the removal of the
temporary one, also when it is gone already; the room for old versions, in the
record and on the card, at its exact edge, asked only for a replaced file, and
giving it back; the update of one row; words not added twice; each condition of
the list of leftover files; each rule of recovery; and in the window, no "Delete
chat" before the list is in, a list that can't be read, a file name with hidden
characters, the list read again when an answer ends and not when the chats are
read again, an earlier reply or failure that comes late, and an earlier failure's
words going away. The failed hand-over was at first caught by no test, as the swap
stops for the same fault, and its test now tells the two apart.
**Not tested for replacing:** a file of another user, another drive or a mount that
appears between the card and the yes, since the wall can make neither; an access
list on a replaced file; a second program writing the database meanwhile; each
"couldn't check" answer, where the system fails while Rook asks about a file or a
folder; an old version that can't be read; and a failure while the new file is
given what the old one has. An attribute that can't be given is only simulated.
Rook checks its whole database each time it opens it. With 100 MB of made-up old
versions, a release build inside the wall took, at the middle of five runs with
the file already in memory: 0.2 ms with none, 26 ms with 100 files of 1 MB, 36 ms
with 10,000 of 10 kB and 92 ms with 100,000 of 1 kB. Adding up the room left,
which Rook does for each card that replaces a file and at each recorded write,
took 45 ms in that last case. A cold read from the disk was not timed.

For [undoing a change](#undoing-a-change) (#59), on 2026-12-26, the tests are in
`chat/tests/writes/undo.rs` and `lib/chat/undo.test.ts`. **Not tested for
undoing:** a real window; a power cut or a killed process; another drive or
another user's file; and the Trash of a drive other than the home drive.

**Not tested for writing:** a real window; a power cut or a killed process; a real
disk or network drive; a version 3 store made by a Rook built from main; a folder
that can't be opened at a yes; a file that grows while it is read; and the two
cases where recovery after a crash says nothing, because the list of unfinished
changes can't be read or nothing can be saved under the answer.

For the yes to a change (#59), on 2026-12-25, the tests are in `chat/tests.rs`,
`chat/tests/writes/gate.rs`, `chat/tests/writes/listed.rs`,
`chat/tests/writes/replace.rs` and `replacer/tests.rs`, and in the window in
`lib/approvals/approvals.test.ts` and `lib/chat/changed.test.ts`. Each of these
was broken on purpose, and a test failed: each part of what can be allowed, the
decision asking it, the answer's thread asking it once more, the engines' lock on
a card without lines, the card's number, a write that keeps the file's size during
the swap, the stamp taken before the look, the stop asked last, the events for a
change and for words under an ended answer, and the list holding its own chat's
changes only; in the window, a yes only below all the lines, off until it is in
view, all of it and not a part, held for a second again after it left, after the
window took the focus back, changed size or said whether it is shown, no second
running while it is hidden, the window asked to speak up at all of it, the later
of two looks counting, the focus it hands to the lines, staying off where the
window can't tell, what the button is read with, no **Allow this once** for a
change, no yes where the backend takes none, Enter (also one from an input
method), events for answers that have ended, a later word of a change replacing
the earlier one, no reason in the list where none was recorded, and the box around
a look-alike letter in a listed path.
`rook/shots.mjs` says of its pictures how much of the yes is in view and whether
it takes a press; in Chromium it was off before it was scrolled to, on a second
after, and off again once scrolled partly away.

**Not tested for the yes:** a real window with a real pointer and keyboard, so
whether WebKit treats focus and Enter, and reports what is in view, as the tests
assume; a real input method; a screen reader with the button's description; a real
model (a real OpenCode, offered `write`, has had the yes with a scripted model in
the model's place); replacing a file on a disk that is really full; whether one second is the right hold; and a write to the old file while Rook
asks which file came out of a swap. The test of the stamp writes while the content
is compared, and there is no point to write from during the other question, so a
stamp moved to between the two would not be noticed if their order were swapped
too.

For the changes Rook could never make (#59), on 2026-12-24, these were each taken
out or broken on purpose, and a test failed for each: the drive, the kind of
drive, the owner and each of the two as read from the disk, the read-only
setting, the special bits, the folder, the system's answer about writing, a link
taken for a folder or for the file, another file under the name, a failed walk
to a new file, a failed check, the home folder the card compares with, the
reasons kept from answers given at once, the card's mark, title and line, the
`.rook-` names, and the warning for an old `#!` file behind a start mark.

**Not tested:** a chat with a real model, offline on the laptop or anywhere else (a
real OpenCode has run chats with a scripted model in the model's place: "The token
gate" in [rook-engines.md](rook-engines.md)); a real window as the listener; a full disk while an answer is
saved; and the time a very long history takes to open. Of the reasons Rook could
never make a change: a real second drive, Windows drive or network folder was not
tried. Their kinds were given to the rule as made-up values; on the real disk it
saw the mounts that live in memory and `/proc`. The system's answer about writing
also counts access lists and a drive mounted read-only, but neither was tried,
nor was a file or folder marked immutable or append-only.

For deleting a chat (#59), on 2026-12-24, the tests are in `chat/tests/delete.rs`,
`engines/opencode/tests.rs`, `runtime/opencode/tests.rs` with `tests/folders.rs`,
`lib/sidebar/sidebar.test.ts`, `lib/chat/conversation.test.ts` and
`lib/chat/drafts.test.ts`. One test with OpenCode 2.6.6 saw its folder gone after a
delete. Each of these was broken on purpose, and a test failed: the two refusals,
the store being changed first, the events the window hasn't had, that only the
deleted chat's conversation is ended, the engine's copy being remembered before the
first message goes, that of the newest start, its failure reported, the lock being
let go before the engine is stopped, that only the chat's own OpenCode is stopped
and only with the engine's turn, that a replaced one is waited for no turn and only
looked at, that a folder or a process that stays is said, and the command's
permission. In the window: no yes while the chat answers or waits, Enter, a double
click and a held Enter in the question, the words for a failed delete and for a copy
that stays, what the window forgets, where `rook --ask` text goes, an old list, the
arrow keys and where the focus goes.

For the counts in that question (#194), on 2026-12-27, the tests are in
`chat/tests/delete.rs` and `lib/sidebar/sidebar.test.ts`.

**Not tested for deleting:** a real window, with the Delete button under a real
pointer and the question in WebKit; a screen reader; a chat of a real model; a disk
that is really full, for which a database trigger stands in; and another start of
OpenCode landing exactly between the wait for the engine's turn and taking it.

## The screen

`conversation.svelte.ts` holds the open session and catches up as described
above. It lives in the app, so an answer goes on while a section is open. Keys and
focus are in `rook/app/src/lib/shell/interaction.md`.

- **Text only.** An answer's Markdown is drawn by Rook's own small parser
  (`rook/app/src/lib/chat/markdown.ts`), which builds elements and never HTML, so
  HTML in an answer shows as text. No image is loaded; its address is shown. A link's
  real address stands beside its words. Pressing it asks first, with that address,
  and only a yes by Space or a click opens it, in the system's browser, under the
  rules for links in pull requests (`git_pull_browse`). A piece of words over
  30,000 characters is shown unformatted. The owner's own messages are shown as
  typed. An answer and each of its code blocks have a Copy button: the answer as the
  model wrote it, a block as it is shown. In code, inline code, addresses, tool
  names, paths and a card's input, invisible, direction and control characters are written
  out, such as `\u{202e}`. All but U+FE0F, which ordinary emoji are written with;
  in a card's paths and a change's lines, one that changes nothing is written out
  too.
  In a card's paths and tool name, tabs and line breaks are written out too.
- **Right-to-left names.** Each part of a path on a card, in its list of files,
  above the lines of a change and in why one can't be shown, is laid out from
  left to right on its own, and each group of right-to-left letters in it on its
  own again. So folders keep their places, and a name such as `א.txt.sh` can't
  show its start at its end. Two right-to-left words in one name stand in the
  order they are stored in, which reads backwards. A card's input, shown for a
  call that is no change, is cut at slashes, quotes and line ends. What stands
  between two of those is drawn as it reads: two such names in one string with
  only a space between them look swapped, and one that starts right to left is
  laid out so.
- **The approval card** (`lib/approvals/`) is above the text box, in every
  location. It never takes the focus. Its buttons are Allow this once and then
  Refuse, on screen as in the document, so that Shift+Tab from the text box reaches
  Refuse first. Allow this once is off for the card's first second. A card shows
  the session on the screen; another session that waits says so in the list.
- **Beside the code.** On the editor's page the owner can have this chat in a
  column to the right of the code (the button at the end of the editor's top bar,
  or Ctrl+Shift+J). It is the one chat of the chat page: only its styles change, so
  the text, the scroll place and an open review stay. It never opens by itself, and
  whether it is open lasts while Rook runs. A window under 1100 px has no room for
  it: the button then leads to the chat page, and a chat that is in use when the
  window gets that narrow goes there by itself. A card there follows the same rules,
  and every move between the page, the column and out of sight starts the second of
  Allow this once, Review changes and the yes to a change again. Opening it puts the
  focus in the text box, never on a card. While it is in sight, no bar says that
  its card waits (`shell/chatBeside.test.ts`).
- **The mode** of the chat on the screen is written under the text box, in every
  location, with the button that switches it. A Home chat has no button.
- **The typed text** leaves the box only once `chat_send` has worked. It belongs to
  its session (`drafts.svelte.ts`): in another session the box holds that one's text,
  and the list says "Unsent text". A window that reloads loses it: it is kept nowhere
  else.
- **The list** has the sessions under their folders. Home is first, then the project
  used last, and in each the session used last. Under each title stands when the
  chat was last used: "Today 14:05", "Yesterday" or a date, by this PC's calendar,
  as of when the list was last read. Each folder that can be used has a
  button that starts a session in it at once; "New session" offers all of them. A
  closed folder opens when one of its sessions comes on the screen. Which ones are
  closed is forgotten with the window. Each session has a button to rename it and
  one to delete it (see
  [Deleting a chat](#deleting-a-chat)).
- **Going to another session** stops nothing. The list shows where an answer is
  written or waits, and Stop is for the session on the screen. A message that fails
  after the switch is reported as one of another session. Until the other one is
  open, what is typed belongs to the one still on the screen.
- **For one second after a switch nothing is sent**, if the box then holds text or
  the owner was just typing: that press was meant for what was there before. If they
  type on, the second begins anew with every key.
- **Stop** looks again after two seconds if the end of the answer hasn't come, and
  can then be pressed again.
- **Text from `rook --ask`** goes into the box of the session on the screen and stays
  with it. It isn't sent by Enter until you press Send or empty the box. See [rook-instance.md](rook-instance.md).
- **Following.** The view stays at the end of a growing answer until the reader
  scrolls up. It draws 100 messages at first, and more on request.
- **The folders are looked at again** when the window gets the focus, when an answer
  begins, waits or ends, and when a session is opened. Nothing watches them in
  between.
- **What the view of a session lacks:** why an answer waits for the engine's turn.

The tests use Tauri's `mockIPC` and a browser stand-in that lays nothing out. The
layout was looked at in the pictures of `rook/shots.mjs`, from Chromium with made-up
conversations, from 1440x900 down to 1000x500 and 600x700. They show the card for an
ordinary read, a long path, hidden characters, and right-to-left folders with files
read along, the line for a read outside the project, and the cards of changes, those
also at 600x500. No test lays a window out, so the script also says of each picture
whether the text box or Stop is out of sight. Of the cards' pictures, only some at
600x500 have one out of sight, reached by scrolling. Below a card without lines that
has a long reason, Stop is out of sight and the text box is in view. Below a change
card with a warning, and below the review of a short file with one, both are out of
sight. Below the review of a long file with a warning, only Stop is. In a window too
short for a notice and a long text at once, the part with the text box scrolls, and
the status line with the folder stays in view.

For sessions and folders (#68), each of these was taken out on purpose to see a test
fail: the check for exactly the bound folder and for today's home, what keeps a used
session or one with unsent text from being taken again, the pause after a switch, the
session a text or a failed message belongs to, the new list when a folder is missing,
the focus after a failed relink, the second look after Stop, the writing out of
invisible characters, the groups and their order, the opening of a closed one, and the
folder of a group's button. The pictures show the groups, a missing folder and the
relink, also in a narrow window.
**Not tested for #68:**

- a real window: focus after a session starts or a relink fails, the folder choice as
  WebKit draws it, the arrow keys in the list, and how a long list scrolls;
- a screen reader with the groups, the descriptions tied to the buttons and the
  announcement after a switch;
- a real engine: that it works in the new folder after a relink, and what a model
  makes of earlier messages that name old paths;
- a folder that vanishes while an answer is written, seen in the window;
- the system's chooser opened from the relink form, in a real window;
- a folder on a disk that is unplugged, hangs or is slow, and one mounted over a
  project;
- a Projects folder with thousands of entries, and a list with thousands of sessions;
- a folder that can't be read, if the tests run as root, who can read all of them;
- a home folder that really moved, instead of a made-up one;
- whether one second is the right pause for a real owner;
- a store with sessions from before #68 on a real PC.

**Not tested:** a real window, with real scrolling, growing of the box and focus in
WebKit; Enter and Space on the real buttons; a real input method; a screen reader; a
real backend or engine behind the screen; and the speed with an answer near 1 MiB or
thousands of messages.
