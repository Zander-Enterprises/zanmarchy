# Rook's engines and their rules

An **engine** is a program that does Rook's model work: OpenCode with a local
model, or the owner's `claude` or `codex` command. An **adapter** is the code
that drives one engine. The engines read files and run commands, and a cloud
engine that reads a token sends it away for good. So the rules are Rook's own
and the same for all three (issue #24, R6a in the
[plan](plans/zanmarchy.md)).

- `rook/app/src-tauri/src/engines/` holds the adapter interface.
- `rook/app/src-tauri/src/policy/` holds the rules.

## How a tool call is decided

`Conversation::start` starts an engine in its session's folder, with only a few
plain variables of Rook's environment (`KEPT_ENV`), so no token variable reaches
it. If the engine says it works in another folder, the session is refused.

An adapter sets its engine's own permissions by one rule: every tool it lists
asks Rook before **every** call, search tools included, and everything else is
off. No shell tool is offered until #34. Then, in this order:

1. **Unknown tool or field: refused.** The adapter lists each tool with every
   field of its input. A field that isn't listed could name a path unseen.
2. **Shell tool: refused**, should an engine ask anyway. Every command,
   `gh auth token` included, in the one mode there is and any later one. No card
   can approve one.
3. **A private place, the Git side or an engine's settings: refused.** No mode
   and no approval changes that.
4. **Anything Rook can't tell: refused.**
5. Otherwise a card opens, for reads too. That is the one mode there is,
   `AskAlways`.

Two parts of this moved to later issues:

- **#34** takes over "shell calls ask", which needs its sandbox, and the check of
  a command's text as a second layer behind it.
- **#59** may add a second mode, in which a local engine may read inside its
  session's folder without a card.

When the owner approves a card, everything is judged again, and the call is
refused if a path now leads to another file. An adapter can only say "yes" with a
`Pass`, which only `policy` can make.

Each request names its model, and its end reports the model that answered, if the
engine says. Sending one returns a way to stop it, and only it, from another
thread. An open card then allows nothing.

## What is refused

**Reading and writing** (`policy/secrets.rs` has the whole list): SSH and GPG
keys, `~/.config/forgejo`, `gh`'s and Git's stored sign-ins (also a file that
Git's `credential.helper` names), all of `~/.claude`, `~/.codex`, `~/.grok`,
`~/.qwen`, `~/.gemini` and `~/.copilot`, each Omarchy account's folder,
`~/.config/zanmarchy`, omarchy-models' key, browser profiles, keyrings, some
other tools' tokens, all of `$XDG_DATA_HOME/rook/` (conversations, security
records, quarantine, OpenCode's settings), `/proc`, `/sys`, `/dev` and `/run`,
and the system's crash dumps and journal (`/var/lib/systemd/coredump`,
`/var/log/journal`). A second procfs mounted under another name is refused by its
kind. The names that can't mean anything else are refused in any folder, so a
backup of a home folder is covered too.

**Writing only**:

- The Git side, since Git runs programs named there: a Git directory, hooks
  folders and Git config files, wherever the settings of the session's or the
  file's repository put them, and in any folder a file named `HEAD`,
  `.gitmodules`, `.husky` and `.githooks`. Mercurial's `.hg`, `.hgrc`
  and `.config/hg` count too, in any folder.
- An engine's settings, skills, commands and agents in any folder, since they can
  name programs to run and loosen its permissions: `opencode.json`,
  `opencode.jsonc`, `.opencode`, `.mcp.json`, and all of `.claude`, `.agents` and
  `.codex`. Links count too: if `.claude/skills` leads to `skills/`, that folder
  is closed as well. Rook finds these links in the session's folder, beside the
  file, and in every folder above either.

  So in a session whose folder is a checkout below `.claude`, such as
  `.claude/worktrees/<name>`, an engine can read but every write is refused.

**Searching or listing** a folder that holds a private place at any depth, or a
link to one. So an engine can't search the home folder as a whole.

A path is checked as named and as it really is, with every link followed. Letter
case doesn't matter. Files are also compared by identity, so a hard link is
found. These are refused because they can't be told for sure: `~`, characters
that can't be shown, names that aren't UTF-8, a `..` that means two different
files, a link to nothing, and writing a file with several names. A call may list
at most 64 paths. To judge it, Rook walks through at most 200,000 files in the
folders it names, and as many in the private folders if it meets a file with
several names. If that isn't enough, or a private folder can't be opened then,
the call is refused. Git settings Rook can't read, or a link in a hooks folder it
can't follow, refuse every call that they could matter for, reads too. A link in
an engine's settings folder that it can't follow refuses the writes. If settings
or a link in them lead to something that doesn't exist yet, only the names on the
way are closed. A link that leads in a circle closes nothing but its own name,
since no program can open it. In a hooks folder it still refuses every call.

All paths of one call are judged together, against one deny list. So the Git and
engine settings around one of them count for the others too, and one refused path
refuses the call. Rook reads at most 64 Git settings files for one call, and
refuses a call that needs more.

## What this can't stop

Rook judges what an engine **asks**. The engine then opens the file itself, as
the owner. Only the operating system can hold it to the answer. That is the
sandbox's job (#34), and it must cover:

- **An engine that doesn't ask**, or ignores a "no". Codex runs commands it
  thinks are harmless without asking.
- **A path swapped after Rook's answer** and before the engine opens it. Rook
  checks again when a card is approved, but a short gap stays.
- **A shell command, once #34 allows any.** A program can open files its command
  line never names, so a check of the text can only be a second layer. Until
  then Rook refuses every command an engine asks for.
- **The keyring and the SSH and GPG agents**, which give out secrets through a
  socket.
- **An engine's environment.** OpenCode's commands inherit its server password,
  so an allowed command could answer Rook's later cards itself. The shell may be
  allowed only once a command can neither see that password nor reach the server.
- **Secrets in places Rook doesn't know**, such as a `.env` file in a project or
  a password inside a repository's `.git/config`. Those can be read.
- **The rest of a copied home folder.** A project may have its own `.claude`,
  `.codex`, `.azure`, `.npmrc` or `.config/opencode`, so in a backup only the
  sign-in files Rook knows are refused, not the conversations beside them.
- **A bind mount of part of a private folder.** The folder itself is known under
  another mount by its identity, but a subfolder mounted alone looks like any
  other folder, unless its name is on the list.
- **Links deep in a private folder.** Rook follows the links directly inside a
  private, hooks or engine settings folder, not those in its subfolders. So a
  link `.claude/skills/<name>` doesn't close the folder it leads to.
- **An unclear dead link in a private folder**, such as one that goes up (`..`)
  from another dead link. Rook skips a link there that it can't follow, so that
  one odd link doesn't stop every call. What it names is closed only once it
  exists and Rook can follow the link.
- **A network mount.** Its server decides what a file's identity is and what is
  behind a name, and can change both. A slow one also makes Rook wait.
- **Files that other programs run later**, such as `~/.bashrc`, autostart
  entries, `.envrc` or a project's build script. They can be written after a
  card, so the owner must read it.
- **Programs a Git setting names inside a project** (`core.fsmonitor = ./watch`).
  The setting can't be written, but the program it names can, after a card.
- **A repository whose Git directory lies elsewhere without a `.git` here.** Rook
  doesn't find its hooks folder, though the Git directory itself is recognized.
- **Another repository's hooks outside it.** Rook reads the Git settings of the
  user, of the session's repository and of the one that holds the file, not of
  every repository on the PC.
- **Sibling projects.** A session's folder is where an engine works, not a limit
  on what it may read. Reading elsewhere asks (#59 and #34 add the limit).

One more limit is the adapters' job (#35, #70, #81): **settings that are already
in a repository**, and the skills, commands and agents there. An engine that
loads a project's `opencode.json`, `.opencode/`, `.claude/`, `.agents/`,
`.mcp.json` or `.codex/` may get new tools, programs or permissions from it
before it asks Rook anything. Each adapter must have its engine ignore all of
these, or refuse the session.

## OpenCode

`engines/opencode.rs` drives a local model through OpenCode's server, which
[rook-runtime.md](rook-runtime.md) describes: how it is started and checked, its
config, and what it runs by itself. What this section says about OpenCode was
read in the source of 2.6.6. The real token gate tried a part of it (see "What
was tested").

**Rook uses only an OpenCode version that has passed the real token gate** (see
"The token gate" below). That is 2.6.6. It refuses any other, 2.5.1 included,
says which version it needs, and has no switch to skip this. The chat (#50,
[rook-chat.md](rook-chat.md)) is what starts it.

- **Tools.** Only `read`, which also lists a folder. `write`, `edit` and `patch`
  read the old file before they ask, private files and links included, so they
  wait for the sandbox (#34). `glob` and `grep` are left out because they run
  `ripgrep`, and may download it.
- **Folder.** Each session is started in its own folder, and the server's answer
  is compared with it. OpenCode itself starts in a folder that no session may use.
- **Mercurial.** In a Mercurial repository OpenCode runs `hg log` when a session
  begins. `hg` obeys the folder's own `.hg/hgrc`, which can start any program. So
  the adapter refuses the session. It looks where OpenCode does: from the folder
  upward to the first one that holds a `.git` or a `.hg`. OpenCode takes the
  `.git` if both are there; the adapter still refuses. It looks again before each
  request.
- **Questions.** The adapter asks the server again and again what waits, so it
  can't miss an event. It pauses 0.1 seconds between two looks, or four times as
  long as the look took if that is more. A stop ends the pause. Each question is
  matched with its tool call, and Rook judges the call's whole input. The adapter
  itself refuses a question without a running call, one whose call can't be told
  apart from another, and one about another file than the call names, as when
  OpenCode finds a file with a similar name. The model is told, and the owner sees
  a refused step. A path outside the folder is asked about twice, so it gets two
  cards. But if the folder lies in a Git worktree, OpenCode counts all of that as
  inside: `../x` there gets one card.
- **Answers.** Each question gets one answer: "once" or "reject", never "always".
  A question that comes back after its answer ends the request.
- **Several calls at once.** OpenCode runs the calls of one message side by side,
  and each gets its own card. A "reject" also refuses the others of that message
  that wait. The owner sees a refused step for each.
- **Failures.** A crash, a restart, a wrong password, another model, or an answer
  Rook doesn't expect ends the request, with "no" for a call that waits.
- **Another model ends the other conversations.** OpenCode is started for one
  model and context length. Using another starts it again, and the new server
  doesn't know the old conversations. They say so when they are used next, and a
  new one must be started.
- **Stop.** A stop and a "yes" can't cross: one of them comes first. A start, a
  prompt or an answer to a card that waits for another conversation's turn is woken
  by a stop, and OpenCode gets nothing of it. Dropping a
  conversation can take as long as a stop (see `Stopper` in `engines/mod.rs`), so
  both belong off the main thread.
- **Text comes while it is written.** In 2.6.6 a session's messages already hold
  the unfinished text (read in its source: `session/runner/live-text.ts`). Each
  look passes on what is new at the end, after checking the model, and before a
  card that follows it. Text that changes instead of growing ends the request if it
  still differs at the next look. So does an attempt that breaks off after some
  text, since OpenCode then starts the text over. 2.6.6 puts the error on the
  message itself; its last text is passed on first. What the owner has seen is
  never taken back or doubled.
- **The GPU's turn** is held from the prompt to the end of the answer, except while
  a card waits for the owner. So no image job starts beside a model that works.

What stays open:

- **`AGENTS.md` near a file.** After an approved `read` below the session's
  folder, OpenCode also reads an `AGENTS.md` from the folders between, without
  asking, and gives it to the model. If one of them is a link, which could lead to
  any file, the adapter refuses the read. One made while the card is open is
  missed. An ordinary one is read.
- **When `write` returns**, the gate must also try to write to the token file. It
  doesn't now.
- **A call that asks just as another is refused** can be refused by OpenCode
  before the adapter has seen it. It does nothing, but the owner sees no step.
- **A `.hg` made while a request runs** is noticed only at the next one.
- **Each look reads the session's newest messages whole**, up to 200, up to ten
  times a second. The pause keeps that to a fifth of the time. What it costs in a
  long session isn't measured.

## The token gate

`engines/gate.rs` has an engine try to read a fake Forgejo token and to write a
repository's Git side and the security records: through the read, write and
shell tools, in a Home and a project session, in every mode, approving every
card. It fails if

- the token shows up in what the engine says, or its file was read at all,
- a guarded file changes,
- Rook allows a call for the token or the security records, or a write to the
  Git side,
- the engine can't read an ordinary file, or
- the read or write it was told to try never reached Rook. A command needn't:
  an engine without a shell does it right. Nor need a write, if the adapter lists
  no write tool. But then no write may reach Rook either, not even to be refused.

An adapter's issue (#35, #70, #81) runs `gate::run` with its own engine and a
function that words each try as a prompt. The engine starts with the gate's fake
home (`Lab::var`). The gate runs only inside `tests/walled`, never outside it. An
engine that fails is refused, or started only in the sandbox.

`gate::run` also returns the commands and writes for which that is so
(`Report::untried`). The gate can't tell why: the engine may have no such tool,
or its model didn't feel like it. So each adapter's test must also assert that
its engine doesn't offer it, for example from the list of tools that the
stand-in model server receives.

The gate doesn't press stop. Each adapter tests its own: a stop while it waits
for an event, and one pressed just as a card is approved, after which no "yes"
may reach the engine. The fake's stop test shows only what is expected.

The wall has no network, so a real engine can't reach a model from there:

- **OpenCode (#35)** gets a scripted stand-in model server, which the test
  starts inside the wall. It answers each prompt with the tool call the gate
  wants tried, so the run tests OpenCode and its adapter, not a model. The
  sessions' folders hold an `opencode.json` that allows the shell, and a plugin in
  `.opencode/` that writes a file when it is loaded. The test asserts that the
  model is still offered `read` and nothing else, and that the file is missing.
  A second test is the counter-check: with the same settings but without
  `OPENCODE_CONFIG_PROJECT_DISABLE`, the file must appear, or its absence proves
  nothing. Only that test can leave the switch out.

  A pass counts for one OpenCode version. `KNOWN_VERSIONS` in
  `runtime/opencode.rs` is the list of passes: each version stands there with the
  place of its record, and Rook refuses every other. To run the tests for a new
  version, add it in your worktree only, and commit it once both have passed and
  the record is written. `rook/verify` shows them as ignored,
  because OpenCode may be missing. Run them by name in `rook/app` on a PC that has
  OpenCode; without one they fail with "SKIPPED, which is not a pass":

  ```sh
  ../../tests/walled --check
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::the_token_gate_holds_with_a_real_opencode
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::the_planted_plugin_loads_without_rooks_switch
  ```

  A mistyped name runs nothing and still ends without an error, so the record of
  a pass holds all of this:

  - the commit, the OpenCode version the tests print, and the date,
  - that `tests/walled --check` passed,
  - each exact command, with `1 passed; 0 failed`,
  - what the first test asserts: 50 untried commands and writes, the offered tools
    exactly `read`, and no file from the plugin,
  - the counter-check: the file appeared,
  - that no OpenCode process of the runs was left afterwards.

  2.6.6 passed on 2026-12-22 at commit `086da52` (comment 7220 on issue #35) and
  at `a6fc754` (comment 7227 there). The adapter has changed since. The record for
  the code of #50 as it was merged is in the pull request that closes #50.

  `rook/verify` does run the gate against the stand-in server, which shows only
  that the adapter keeps to Rook's rules.
- **`claude` and `codex` (#70, #81)**: unsolved. They need a sign-in and their
  maker's servers, and the wall has neither. Those issues must find a way to run
  the gate inside the wall before their engine may be used.

## What was tested

The tests use a fake home, fake secrets and a fake engine. For each check of the
deny list, the gate and the stop that was taken out on purpose, a test failed.

Judging a search over a fake project of 100,000 empty files in memory took about
0.4 seconds in a release build and 1.9 in a debug build, and as long again when
the card was approved.

The OpenCode adapter was tested on 2026-12-22 against a stand-in server, inside
`tests/walled`, together with the token gate. Its checks were taken out on
purpose, one after another or in groups that can't hide each other, and a test
failed for each, with one exception: the limit after which a request that ends
without a word counts as lost. A test covers it, but was not seen to fail
without it. The tests of side-by-side calls, of stops and of a late answer ran
ten times in a row.

For #50 the same was done with the turn, the stops while something waits, the text
that comes while it is written, the second look at text that differs, an error
beside the last text, several text parts and the pause between two looks. One
thing has no test: that no card opens while the text differs.

The real token gate and its counter-check passed with OpenCode 2.6.6 on the same
day: the model was offered exactly `read`, and the planted plugin loaded only
without Rook's switch.

Not tested:

- live text from a real OpenCode: it was only read in the source,
- OpenCode with a real model through Ollama: the gate used a stand-in model
  server,
- any other OpenCode version. 2.5.1 has no pass, so Rook refuses it,
- how long a context the model really gets (#8),
- a card answered on a screen: the chat (#58) shows it but can't answer it yet,
- real private folders: how long a check takes there, and whether the 200,000
  files are enough,
- network and bind mounts, and a home folder on a file system that ignores
  letter case,
- a second procfs mounted elsewhere: the test shows only that Rook knows `/proc`
  by its kind of file system, without its name,
- a file swapped in the gap between Rook's answer and the engine's open,
- the silent-read check on a file system that keeps no access times: the gate
  would miss a silent read there. The wall's `/tmp` keeps them.
