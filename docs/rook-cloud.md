# Rook and the cloud model

The plan (issue 253) is to let Rook use one cloud model, DeepSeek, through the
Vercel AI Gateway. **You can't reach it yet:** no command, screen, setting or
entry in the model picker asks you for a yes or makes a chat cloud. Only tests
do. The rest is built: since database version 12 the store keeps your yes for a
project folder and which chats and messages are cloud (`store/cloud.rs`), the
chat can ask for that yes and take it back ([The yes](#the-yes)), and a chat
marked cloud is answered by [the cloud engine](#the-cloud-engine) (see
[A cloud chat](#a-cloud-chat)).

A yes is for a path and for the folder that was there: its inode number (the
filesystem's number for it) and its birth time. A folder without a birth time
gets none. A folder deleted and made again, or copied there, is not allowed.
This **can't** tell that a btrfs snapshot or rollback put the folder back, that
its contents changed, or that a disk cloned block for block is mounted there.

**Spending:** the owner decided that the limit is the one set at Vercel for the
gateway. Rook keeps no limit, ledger or cost count of its own. When Vercel
answers that the limit is reached or that the credit is used up, Rook says so.

## A cloud chat

- A question in a chat marked cloud goes to the cloud engine, and only while its
  project is allowed. In Home, or without the yes, it fails and nothing is
  saved. Rook never answers a cloud chat with a model of this PC instead, nor a
  local chat with the cloud.
- The question and the answer are both marked cloud. The chat can't be switched
  while the question is being saved.
- Pinning a model of this PC, or taking a pin off, makes the chat a local one
  again, and first stops a running cloud answer. A model chosen for all chats
  does not change a cloud chat.
- A relink makes the chat a local one, and marks what was said so far as of
  another folder (database version 13). No later cloud question takes it along.
  The old answers keep their label.
- Sending a cloud question loads no model on this PC and frees none. Team jobs,
  the Git page and the choice for all chats use local models only, also in an
  allowed project.
- When the relay refuses a request, the failed answer says why in Rook's words
  (no network, no key, key refused, spending limit, no credit, no provider that
  keeps no data, and so on) and keeps the text written so far. Rook does not try
  again by itself. Such an answer reads failed also if OpenCode reports success.

## What a cloud question takes along

Of the earlier messages, a question to a cloud engine takes only those marked
cloud and said since the chat got the folder it has now, filtered before the
history is cut to size (`chat/prompt.rs`, `may_go`).
A conversation that a local engine holds is never continued by a cloud one. A
question that was asked on this PC is not retried in the cloud: you send it
again. The project's rules, your words for the chat role, notes you allowed for
the cloud and the new question still go. Local chats take all earlier messages,
as before. When messages were left out this way, the answer says so in one
line: "Earlier messages written on this PC, or before this chat was relinked,
were not sent to the cloud."

## What the window shows

- Every cloud answer is named "Cloud: DeepSeek Flash", also while it is written
  and when it failed or stopped. The name goes by the message's own cloud mark.
- A cloud chat has a line by the composer: "Cloud: text leaves this PC". A screen
  reader reads it with the text box.
- The card for a read in a cloud answer says that allowing sends the file to
  DeepSeek.

## One request

`cloud/client.rs` sends one `POST /v1/chat/completions` to
`ai-gateway.vercel.sh` with the system's curl. The key and the body go in on
curl's input, never in its arguments or a file. curl gets no environment, so no
proxy, and follows no redirect.

- The model's name is dated, so the model can't change unnoticed.
- The body holds only the model (`deepseek/deepseek-v4.1-flash-1214`, no other
  one to fall back to), the caller's messages, function tools and output limit, the
  stream switch, and `providerOptions.gateway.zeroDataRetention`, which asks the
  gateway for a provider that keeps no data. With `stream`, it also holds
  `stream_options.include_usage`. A message or tool with any other field is
  refused, not trimmed. The one extra field is `reasoning`, the gateway's name
  for the model's thinking, as text in an assistant message that holds tool
  calls, as the model may ask for it back.
- There is never a second try. A refusal is reported in Rook's own words.
- Limits: 2 MiB of request, 256 KiB for a line and 32 MiB for an answer, two
  minutes of silence in a stream and ten minutes in all. Stopping ends curl.
- Usage that the gateway doesn't report is reported as missing, not as zero.

Its tests use stand-ins on loopback. No request has been made to the real
gateway, so how it really answers is known only from its documentation.

## The relay

OpenCode runs in a sandbox and must never see the key. So `cloud/relay.rs` is a
small server that OpenCode talks to instead: it listens on 127.0.0.1, on a port
the system picks, for one launch of OpenCode, and sends each request through the
client above. Only the start of OpenCode below uses it.

**Who may ask.** Only `POST /v1/chat/completions` with the relay's own Host, its
own token (256 random bits, new for each relay) as the bearer, a JSON content
type and one `Content-Length`. A request with an `Origin` header, which is what a
web page sends, is refused, and so is anything whose end is not certain
(`Transfer-Encoding`, a header twice, more bytes than announced). All of these
get the same refusal before any of the body is looked at. At most 8 connections
are open at once, the request line and headers may hold 16 KiB, the body the
client's 2 MiB, and a request has 30 seconds to arrive.

**What goes out.** The request must name the client's model. Messages, function
tools, the output limit (8,192 tokens if none is named, never more than 32,768)
and the stream switch are passed on. These fields are dropped: `stream_options`,
`temperature`, `top_p`, `frequency_penalty`, `presence_penalty`, `seed`, `stop`,
`store`, `reasoning_effort`, `prompt_cache_key` and `parallel_tool_calls`.
`tool_choice` may be `auto`, or `none`, with which no tools are sent. Any other
field is refused, in a message and a tool call too, and so are pictures and
files.

**Thinking.** OpenCode 2.6.6 reads an answer's `reasoning_content` first and
`reasoning` otherwise, and sends thinking back under the name it read it under
(read in the installed program). The relay gives it `reasoning_content`, takes
either name back, and sends the gateway `reasoning`. It passes thinking on only
beside tool calls, and takes `reasoning_details` and `reasoning_opaque` out of
answers, so that OpenCode does not send them back.

**Permission and the key.** Before each request the relay asks a function it was
given, `may_send`, and sends nothing when it says no. `Chats::may_send_to_cloud`
is the answer for a chat (see [The yes](#the-yes)), and each cloud chat gives its
relay that one. The key is then read from the keyring for that request alone.

**Ending.** When OpenCode closes the connection, or `stop_answers` or the end of
the relay stops the turn, curl is ended. The relay never tries again, and tells
OpenCode not to: every response says `x-should-retry: false`, and an error inside
a stream has the code 400, after which OpenCode 2.6.6 does not retry. An answer
too large or a request too large is never reported as 413, after which OpenCode
would summarize the conversation by another paid request.

**Why it refused.** The relay keeps the kind of the latest refusal (permission,
key, gateway, or what was wrong with the request) until Rook takes it, and
nothing of the request. It keeps nothing for a request without its token, which
anyone on this PC can send, and nothing for a stop. Nor for a request that
offers no tools, as OpenCode's title request beside an answer does: its reason
would be mistaken for the answer's. A request refused before it can be read is
kept.

The relay is not a local model: it is its own type, and it answers nothing that
could describe one, so the locality check never counts it as local.

## The yes

Project text goes to the cloud only after the owner's own yes in Rook, once per
project (`chat/cloud.rs`). No command reaches any of this yet, so nothing in
Rook can ask for or record one. No command-line flag, setting file or tool of a
model does either.

- **Asking and allowing** are two calls. `ask_cloud` returns the question with a
  token that works once, for five minutes; `allow_cloud` records the yes only
  when that token comes back. The project is the one of the chat in the store,
  never a path from the window. A worktree counts as its project, and Home is
  never asked about.
- **The yes is for the folder** that was there when Rook asked. If another one
  stands at that path, it is not allowed.
- **Before each request** `may_send_to_cloud` wants an answer of that chat being
  written in the cloud, the chat's folder leading where it did when it was asked,
  and the yes. Anything that can't be read means no.
- **`withdraw_cloud`** first closes the relay of a cloud server that works in
  that project, without waiting for the graphics card, so that no request still
  goes out. Then it removes the yes, ends that project's cloud answers as
  stopped, and stops that server. A request already at the gateway has been
  sent; closing ends the rest of its answer. If the yes can't be removed, you
  are told that the project is still allowed.

## OpenCode for the cloud model

`Runtime::opencode_cloud(upstream, start, ended)` starts OpenCode for the cloud
model. The caller gives all the relay sends with, `may_send` included; there is
no default.

It uses the same launch folders, password, sandbox and checks as a local start
([rook-runtime.md](rook-runtime.md#opencode)), with these differences:

- Its config has one provider, `rook-cloud`, which is the relay's address, and
  one model, `deepseek/deepseek-v4.1-flash-1214`. It holds the relay's token for
  this launch, never the gateway key. Policies, permissions and plugins are those
  of a local start.
- OpenCode plans with 128,000 tokens of context and 8,192 of answer. These are
  not the model's measured figures.
- The sandbox lets it connect to the relay's port alone, not to Ollama's. As for
  a local start, a port counts at any address
  ([rook-engines.md](rook-engines.md#the-sandbox)): an internet server on that
  same port could be reached by a program that is out to do so.
- Ollama and ComfyUI are not asked and no graphics card room is looked for. The
  start takes the `Turn` only so that one start at a time replaces the server.
- It gives a `CloudLaunch`, a type of its own. Nothing that takes a local
  `Launch` takes it; only the cloud engine does.
- With a `CloudLaunch` the runtime can send the server the requests it may send
  a local one, check it again, interrupt a session and discard it. A check that
  finds the server not as Rook set it stops it; a replaced folder or a late
  answer is refused and leaves it running.

Rook still runs one OpenCode server. A cloud start stops a local one, and a local
start stops a cloud one; a request made earlier never replaces the server of a
later one. The relay is closed with its server: when Rook replaces or stops it,
when its check fails, when Rook exits, and within moments of OpenCode ending by
itself. If the relay can't start, OpenCode is not started.

## The cloud engine

`engines/opencode/cloud.rs` is the engine for the cloud model. It runs the same
session as the [local adapter](rook-engines.md#opencode), over a server that
takes no turn of the graphics card. Only a cloud chat uses it.

- Its one tool is `read`. A write or a command that the model asks for all the
  same is refused without a card.
- Reads are stricter than in a local chat; see below.
- The server is checked again before each follow-up and after a card, and a
  folder put in the place of the chat's gets no yes.
- A follow-up longer than the 128,000 of the context is not sent.
- Stop ends the request to the gateway in Rook's own relay, then asks OpenCode
  to stop, so the paid request ends also if OpenCode does nothing.

### Reads for the cloud

The engine says where it sends what it reads, not the chat, and one that says
nothing counts as the cloud (`Engine::kind`, `policy/mod.rs`).

- **Never read, no card:** a file that a local chat asks about by its name (keys,
  `.env` files, databases, shell histories and more, `policy/sign_ins.rs`), by
  the name as written or where it leads, and a file with a second name. This
  also holds for an `AGENTS.md` that comes along with a read, and for the
  project's rules that Rook puts before a first message.
- **Nor a list of passwords,** such as `passwords.csv`, `password.txt` or a
  password manager's export (`PASSWORD_LISTS`), and their copies. A local chat
  [asks before it reads one](rook-engines.md#reading-without-a-card).
- **Every other read gets a card, each time.** A cloud chat is not offered the
  mode that reads without asking, and a mode picked before counts for nothing.
- Nothing is written or searched. The deny list and the chat's folder hold as
  in a local chat. All of it is judged again at the yes.
- **What this does not do:** the list is of names and is not complete, and
  nothing looks into a file, so a password kept in a file with another name (a
  key called `github_rsa`, a copy of a whole `.ssh` folder under a new name)
  goes once you approve it. A program that swaps a file between your yes and the
  engine's read wins, as in a local chat. A card for a folder sends
  the names in it, also of files that are never read. Notes go by their own yes,
  whatever they were made from.

## What a first real request has to prove

The gateway was only ever a stand-in. The installed OpenCode was run against
the relay and that stand-in: it ran a tool call, sent the thought back beside
it, and did not ask again after a 429, a 500 or an error inside a stream. Run
that again after an update of OpenCode:

```
tests/walled cargo test --manifest-path rook/app/Cargo.toml -p rook --lib cloud::relay_opencode -- --ignored
```

That OpenCode was set up by the test, not by Rook. The real one has never run
with Rook's config for the cloud model or in Rook's sandbox for it; those are
tested with a stand-in alone. It made a request of its own
for a title, so one message with one tool call was three paid requests. Before
the cloud model is relied on:

- the gateway takes the body as the client writes it, and has a provider for the
  model that keeps no data;
- the model's thinking comes as `reasoning`, in a stream as `delta.reasoning`,
  and the gateway takes it back under that name beside tool calls, so that a
  second step after a tool call is answered;
- the errors and their types are those the client expects;
- OpenCode as Rook sets it up sends only fields that the relay knows, and how
  many requests it makes for one message, titles and summaries included;
- a stopped answer is also stopped, and no longer charged, at the gateway.

## The key

You store the key in the desktop keyring yourself, once, in a terminal. Rook
never asks for it and never writes it anywhere.

```
secret-tool store --label='Rook: AI Gateway key' application rook purpose ai-gateway
```

Type the key at the prompt. `cloud/key.rs` reads it back with
`secret-tool lookup` for one request at a time. Set the spending limit at
Vercel.

- `secret-tool` says nothing both when there is no key and when you dismiss the
  keyring's unlock prompt, so Rook can't always tell the two apart.
- Any program that runs as you can read an unlocked keyring.
- Rook does not wipe the key from its memory after use.
