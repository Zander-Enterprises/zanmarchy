# Rook's runtime

The runtime is the one part of Rook that talks to the local AI programs:
Ollama (chat models), ComfyUI (image models) and OpenCode (the agent between
Rook and Ollama). Every other part of Rook asks it which programs run, which
model is loaded and whether a model is local, instead of talking to them in
its own way. The code is in `rook/app/src-tauri/src/runtime/` (issue #13, R2 in
the [plan](plans/zanmarchy.md)).

## Fixed names and ports

| Name | What | Address | Who starts it |
| --- | --- | --- | --- |
| `ollama` | Ollama, chat models | `127.0.0.1:11434`, or `OLLAMA_HOST` | Rook at startup: `ollama serve` on its loopback address, unless something answers there already; an Ollama already running is left alone and never stopped |
| `comfyui` | ComfyUI, image models | `127.0.0.1:8188` | Rook, on demand: `~/Tools/ComfyUI/.venv/bin/python main.py --listen 127.0.0.1 --port 8188` in `~/Tools/ComfyUI` (`ROOK_COMFYUI_DIR` moves the folder) |
| `opencode` | OpenCode's server | `127.0.0.1:4096` | Rook, on demand: `opencode serve --hostname 127.0.0.1 --port 4096` |

`OLLAMA_HOST` is read the way the `ollama` command reads it (`host`,
`host:port` or `http://host:port`): quotes around it are dropped, an empty value
is `127.0.0.1:11434`, and `http://host` without a port means port 80. One
difference: for a port that can't be read, Ollama takes its default, while Rook
treats the whole address as unreadable.

## Is a model local?

`runtime/locality.rs` holds the rule, in one function (`locality::check`).
Rook and the security AI (#28) both use it; nothing else may decide this.

A loopback address alone does not prove a model is local: Ollama serves its
cloud models through the same daemon on `127.0.0.1`. So a model is **local**
only when both hold:

1. **The endpoint is loopback**: a literal `127.x.x.x` or `::1`, or
   `localhost`, over plain `http://`. Names are never resolved, so
   `/etc/hosts` can't make a remote host local. Anything else, including
   `0.0.0.0`, `https://` and a name such as `127.0.0.1.example.com`, is
   reported as **leaves this machine**. Rook never contacts such an endpoint
   itself; callers send it through the cloud preview, and the security AI
   refuses it.
2. **The model is not a cloud model**. It is **refused** when its tag is
   `cloud` or ends in `-cloud` (`tiny:cloud`, `tiny:v1-cloud`), when Ollama's
   catalog entry (`/api/tags`) or its details (`/api/show`) name a
   `remote_host` or `remote_model` at any depth, when it is not in the catalog,
   when its details are empty, or when its name holds a space. When Ollama can't
   be asked, the model is not used either, and the error names the cause (not
   running, timed out, unexpected answer).

The HTTP client in `runtime/http.rs` takes only a `Loopback`, a type that can't
hold any other address, as a second layer. The one way past it is a `Link` to a
machine of the owner's: see "Your other machines".

## Your other machines

A PC with more memory runs larger models, so Rook can use one more machine of the
owner's (P-D34). So far it only looks: the owner chooses a machine on the Team
page, and Rook shows the version of its Ollama and the models a chat could use.
Chats and jobs don't use them yet. The code is in `runtime/machines/`.

**Whose machine it is, Tailscale says.** Tailscale is the private network between
the owner's machines. Rook runs `tailscale status --json` on this PC and uses a
machine only if all of this holds (`tailnet.rs`):

- it is signed in as the same user as this PC. A machine with a tag belongs to
  the network and not to a person, so it doesn't count, and a PC that has a tag
  itself finds no machine;
- it is online, and its sign-in hasn't run out;
- Tailscale has a network device of its own on this PC (`TUN`). In its
  "userspace" mode it has none, and a connection to such an address would leave
  by the ordinary network, where another machine may have that address;
- its address is in one of the ranges Tailscale gives out: the shared one of
  RFC 6598, or `fd7a:115c:a1e0::/48`. It comes from this same answer. A name is
  never looked up, so nobody can lead it elsewhere.

**The way there** is a `Link` (`link.rs`): a port on this PC's loopback, open only
while it is needed, that passes each connection on to port 11434 of the machine.
It asks Tailscale again for every new connection; one that is open already goes
on until it ends. While a link is open, any program on this PC can use it. That is
seconds now. A link that stays open for a chat needs a token first, as the cloud
relay has ([rook-cloud.md](rook-cloud.md)).

The rule stands in one place, so Rook's Ollama client, and later the sandbox
around OpenCode, need no way off this PC of their own. Rejected: letting
`runtime/http.rs` connect to other addresses, as then each caller would have to
ask first.

What answers behind a link is **not on this PC**, though its port is. So the
Ollama behind it stays inside `runtime/machines.rs`, and `locality::check` is used
there only to leave out cloud models. It must never decide that a chat, a note or
the security AI may go there.

**When it contacts the machine.** Only when the owner presses "Check its models".
Opening the page and choosing a machine ask only the Tailscale on this PC. A look
that takes over a minute is given up. The choice, Tailscale's ID and the name, is
a row in Rook's settings.

**Owner step on that machine.** Ollama has no password, so it must not listen on
that machine's other networks. Leave it on loopback, and let Tailscale pass the
port on inside the private network only:

```bash
tailscale serve --bg --tcp 11434 tcp://localhost:11434
```

Whoever may reach that machine in the Tailscale network can then use its Ollama.
Neither this command nor a real second machine was tried yet.

## Which model

The owner chooses a model beside the text box, for every chat, or pins one to
this chat. A pin wins for its chat. A pinned or chosen model is the one that is
asked, or the message isn't sent: it stays in the box and the error names the
model. Without either, `Ollama::choose` takes the first installed model of the
owner's families, in this
order: `qwen3-coder`, `qwen4`, `qwen3.8`, `gpt-oss`, `qwen3.5` (`FAMILIES` in
`engines/chosen.rs`), and after them any other by name. It asks Ollama each time a
message is sent, so a model that was just downloaded or removed counts at once.

Left out are models that aren't local (see above), those that Ollama says can't
write text or use tools, such as embedding models, and the `rook-…` entries that
Rook makes itself. With none left, the chat says so. Rook downloads no model.
The list of the picker (`Runtime::models`) leaves out the same, in the same
order, so without a choice its first entry is the model that answers.

**Models in a system Ollama's store.** Rook starts `ollama serve` as the owner,
and it gets Rook's environment, so an `OLLAMA_MODELS` the owner set reaches it.
Models that a system `ollama.service` pulled are in the service's own store,
which Rook's Ollama doesn't see. So where Rook started that Ollama and its list
has no model, Rook looks, without rights (`runtime/service.rs`):

- an `ollama.service` in `/etc`, `/usr/local/lib` or `/usr/lib` (not a masked
  one): the message says to close Rook, run
  `sudo systemctl start ollama.service` and open Rook again, or to pull a model
  as yourself;
- else the folder `/var/lib/ollama` or `/usr/share/ollama`: it says to pull a
  model as yourself;
- else only the usual message.

Rook starts no service, changes no store and reads no model file, so it can't
tell whether the service's store has any model.

Choosing loads the model at once (`Runtime::load_chat_model`), and nothing can
be sent until it has loaded. A model that can't be loaded isn't saved. No model
is changed while an answer is written in any chat.

At startup Rook also loads the model chosen for all chats, or without a choice
the one it would take itself (`Runtime::warm_up`), by the same checks as a chat,
so the first answer comes sooner. A chosen model that is gone is not replaced:
nothing is loaded, and the picker says that it is missing. A store that can't be
read counts as no choice. Pins of single chats don't count here. A message sent
meanwhile waits for the load. If Ollama has another model loaded or ComfyUI runs,
nothing is loaded yet: only a message takes the card from another program. Two
limits: Rook doesn't see other
programs that use the card, such as a game, and then fills what they left free;
and it looks once, so a model that another program loads in the seconds after
that can still be unloaded.
Ollama frees the graphics memory after five minutes without use, and the next
message loads the model again. If the load fails, nothing is shown until a message
is sent, which then fails with the reason.

## One model at a time

The laptop's GPU addresses 6 GiB, so two loaded models can make it unusable.

- `Runtime::use_chat_model(name)` checks the model as above, then frees
  ComfyUI's models: it refuses while ComfyUI runs or queues a job
  (`GET /queue`), asks for the unload (`POST /free`, which ComfyUI answers
  before it unloads anything) and waits up to 30 seconds until
  `/system_stats` shows at most 256 MiB held by PyTorch on each GPU. Then it
  unloads every other Ollama model (`/api/generate` with `keep_alive: 0`) and
  waits until `/api/ps` shows no other one. If any step fails, so does the call.
- `Runtime::before_image_job()` unloads every Ollama model and fails with
  "still loaded" if one stays. If `OLLAMA_HOST` names another machine, it asks
  `127.0.0.1:11434` instead, since an Ollama may run here too; if nothing
  answers there, there is nothing to unload. It fails if `OLLAMA_HOST` is
  `0.0.0.0`, one of this machine's own addresses other than loopback, or can't
  be read: that Ollama may use this GPU, and Rook asks only loopback addresses.

Both return a `Turn`. The caller holds it until the chat request or the image
job is done; until then, every other caller waits. Take a new one for each
request, and never two on one thread: the second would wait for ever. It may move
to another thread, but waiting for one blocks, so do that off the main thread. When `OLLAMA_HOST` is not
loopback, `use_chat_model` answers "leaves this machine" at once, without a turn.

This binds only callers in Rook. A prompt sent to Ollama, or a job queued in
ComfyUI's own page, from outside Rook can still load a second model. So can an
Ollama on this machine at an address Rook doesn't ask: another port, or one
behind a host name in `OLLAMA_HOST`. A ComfyUI that Rook didn't start but that
answers on its port is still freed: it uses the same GPU.

### A second model beside it

Loading a model for every small task is slow, and a 16 GB card has room for two
smaller ones. So the owner can name a second local model, which stays loaded
beside the chat's (P-D33). `ROOK_SECOND_MODEL=<name>` in Rook's environment names
it; without it, Rook keeps one model as above. The Team screen will replace the
variable.

- The second model is loaded first, with the least context (16,384 tokens). The
  chat's model then gets as much as fits in the room left, by the same search as
  alone (see "Context"). Without that order it would fill the card.
- After each load Rook asks Ollama where both are. The pair counts only if both
  are wholly on the card. Ollama may unload the second model to make room; that
  counts as not fitting.
- If the two don't fit, the chat's model gets the card alone, as before. A new
  conversation tries the pair again after an hour, since each try loads both.
- The size a model has beside the second one is remembered apart from its size
  alone. So it gets the whole card again when the second one is gone.
  Only the size alone is kept between starts, so a new start finds the size
  beside the second model again.
- A conversation keeps the context its server was started with. If the second
  model doesn't fit beside that, it stays out until a new conversation.
- Each message keeps the second model for five more minutes, as Ollama counts.
  One that was dropped during a longer answer or a pause comes back with the next.
- The second model passes the same locality check. One that is missing, not
  local, can't be loaded or takes fewer than 16,384 tokens is left out, and the
  chat goes on without a message. The loaded models in `runtime_status` show
  whether it is there.
- An image job still unloads every model.

Rejected: letting Ollama choose what stays, as it may put part of a model in
ordinary memory, which is slow. This keeps two models loaded; it doesn't let them
answer at once. The `Turn` still goes to one caller at a time.

## Child processes

Ollama, OpenCode and ComfyUI are Rook's children (P-D10), in
`runtime/children.rs`. systemd user units were rejected: more moving parts, and
they would keep models loaded while Rook is closed.

- **Ollama at startup.** `Runtime::start_ollama_in_background()` runs `ollama
  serve` on the loopback address of `config.ollama`, with `OLLAMA_HOST` set to
  that address and up to 30 seconds to answer, on a thread of its own so the
  window opens at once. Only the real app calls it, never `register` in tests.
  It starts nothing when `config.ollama` is not loopback. If another program
  already answers, Rook uses it and never stops it. A chat sent while Ollama
  starts waits for it within the same limit, rather than failing with "not
  running"; when `ollama` is not installed, the error says so.
- **On demand.** `Runtime::start_comfyui()` and `Runtime::opencode(...)` start
  one unless it already runs, and wait until it answers on its port (120
  seconds for ComfyUI, 30 for OpenCode). If it ends first or takes too long, it
  is stopped and the error carries its last 20 stderr lines.
- **Someone else's.** If another program already answers on the port, Rook
  never stops it. It uses it as Ollama or ComfyUI, but never as OpenCode.
- **A namespace of their own.** Ollama and ComfyUI are started through
  `/usr/bin/bwrap` in a process-id namespace of their own
  (`runtime/namespace.rs`): when the program or Rook ends, the kernel ends all
  that is in it. It is not a sandbox: files, devices and network stay as they
  are. Two things do change. `bwrap` runs without root, so it needs a user
  namespace: files of other users show as `nobody`, and no setuid program works
  inside, `nvidia-modprobe` among them, which the NVIDIA driver uses to load its
  compute module if nothing loaded it yet. And the processes Rook sees first are
  two of `bwrap`, with the program below them. If `bwrap` is missing, may not
  make the namespace or can't find the program, the program starts as it is,
  and Rook says so on its standard error. `KEEPER` in that file turns it off
  for good. An Ollama that Rook didn't start is not touched.
- **Stopping.** Each child runs in a session of its own, so it and what it
  starts form one process group. Stopping sends SIGTERM to that group, waits
  three seconds, then SIGKILL. Before each signal `src/group_signal.rs`, which
  Git calls use too, checks that the child is still Rook's own, not yet reaped,
  and still leads that group. If not, nothing is sent and Rook doesn't wait for
  it. The child is reaped last, so its group number can't have been reused by
  another program. No other process is ever signalled. After each child it
  stops, ComfyUI too, Rook waits until everything that holds the child's
  standard error has closed it, and then until nothing answers on its port, five
  seconds at most for both. The two `bwrap` of a namespace ignore SIGTERM, so
  Ollama or ComfyUI can still end by itself within the three seconds; SIGKILL
  then ends the whole namespace. OpenCode's child is the `bwrap` of its sandbox, which
  ends at SIGTERM and takes all inside with it, in other groups too. The second
  wait is needed: with a real OpenCode the port stayed taken a few milliseconds
  after standard error closed, and about one new conversation in five then failed
  to start (#59).
- **When Rook exits.** Tauri's exit event stops every child, and nothing new
  starts after that. A panic elsewhere in Rook doesn't prevent it.
- **When Rook crashes.** Each child is started with Linux's parent-death signal
  (SIGKILL, so a child can't ignore it), from one thread that lives as long as
  Rook. If Rook dies, the kernel ends the child at once. What the child started
  goes with it: for Ollama and ComfyUI with their namespace, for OpenCode with
  its sandbox. **The gap** that is left: where Ollama or ComfyUI started without
  a namespace, what it started keeps running until it ends by itself or the
  owner stops it. For Ollama that may be the process that runs a model, which
  then keeps its graphics memory; neither was tried with a real Ollama.

## Context

*Context* is how much text a model holds at once, counted in tokens. Ollama cuts
a longer prompt without an error, and OpenCode's requests can't name a length.
So Rook sets it itself, as large as fits **wholly on the graphics card** and as
the PC's free memory allows ("Memory" below), checks what it got, and tells
OpenCode that number (`runtime/context.rs`, #246). Parts
of a model in normal memory would give more room but much slower answers, so
Rook takes no more room that way. Where the card can't hold even 16,384 tokens,
it chats slowly at that size and says so (#252, "Slow" below).

- **Rook's entry.** For each chat model Rook makes an entry of its own in Ollama,
  `rook-<model>-<8 hex digits>`, with `/api/create`, from the model with
  `num_ctx` set. It shares the model's files, so it takes almost no disk space,
  and `ollama list` shows it. It carries a licence line that says Rook made it
  for that model. Rook replaces only an entry with that line: another entry with
  the name is left alone, and the chat is refused with the name to free. The
  pinned model, and the model shown and saved with each answer, is the owner's.
  An error text can still name the entry: one from Ollama or OpenCode, or one
  about the entry itself.
- **Removing a model.** The entry holds on to the model's files, so
  `ollama rm <model>` frees no space until the entry is removed too:
  `ollama rm rook-<model>-<8 hex digits>` (`ollama list` shows the name). Rook
  doesn't remove entries yet.
- **Local, both.** The model passes the locality check above before anything is
  made, and the entry passes the same check before it is loaded. Ollama downloads
  a model it is told to make an entry from and doesn't have, so right before each
  `/api/create` Rook looks the model up in the catalog, refuses if it is gone, and
  names it as the catalog spells it.
- **Fits.** Rook unloads every other model, loads the entry and reads `/api/ps`.
  It fits when `size_vram` is all of `size`. So what `OLLAMA_NUM_PARALLEL` or a
  quantized cache does to memory shows by itself, and Rook calculates none of it.
  A load that Ollama refuses counts as too large. One that times out, can't
  connect or answers 503 (not ready) ends the chat instead.
- **Search.** A try far above what fits could fill normal memory and stall the
  desktop, so the search climbs: first 16,384, then twice as much while it fits,
  up to the model's own maximum (`/api/show`). After the first miss it tries
  halfway between the largest that fit and the smallest that didn't (in steps of
  1,024), until they are 4,096 apart. **No size asked for is more than twice one
  that fitted, now or, for a remembered size, earlier.** So if another program has
  filled the card since, the first load can still spill into normal memory, at
  most by about what once fitted. A new search of a model that takes 131,072 is at
  most nine loads. How long a load takes was not measured.
- **Stop** ends the answer on screen at once, but doesn't interrupt a load that is
  under way. Rook looks for a Stop only between loads, so that load runs to its
  end (at most 300 seconds), and the next message waits for it.
- **No share held back.** Rook uses the largest size found. llama.cpp's
  `llama-server`, which Ollama runs the model with, by default keeps about 1 GiB
  of each card free (`--fit-target`, 1,024 MiB) and puts part of the model in
  normal memory instead, which Rook sees as not fitting. Ollama leaves that as it
  is, and for a model with a vision part raises it by the part's size. **This was
  read in their public source and not measured.**
- **What it got.** OpenCode's limit is the `context_length` that `/api/ps`
  reports, but never more than Rook asked for.
- **After a miss** nothing that didn't fit stays loaded, except a slow model
  ("Slow" below): the next try unloads it first, and a search that fails or is
  stopped unloads Rook's entry, leaving other models alone.
- **Remembered**, also after Rook closes (below). The next chat costs one load,
  or none while the model is still loaded. If the size no longer fits the card, or
  memory no longer takes it, Rook searches again, from 16,384 up to below it. A
  follow-up message whose model now gets less starts a new OpenCode, with the
  earlier messages.
- **Kept between starts** in `context.json` in Rook's data folder, private to the
  owner (`runtime/context/kept.rs`), so that the message limit and the first load
  of the next start go by it. Kept are the model's name, the size, what the loads
  took (the "measured" figures under "Memory" below) and one hash. No text of any chat is in it. The hash covers the model's
  digest and Ollama's version (both as Ollama says them), each graphics card's PCI
  numbers and total memory, the `OLLAMA_…` and GPU variables that change what
  fits (`SETTINGS` in `kept.rs`), and whether Rook started that Ollama. If any
  differs, Rook measures anew, as it does without the file, with a damaged one or
  with one of an older shape. The first load of a kept size is checked like any
  other. A slow size is not kept, and a refusal that makes Rook forget a size
  removes it from the file. **Limits:** the card's total memory is read from
  `/sys/class/drm` where the driver says it, and from `nvidia-smi` for an NVIDIA
  card; else only the PCI numbers tell cards apart. The settings of an Ollama
  that Rook didn't start can't be seen.
- **Looking for more.** A size the card or memory set is looked at again when it is more
  than an hour old and the model isn't loaded, so closing a program that used the
  card pays off without a restart. A size read from `context.json` counts as
  looked at when Rook reads it, so the first load after a start is the only one,
  however old the file is. Rook tries 4,096 tokens more. If that doesn't
  fit, it loads the known size again: two loads, and no further look for an hour.
  If it fits, Rook climbs from there. A size set by the model's maximum, or by
  Ollama, is kept. **Only the start of a server looks.** A follow-up or a yes on a
  card loads the size its server was started with, since another size would end
  the answer. The one exception is a model whose files got smaller since. Once
  Ollama has let it go, a size above 16,384 is searched for anew, as below.
- **Slow.** A model whose 16,384 tokens don't all land on the card, also on a PC
  where Ollama uses none, is kept at 16,384 with part of it in normal memory, and
  no larger size is tried. The chat says so before the answer and under it
  ([rook-chat.md](rook-chat.md)). It gets fast again by itself: the next load
  that finds it wholly on the card searches higher as above, after loading
  16,384 once more where Rook never measured it there. Until Ollama lets
  go of a loaded model (after 5 idle minutes) Rook uses it as it is, so a slow
  one stays slow until then. A server keeps the size it was started for, so a
  chat whose server has 16,384 gets more only with its next server.
- **Memory, before every load.** What doesn't fit on the card takes normal
  memory, and running out of that can stall the desktop. So right before each
  load, after unloading the other models, Rook reads `MemAvailable` in
  `/proc/meminfo` (memory the kernel can free; swap is not counted) and the size
  of the model's files from Ollama. It loads only if that size and 4 GiB more are
  free (`runtime/memory.rs`; 4 GiB was chosen, not measured), and more where a
  load was measured, as below. If either can't be read, it refuses too. The
  message says how much is needed and free and what to do; the chat stays usable,
  and the message can be sent again.
  - **What was measured counts.** A load wholly on the card shows what the model
    takes beyond its files (`size` in `/api/ps` counts the context). From then on,
    for as long as the size is remembered, a load needs the files, that part and
    4 GiB. At 16,384 the
    part is the one from the load with the fewest tokens, since a larger load's
    would ask for far more than the model takes there. A figure from more tokens
    is never shrunk, as part of it doesn't shrink with them. So **a model can be
    refused at 16,384 where it has just been loaded**: a first load goes by the
    files alone, and every later one by what a load showed, also the one that puts
    16,384 back after a larger size didn't fit. **A figure is dropped once the
    model's files are smaller than when it was measured**, as after a pull of a
    smaller version, since it may ask for more than the new files need. The search
    then starts anew at 16,384, which goes by the files alone again, as a first
    load does. Nothing larger is taken before a load there has measured the model.
    Larger files don't drop a figure: 16,384 would then go by the files alone too,
    which asks for less memory than with the figure.
  - **A larger size takes more.** For more tokens than at the last fit, Rook grows
    the part beyond the files with the tokens, rounded up. This errs high, as only
    part of it grows, so a PC with little memory may stay well below what would
    really fit. Where `size` is no more than the files, as it may be where Ollama
    can't read what `llama-server` takes, nothing above 16,384 is taken.
  - **Where memory is short for a larger size,** Rook doesn't refuse: a search
    stops at the last size that fitted, and a remembered size gives way to a
    search from 16,384. Where memory got short just before the load that ends a
    search, that load is 16,384, not the last size that fitted. 16,384 itself is
    refused where memory doesn't take it either. **So a model can get less context
    than its graphics card holds**, where little memory is free.
  - **A running server can't change size.** Where memory no longer takes its
    size for a follow-up, or a search after the model's files got smaller gives
    another size, larger or not, the chat drops that conversation, starts a new
    server with the earlier messages and sends the same message, so the owner sees
    no refusal. They do in two cases: after an approval card in the middle of an
    answer (the answer ends, and they send again), and where the message is by
    itself longer in bytes than the smaller room. Apart from these two, a follow-up is refused as any load is where not even 16,384 fits in
    memory.
  - **The owner's decision:** a model not loaded before is refused this way, also
    one that may fit wholly on the card, since Rook can't know that before it
    loads it. The rejected way was to try it as before, which can
    stall the desktop.
  - **Following from the same reason:** a reload of a model that fitted before is
    checked the same way, since another program may have filled the card since.
    A model that is still loaded needs no check.
  - **Not covered:** another program that takes memory after the check, and a
    load that OpenCode's own request causes (after Ollama let the model go), which
    Rook neither sees nor checks. A very short `OLLAMA_KEEP_ALIVE` makes such
    reloads likely, and a model with a second left of its 5 minutes can expire
    just after Rook's check. Until a model has been loaded wholly on the card
    (in this run, or in an earlier one whose size still counts), what it takes
    beyond its files is left to the 4 GiB, so always on a PC whose card never
    holds it. And where Ollama is updated or
    restarted with other settings, or the tag is pulled again with files of the
    same size or larger, while Rook stays open, several loads can still be
    checked against the old measurement, until a new measurement replaces it or
    Rook closes. That measurement may then be too low, or so high that Rook
    refuses until more memory is free or it is restarted.
- **No chat.** Nothing starts where Ollama can't load the model at all, gives it
  fewer than 16,384 tokens, or the model takes fewer. The message names the
  model, what happened and what to do.
- **The longest message** (`engines/chosen.rs`) is one byte for each token of the
  size Rook last found for the model, and 16 KiB while it has none: before the
  first search, and after a refusal made it forget. A longer one is refused.
- **The server's own room** (`engines/opencode.rs`) also holds, as another chat
  may have found more for the model since. A follow-up longer in bytes than the
  room of its conversation's server is not sent to it: the chat starts a new one,
  with the earlier messages. A server's first message repeats those, so it is held
  to the room only where the server got less than the chat's limit came from. The
  history then [shrinks to fit](rook-chat.md#what-is-saved). Only a message that
  is too long by itself is not sent, and the chat says to send it again. The next
  send goes by the new size. Nothing else is counted: OpenCode's own instructions, what the
  server already holds and the files read also take room, and Ollama cuts what
  doesn't fit without an error.

Not measured on a real Ollama: the whole of this. See "Tested".

## OpenCode

`Runtime::opencode(model, least, start)` in `runtime/opencode.rs` is the only
way the app starts OpenCode (the start for the cloud model, which nothing calls
yet, is in [rook-cloud.md](rook-cloud.md)); `start` is the engine layer's `Start`, whose folder is what
OpenCode may see. It returns a handle that holds the `Turn`, so take a new one for
each request and drop it when the request is done. `opencode_again` gives a
later handle to the same start, after the same checks. It never starts OpenCode:
if that start has ended, so have its sessions. `opencode_runs` says whether it
still runs, without the turn. `interrupt_opencode` ends what a
session does without waiting for the turn. `opencode_unless` and
`opencode_again_unless` give up waiting for the turn once their request has ended.
A request that goes on keeps the turn (`into_turn`) and uses OpenCode again with
it (`opencode_held`), without another check. What this section says about
OpenCode itself was read in the source of 2.5.1 and 2.6.6; "What was tested"
says what a real one has shown.

A private prompt must only reach a model on this PC. In this order:

1. The model is found local, as by `use_chat_model`. A cloud model, or an
   `OLLAMA_HOST` that isn't loopback, is refused before OpenCode starts. Then
   Rook's entry for it is made and loaded (see "Context").
2. If `/etc/opencode` exists, Rook refuses: OpenCode puts that config above
   every other, and has no switch to ignore it.
3. OpenCode starts with a clean environment: `PATH`, `HOME`, the user, shell,
   language and time zone, and what Rook adds. No provider key, proxy
   or OpenCode setting of the owner's gets through. A project's OpenCode config
   is switched off, since it could point the provider at another address.
4. Each start gets new, empty folders (see "Folders" below), so OpenCode doesn't
   see the owner's config, logins or sessions, nor anything planted during an
   earlier run. It still looks for skills in the owner's `~/.agents`, but a
   policy drops every skill (step 5), so none reaches the model.
5. Its config, which Rook writes there, has one provider, `rook-local`:
   Ollama's OpenAI-style API on loopback, with that one entry. Policies deny
   every other provider, web search, remote pairing and every skill, also the
   ones OpenCode brings. OpenCode's own `ollama` provider is not used, because
   it also offers Ollama's cloud models. The plugins of all its own providers are
   switched off as well (`-opencode.provider.*`): a new server can list what they
   find, such as the Ollama on port 11434, for a moment before the policies take
   it away, and the check in step 6 rightly refuses that at once.
6. Each time, before the handle is returned, Rook asks the running server for
   its version, providers and models. Anything but a known version, that one
   provider at that address and that one model stops OpenCode at once and is an
   error. Only a server Rook just started is asked again, for up to 30 seconds,
   while it gives no answer, answers 503 or lists nothing. If `opencode_again`
   gets no answer in time, that is an error too, but OpenCode runs on: it may
   just be busy, and stopping it would end every conversation in it.
7. OpenCode keeps settings for each folder, so a new server is then asked for
   the providers and models of the chat's folder, before a session or prompt
   goes there. It has to say that it answered for that folder, with that one
   provider and model. Anything else, no answer too, stops OpenCode, and the
   message names the folder by its name. This is a second line of defence
   behind the switch against a project's config (step 3).

   It is not asked again before later prompts. A server is started for one
   conversation, model and folder, and a conversation goes on only in its own
   server, with that model and while that folder is the same one. So a change of
   any of them, or a restart, starts and checks a new server. What this leaves
   out: a settings file that appears in the folder during a conversation is not
   looked at until the next start.

A request must also name `model()`, or OpenCode picks a model by itself. For
another model, context length or folder, OpenCode is started again, which ends
the conversations in the old one. `least` is the fewest tokens of context the
caller accepts; the model gets as much as fits (see "Context").

- **Sandbox.** OpenCode runs only in the sandbox of
  [rook-engines.md](rook-engines.md), read-only. It sees the session's folder,
  its launch folder (the config and `rook-launch` read-only), the system's
  programs and, if it lies outside `/usr`, its own program file. It connects to
  Ollama's port alone and listens on 4096 alone. If the sandbox can't be
  prepared, or its first program finds a gap (exit status 97), OpenCode is not
  started and the message says what to do; there is no start without it. The 30
  seconds above cover that first program. They don't cover the look through the
  folder before the start, which for a Home chat goes through the whole home
  folder. That look and the new launch folder are made without the turn, so
  others may use the GPU and an OpenCode that runs goes on. A stop ends the look.
  Then Rook takes the turn again and replaces the server.
- **One server, new for each conversation.** The owner chose one at a time, and
  (#59) a new one for each new conversation, so that what its sandbox shows is
  fresh. A new server would end an answer that another chat has at a card, so the
  chat asks for none while another chat's answer is under way (rook-chat.md, "How
  it behaves"). The runtime itself doesn't know of chats: while an answer is being
  written it holds the turn, so a new start waits. Requests are numbered in the
  order they are made, and
  one that was made earlier never replaces the server of a later one; it is told
  to send again. That goes for one that was slow to prepare and for one that only
  waited for the GPU, also if the later chat is idle by then. A follow-up goes on
  only in the server its conversation began in, and only while that one's folder
  is the same one by device and inode (rook-engines.md, "OpenCode").

- **Password.** Each start gets a new one, 256 random bits, through the
  environment: any user can read a command line, only the owner a process's
  environment. `bwrap`'s command line doesn't hold it either. It is in no file,
  and is taken out of what OpenCode printed before an error message quotes it.
  Before each request, with the connection open, Rook checks in `/proc` that the
  socket listening on the port belongs to the process it started, which is
  `bwrap`, or to one below it, and that the request belongs to that start. If
  not, it sends nothing, so nothing of an older start, an interrupt either,
  reaches a newer server.
- **Requests.** An adapter can send only the nine in `ROUTES`: start and read a
  session, prompt, interrupt, list what runs, read messages and permission
  requests, and answer one. An ID in a path may hold only letters and digits.
  This matters because OpenCode's API can do far more than its tools. These run
  commands around the denied shell tool: `/api/shell`, a session's `shell` and
  `command`, `/api/pty` and the experimental terminals, MCP servers, automations,
  `/api/vcs/init`, worktrees and a project's start commands. Others write files,
  change the config or save approvals. A prompt that names files makes the server
  read them without asking, so the adapter sends only text.
- **Folders.** Config, data, state, cache, temporary and working folder are in
  `$XDG_DATA_HOME/rook/opencode/<random name>/`, which only the owner can open.
  OpenCode would load an `opencode.jsonc`, plugins, agents, skills or an
  `AGENTS.md` from its config folder, and its database in the data folder holds
  saved approvals and logins. So nothing in these folders is used twice.
  OpenCode also makes a folder `opencode` in `$TMPDIR` or `/tmp`, through a link
  if one is planted there. Both versions use it for generated images, updates and
  as the temporary folder the model is told of, and read no config or code from
  it. Whether the program unpacks parts of itself into
  `$TMPDIR` is unknown. So each start gets a `$TMPDIR` of its own. The config
  folder is read-only, because OpenCode also loads changes while it runs; a program with
  the owner's rights can still lift that. No session is carried over to a new
  start: the chat sends its own history along instead (rook-chat.md).
- **Deleting them.** These folders hold OpenCode's own copies of the chats. Rook
  deletes a launch's folder with everything in it as soon as that OpenCode has
  ended: when Rook closes, when another chat, model or folder needs a new start, or
  when you delete the chat it was started for. What a crash
  left goes when Rook starts OpenCode the next time. **It can't be recovered.**
  Rook's own store isn't touched. The code is in `runtime/opencode/cleanup.rs`.
  - *A folder that seems in use.* A program that Rook is just starting holds
    copies of Rook's open files for a moment. So Rook asks again for up to a
    second before it leaves a folder: once per folder, and once for all that a
    start finds left over. When Rook closes it asks only once more, so that
    closing doesn't wait.
  - *Which.* Only a real folder of the owner directly in `rook/opencode/`, with a
    name of 32 hex digits and the file `rook-launch`, which holds that name. Rook
    puts that sign there at the start. Folders from before this change have none
    and stay: the owner can delete them while Rook is closed.
  - *Not in use.* Rook keeps the sign locked while its OpenCode may run, so a
    second Rook leaves the folder alone. If Rook can't tell that its OpenCode has
    ended, it keeps the lock until it exits. The folder also stays while any program has it in
    its environment, as its working folder or open, as an OpenCode that outlived
    its Rook does. **The gap:** Linux doesn't let Rook look at programs that hide
    themselves (such as `ssh-agent`) or belong to another user. They don't count.
  - *How.* From opened folders, following no link and entering no other file
    system or mount. A link in the folder goes, what it leads to stays. At most
    100,000 files and 64 nested folders in one go; the next cleanup goes on.
  - *If it fails*, Rook goes on, deletes the rest, keeps what is left and says so in its output,
    with the folder's random name and the reason, never a file's name. The next
    start of OpenCode tries again. The window says so only when you delete a chat,
    only for that chat's last start, and only while the same Rook still runs.
- **Permissions.** Every tool is denied except those the adapter lists, which
  ask: `read`, and `write` (as `edit`) in a chat that doesn't hold the home
  folder. A path outside the session's folder and the Git worktree around it asks
  as `external_directory` too, which Rook refuses without a card. In the sandbox
  OpenCode sees no `.git` above the folder, so there the folder alone counts as
  inside.
  - The other built-in tools are also removed as plugins, which takes out one
    that changes a call's input after OpenCode recorded it. OpenCode's own tools
    (`opencode.tools`, which can remove a worktree) have a name of their own, so
    the config names them too.
  - The shell tool is also denied by a policy, which nothing later can lift. Web
    search and skills are denied by a policy too.
  - The title and summary agents may use no tool.

  An approval counts once: "allow always" is switched off and saved approvals are
  ignored. Which tools are listed, and how a question gets its answer, is in
  [rook-engines.md](rook-engines.md).
- **Programs OpenCode starts by itself.** Formatters, language servers and
  snapshots are switched off. A snapshot would run `git add`, `write-tree`,
  `diff` and `pack` over the session's folder, into a Git directory in OpenCode's
  data folder. What stays, since no setting stops it, is a look at the project:
  `git rev-parse`, `git remote`, `git remote get-url origin`, `git for-each-ref`,
  `git config init.defaultBranch`, `git rev-list --max-parents=0 HEAD`,
  `git symbolic-ref` and, in a linked worktree, `git worktree list`. None writes
  in the repository. In a partial clone `rev-list` could fetch a missing commit,
  through a program that the folder's own Git config names. Rook sets
  `GIT_NO_LAZY_FETCH=1`, which forbids that. In a Mercurial repository OpenCode
  would run `hg`, whose settings there can start any program. Rook's own check
  makes OpenCode look at its working folder first, so Rook doesn't start it if
  Rook's data folder lies in such a repository. The adapter refuses a session in
  one (rook-engines.md). Only features Rook's config leaves out use `git clone`,
  `fetch`, `checkout -B` and `reset --hard` (`references` and plugins from Git),
  and only API requests Rook can't send use `git init` and add or remove
  worktrees.
- **Instructions.** OpenCode's switch for a project's config doesn't cover
  `AGENTS.md`, so the plugin that loads the project's and the owner's at the start
  is removed. After a `read`, OpenCode still looks for one near the file; see
  rook-engines.md.
- **Version.** Rook holds the pin, not the package: it accepts only the versions
  in `KNOWN_VERSIONS`, each with a recorded pass of the real token gate. That is
  2.6.6 alone now. The app manifest installs the rolling package, so after an OpenCode
  update Rook refuses to use it until someone has read that version's config,
  policy and server code, run the gate and added it. Holding the
  package back with pacman's `IgnorePkg` was rejected: it is a system setting,
  and Arch doesn't support partial upgrades.

To add an OpenCode version:

1. In OpenCode's source, compare the new version's tag with the last one in
   `KNOWN_VERSIONS`. Read what changed in the `serve` command and its
   environment variables, the login check, `/api/info`, `/api/provider` and
   `/api/model`, where config is read from and which file wins, policies,
   permissions and the shipped agents, and how a session and its title pick a
   model. For the adapter: the plugin IDs, the `read` and `write` tools with
   their fields and what they ask, what `write` reads before it asks, what a
   "reject" ends, the requests in `ROUTES` and their answers,
   what runs `git` or `hg` and how the project's folder is found, and where
   `AGENTS.md` is read.
2. If a step above no longer holds, change Rook first.
3. In your worktree, add the version to `KNOWN_VERSIONS` in
   `runtime/opencode.rs`, the only list.
4. Run `rook/verify`, and the token gate with the real program (see "The token
   gate" in [rook-engines.md](rook-engines.md)). The stand-in in `rook/verify`
   can't show how the real one behaves.
5. Only if the gate passed: write its record, put the record's place beside the
   version, update the "Version" point above, and commit.

**Why the shell tool is denied.** OpenCode gives its commands its own
environment, password included. A command the owner allows could use it to
approve OpenCode's later requests itself. The sandbox from #34 doesn't change
that, since OpenCode's commands would run in the same one, so the tool stays
denied. `opencode serve --stdio` is not enough: it
drops the password from the environment that commands inherit, but a command
runs as the same user and could still read the one the server was started with
in `/proc/<pid>/environ`. That is reasoned, not tested. Commands would also see
the changed `XDG_*` folders, so `git`, for example, would miss a config in
`~/.config/git`.

The adapter in `engines/opencode.rs` is described in
[rook-engines.md](rook-engines.md), which also says what must pass before
OpenCode may be used. The chat on top of it is in [rook-chat.md](rook-chat.md).

## omarchy-models

The owner may run models through Omarchy's own runner. `omarchy_models::detect`
runs `omarchy models status --json` (five-second limit) in one function and
reports the running models, so Rook can tell the owner. Rook never stops them.
A model counts as running while it may hold memory: its unit is `active`,
`activating`, `deactivating` or `removing`. A missing, failing or slow
`omarchy`, or an answer in another shape or with an unknown unit state, is
reported as unavailable.

## What the window sees

The `runtime_status` command returns each runtime as `running` (with its
version and whether Rook started it), `not_running`, `leaves_machine` or
`error`; the loaded Ollama models with their locality verdict, or `unknown`
with the reason when Ollama could not be asked; and what omarchy-models runs.
The [Doctor page](rook-doctor.md) reads this same status for Ollama, OpenCode
and ComfyUI; it never asks them in a second way or starts one.

## Owner step: Ollama's settings

Rook never uses sudo, pkexec or polkit, so it can't change Ollama's server
settings. The owner sets them once in the service's override
(`sudo systemctl edit ollama.service`), then restarts the service. When Rook
starts `ollama serve` itself, that child inherits Rook's environment, so put
the same variables there too:

```ini
[Service]
Environment="OLLAMA_HOST=127.0.0.1:11434"
Environment="OLLAMA_NO_CLOUD=1"
Environment="OLLAMA_MAX_LOADED_MODELS=2"
Environment="OLLAMA_FLASH_ATTENTION=1"
Environment="OLLAMA_KV_CACHE_TYPE=q8_0"
```

- `OLLAMA_NO_CLOUD=1` turns cloud models off in the daemon; Rook's check above
  still refuses them if it is missing.
- `OLLAMA_MAX_LOADED_MODELS=2` is Ollama's own limit, beside Rook's. With `1`, a
  second model never stays loaded; use that where you want only one.
- Flash attention is needed for a quantized KV cache; `q8_0` about halves the
  cache's memory against `f16`, so more context fits.
- No context length is set here: Rook sets it for each model (see "Context").
  An `OLLAMA_CONTEXT_LENGTH` set earlier may stay: an entry's own `num_ctx`
  should override it, which was not tried.

## Tested

On 2026-12-21, with Rust 1.97.1 on Arch, by `rook/verify` inside
`tests/walled`, which walls the tests off from the desktop.
Ollama and ComfyUI are stand-ins on loopback that record each request; the
children are stand-in servers (the test program itself). The tests cover:

- loopback forms accepted, empty and quoted ones included, and every other
  endpoint reported as leaving the machine. That no connection is made to it is
  not tested: the `Loopback` type enforces it;
- an ordinary loopback model accepted; `tiny:cloud`, `tiny:v1-cloud`, a name
  with a space, a `remote_host` in `/api/show`, a `remote_model` in the catalog,
  a nested remote field, a model without details and one missing from the
  catalog refused, changing nothing; an Ollama that is off, silent or answers
  nonsense named as the cause;
- other models unloaded and ComfyUI freed before a chat model, and the model
  refused while ComfyUI has a job, fails to free or keeps its memory; the chat
  model unloaded before an image job, also from a local Ollama beside a remote
  one, and the job refused if it stays loaded or for `0.0.0.0`; an image job
  waiting for the chat model's turn to end;
- a server that never replies and an answer over 32 MiB refused;
- children started once, a program already on the port left alone, a child that
  fails to start or never answers explained and cleaned up, a replaced child's
  late caller leaving the new one alone, stderr read to its end whatever it
  holds, a stop that returns only once the child's port is free, and nothing
  started while exiting;
- Ollama started when nothing answers on loopback, an Ollama already there left
  alone and not stopped on exit, the one Rook started stopped with the other
  children, a non-loopback endpoint starting nothing, a missing `ollama`
  program named as not installed, a chat waiting for a start still under way,
  and stopping Rook during that start leaving no process; only
  `start_ollama_in_background` starts it in the app, never `register`;
- children and what they started gone when Rook exits, through Tauri's exit
  event, and after a panic that poisoned the lock; a child and a short command
  gone when Rook ends without cleaning up, as in a crash; a child that ignores
  SIGTERM killed after the grace;
- in a namespace, what a child started gone after a crash, a stop and the
  child's own end, also when it left the child's group; a child that gets
  SIGTERM and ends by itself; without a namespace, what it started still
  running after a crash; a program started as it is with the switch off and
  with a `bwrap` that is missing or refuses;
- a child that was reaped elsewhere or leads no group of its own never
  signalled, and not waited for;
- the omarchy-models parser on its fixture and each unit state, other shapes
  refused, and `detect` with a stand-in that answers, fails or hangs;
- another machine's Ollama asked through a stand-in Tailscale; a machine that is
  offline, expired, another user's, tagged, unknown or without an address of
  Tailscale's never connected to, also by a link that is open; Tailscale asked
  again for each connection; nothing contacted by listing and choosing; a closed
  link leaving no port and no connection; Tailscale missing, silent, hanging,
  signed out, in userspace mode or not understood.

These were each broken on purpose to check that a test then fails: the refusal
of a signal, the recovery from a poisoned lock, the exit event, the
parent-death signal, the refusal of empty details, an unreadable catalog and an
unnamed model, the report of a failed `/api/ps`, the omarchy-models shape and
unit states, the refusal of a model missing from the catalog and of a space in a
name, the cause named when Ollama can't be asked, how `OLLAMA_HOST` is read, the
local Ollama asked beside a remote one, the refusal of `0.0.0.0`, ComfyUI's job
check, its failed `/free` and the wait for its memory, the turn, the stop of a
child that never answers, the replaced child left alone, stderr read past bad
bytes and long lines, the time limit and size cap of an answer, and each mark of
the wall.

**Not tested:** real Ollama, ComfyUI, OpenCode or omarchy-models; every test
uses a stand-in. How Ollama reads `OLLAMA_HOST` and how ComfyUI frees memory
were read from their main branches, not from an installed version; the 256 MiB
is an estimate. An address of this machine other than loopback has no test: the
wall has none. The fixture `runtime/fixtures/omarchy-models-status.json` is
**not recorded**: its shape was read from omarchy-local-ai 0.22.0's source
(`models` keyed by recipe, each with a `name` and a `unit`). Record the real
output and replace it. Also untested: whether `omarchy models status --json`
answers within five seconds, ComfyUI's venv path (CU1, #32, decides it),
the window calling `runtime_status`, and whether a real Ollama or ComfyUI finds
the graphics card inside its namespace.

**OpenCode (#35):** the tests cover, with a stand-in server, one start for
several uses, a crash and restart with a new password, another model or context
length, a refused password, an unknown version, a server that offers anything
but Rook's model, at first or later, a cloud model and a remote Ollama refused
before any start, a system-wide config, a program already on the port, no
password sent to a server Rook didn't start, files planted in an earlier
start's folders, the clean-up of those folders, also when Rook exits while
OpenCode is still being stopped, the config's rules, the environment OpenCode
gets, and its end when Rook exits. The checks behind these were each broken on
purpose to see a test fail, except refusing a cloud model or a remote Ollama and
the end at exit, which older code does.

**Since #34** the stand-in server runs in the sandbox, so these tests need
`bwrap`. Added: what the sandboxed server can and can't reach, a server per new
conversation and for another folder put at the same path, two chats that prepare
at once, a replaced server's requests, a refusal before the start and from
inside, a start that never answers, and an end at SIGTERM. A real OpenCode has run in the
sandbox only for its token gate (see rook-engines.md).

**Since #50:** the turn that ends its wait, and deleting the launch folders with
their contents. The tests of the deletion cover a crash's left-over, links inside
and in place of the folder, a wrong name, a missing or copied sign, a folder in
use, and a cleanup that ends halfway or meets a folder it can't open. The name,
the sign's text, its lock, the look for programs, the rule against links, the order
and the going on were each taken out on purpose, and a test failed. Not covered:
another mount inside the folder, folders of another user, more than 64 nested
folders, or what a real OpenCode writes.

Everything about the real one was read from the source of 2.5.1 and, for the
files Rook depends on, 2.6.6. The real token gate has since run 2.6.6 with a
stand-in model server. It showed that Rook can start and use it, that the model
is offered no tool that Rook didn't list, which then was `read` alone, and that
Rook's switch keeps a project's plugin out (see rook-engines.md). The rest of this list was not checked one by one: its
options, environment switches and API, the order of its policies and
permissions, that a tool set to "ask" waits for an answer, that it runs with a
read-only config folder, that its own process holds the port, that titles and
summaries use the same model, and that it makes no other connection. That its
first non-empty lists are already Rook's was on this list too, and was wrong until
its own provider plugins were switched off (step 5 above); a real test covers it now.

The same goes for what the adapter relies on: that the removed plugins stay out,
that denied tools aren't offered to the model, the shape of sessions, messages
and permission requests, and what OpenCode does with `git`, `AGENTS.md` and its
temporary folder.

Since 2026-12-22 the tests also cover the list of allowed requests, a later
handle to the same start, also when it answers late or a system-wide config
appeared, a data folder in a Mercurial repository, the config's plugins and
switches, and `GIT_NO_LAZY_FETCH` with the real `git` in a hostile folder. Each
of these checks was broken on purpose, and a test failed.

The judge in the review of #182 also confirmed three claims from 2.5.1's source:
those on saved approvals, remote config and plugin sources. No real OpenCode ran
for that.

**Context (#246):** the tests use a stand-in Ollama with a card of a set size,
and move a remembered size back in time instead of waiting. They cover the
order of the sizes asked for and the bound of twice one that fitted, a second
look after an hour and the loads it costs, a running conversation that a look
leaves alone, a size that stops fitting later or during the search, a load
or a `/api/create` that fails, a model that has left the catalog, an Ollama that
stops halfway, an entry Rook didn't make or that isn't local, every load being
made with the turn held, and what OpenCode and the chat are told. The checks
were broken on purpose, one at a time, and a test failed for each; so too for a
follow-up that outgrows its server, and a model named without its tag or in
other capitals. **No test** covers:

- a load that times out or can't connect (it takes the same path as the 503,
  which is tested);
- the longer time limit for a load;
- an entry that the locality check finds at another address, which can't happen
  while Ollama's own address is this machine;
- an error from the unload after a failure, which is dropped.

**The slow way (#252):** the tests stand in for `/proc/meminfo` too. They cover
the least size kept where the card has no room, fast again once it has, the
refusal where memory is short or it or the model's size can't be read, what was
measured counted at 16,384 too, a smaller size where memory is short for a larger
one, the check on each reload, and the warning told, saved and shown again. Not
measured: how slow it is, the 4 GiB, or what a real load takes beyond the
model's files, so also how high the estimate for a larger size errs.

**Not tested: a real Ollama, graphics card or `llama-server`.** If Ollama can't
read the memory report of its `llama-server`, it goes by the file's size, and may
then report a model as wholly on the card although it isn't. Rook can't tell. A
model whose own settings fix `num_gpu` may get no margin on the card, as
`llama-server` can't then move parts of it to normal memory to keep it free.
These were read in public source (the main branch, not an installed version) and
not tried: that `/api/create` adds its `num_ctx` and licence to the model's own,
that the OpenAI-style API sends no `num_ctx`, so the entry's holds, that
`/api/create` downloads a `from` it doesn't have, that Ollama's default is 4,096
tokens, and the 1 GiB `llama-server` keeps free. Also not tried: what `/api/ps`
reports with `OLLAMA_NUM_PARALLEL`, and that a model partly outside the card
shows a smaller `size_vram`. Nor: how long a search takes, a Stop during a load,
and that an entry's `num_ctx` overrides an `OLLAMA_CONTEXT_LENGTH` set earlier.
