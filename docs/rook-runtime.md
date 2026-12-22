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
| `ollama` | Ollama, chat models | `127.0.0.1:11434`, or `OLLAMA_HOST` | the system service; Rook never starts or stops it |
| `comfyui` | ComfyUI, image models | `127.0.0.1:8188` | Rook, on demand: `~/ComfyUI/.venv/bin/python main.py --listen 127.0.0.1 --port 8188` in `~/ComfyUI` (`ROOK_COMFYUI_DIR` moves the folder) |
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
hold any other address, as a second layer.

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
request, and never two on one thread: the second would wait for ever. Hold it on
one blocking thread, never across an `.await`. When `OLLAMA_HOST` is not
loopback, `use_chat_model` answers "leaves this machine" at once, without a turn.

This binds only callers in Rook. A prompt sent to Ollama, or a job queued in
ComfyUI's own page, from outside Rook can still load a second model. So can an
Ollama on this machine at an address Rook doesn't ask: another port, or one
behind a host name in `OLLAMA_HOST`. A ComfyUI that Rook didn't start but that
answers on its port is still freed: it uses the same GPU.

## Child processes

OpenCode and ComfyUI are Rook's children (P-D10), in `runtime/children.rs`.
systemd user units were rejected: more moving parts, and they would keep models
loaded while Rook is closed.

- **On demand.** `Runtime::start(name)` starts one unless it already runs, and
  waits until it answers on its port (120 seconds for ComfyUI, 30 for
  OpenCode). If it ends first or takes too long, it is stopped and the error
  carries its last 20 stderr lines.
- **Someone else's.** If another program already answers on the port, Rook
  uses it and never stops it.
- **Stopping.** Each child runs in a session of its own, so it and what it
  starts form one process group. Stopping sends SIGTERM to that group, waits
  three seconds, then SIGKILL. Before each signal `src/group_signal.rs`, which
  Git calls use too, checks that the child is still Rook's own, not yet reaped,
  and still leads that group. If not, nothing is sent and Rook doesn't wait for
  it. The child is reaped last, so its group number can't have been reused by
  another program. No other process is ever signalled.
- **When Rook exits.** Tauri's exit event stops every child, and nothing new
  starts after that. A panic elsewhere in Rook doesn't prevent it.
- **When Rook crashes.** Each child is started with Linux's parent-death signal
  (SIGKILL, so a child can't ignore it), from one thread that lives as long as
  Rook. If Rook dies, the kernel ends the child at once. **The gap:** what the
  child itself started is not reached, and keeps running until it ends by
  itself or the owner stops it.

The OpenCode password, permissions and API calls belong to #35. This module
provides only the process.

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

## Owner step: Ollama's settings

Rook never uses sudo, pkexec or polkit, so it can't change Ollama's server
settings. The owner sets them once in the service's override
(`sudo systemctl edit ollama.service`), then restarts the service:

```ini
[Service]
Environment="OLLAMA_HOST=127.0.0.1:11434"
Environment="OLLAMA_NO_CLOUD=1"
Environment="OLLAMA_MAX_LOADED_MODELS=1"
Environment="OLLAMA_CONTEXT_LENGTH=65536"
Environment="OLLAMA_FLASH_ATTENTION=1"
Environment="OLLAMA_KV_CACHE_TYPE=q8_0"
```

- `OLLAMA_NO_CLOUD=1` turns cloud models off in the daemon; Rook's check above
  still refuses them if it is missing.
- `OLLAMA_MAX_LOADED_MODELS=1` is Ollama's own one-model limit, beside Rook's.
- `OLLAMA_CONTEXT_LENGTH` is what OL1 (#8) measures: 64k, or the largest that
  leaves the laptop usable, at least 16k.
- Flash attention is needed for a quantized KV cache; `q8_0` about halves the
  cache's memory against `f16`.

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
  holds, and nothing started while exiting;
- children and what they started gone when Rook exits, through Tauri's exit
  event, and after a panic that poisoned the lock; a child and a short command
  gone when Rook ends without cleaning up, as in a crash; a child that ignores
  SIGTERM killed after the grace;
- a child that was reaped elsewhere or leads no group of its own never
  signalled, and not waited for;
- the omarchy-models parser on its fixture and each unit state, other shapes
  refused, and `detect` with a stand-in that answers, fails or hangs.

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
OpenCode's `serve` options on its installed version, the window calling
`runtime_status`, and grandchildren after a crash.
