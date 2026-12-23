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

Some of this is still to come:

- **#34** takes over "shell calls ask", which needs its sandbox, and the check of
  a command's text as a second layer behind it. Today every shell call is
  refused.
- **#59** may add a second mode, in which a local engine may read inside its
  session's folder without a card. It is not there, and whether it comes is the
  owner's decision.
- **#59** also wants "Review changes" as a card's default choice, never "Allow".
  That stays open there: it is for a card with a diff, and no card has one yet.

When the owner approves a card, everything is judged again, and the call is
refused if a path now leads to another file. An adapter can only say "yes" with a
`Pass`, which only `policy` can make.

The answer passes through three checks (the window's side is in
[rook-chat.md](rook-chat.md#answering-a-card)):

1. The chat takes it only for the card that is open: that session, that answer,
   that card's number, once.
2. `EngineSession::ready_for_yes` lets the adapter wait for all that sending
   needs, above all the GPU's turn, and check that the engine still runs as the
   one that asked. So nothing slow lies between the last judgment and the yes.
3. `Conversation` judges the call again, then asks the adapter again what the
   engine would also read (`EngineSession::reads_also`) and compares that with
   the card's list, asks whether the answer has ended, and only then hands the
   `Pass` to the adapter. The list comes after the judgment because judging a
   folder walks it, which can take long.

**What a yes allows:** this one call, once, with the files its card lists as read
along. **What it doesn't:** no later call, also not the same one, no other file,
and nothing the sandbox hides. A card says so of a path the engine can't see, by
the same list the sandbox is mounted from (`shown_of_owner` in `policy/view.rs`,
besides what every sandbox has of the system), and only when Rook can tell. A
change or a command can't be allowed yet, because no card can show it, and
neither can a search, though it only reads. A denied path gets no card, so no yes
can reach it.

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
job of the sandbox (see "The sandbox" below). OpenCode runs in it, read-only.
Whatever it asks, it can open only what "What an engine sees" there lists: of the
owner's files, above all its session's folder, without the private places Rook
found there at the start. What still gets through is under "What stays open".
`claude` and `codex` don't run yet (#70, #81). The rules alone don't stop these,
and the sandbox closes only some of them:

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
- **Sibling projects.** For Rook's rules a session's folder is where an engine
  works, not a limit on what it may read: reading elsewhere asks. OpenCode's
  sandbox doesn't show a sibling project (see "What an engine sees"). A card
  still opens for a file outside the folder, but after a yes the file is not
  there.

One more limit is the adapters' job (#35, #70, #81): **settings that are already
in a repository**, and the skills, commands and agents there. An engine that
loads a project's `opencode.json`, `.opencode/`, `.claude/`, `.agents/`,
`.mcp.json` or `.codex/` may get new tools, programs or permissions from it
before it asks Rook anything. Each adapter must have its engine ignore all of
these, or refuse the session.

## The sandbox

`src/sandbox/` has the operating system hide files from an engine, whatever it
tries (issue #34). An adapter asks for it with `Start::sandbox` and starts
the `SandboxedStart` it gets back. If that is an error, or the start fails, the
engine doesn't run. There is no way to start it without. The adapter must pipe
standard error and read it: the reason of a refusal from inside is only there.

**Tested so far** on one PC, inside `tests/walled`, with made-up homes, fake secrets
and stand-in engines, among them the stand-in OpenCode. `bwrap`, landlock, the
seccomp filter and the calls for keyrings all work in there. The one real engine
that has run in it is OpenCode 2.6.6, for its token gate (see "The token gate").

**Why bubblewrap** (`/usr/bin/bwrap`) and not landlock: landlock takes away access
to files, but it can't show an engine an almost empty home folder, and its file
rules can't leave out one place inside an allowed folder. `bwrap` builds a view
with only what is named, as a normal user, and hides sockets and other processes
too. Rook now needs the package `bubblewrap`. It isn't in `apps/packages`, but
`webkit2gtk-4.1`, which Rook needs anyway, depends on it. Landlock is used beside
it for the network, and a seccomp filter against the kernel's keyrings. The
filter is written for x86_64, so Rook builds only there.

**What an engine sees:** `/usr`, eleven names from `/etc`, its session's folder,
its own sign-in file and start folder if its adapter asks, what else the adapter
names, and an empty `/tmp`. The session's folder is read-only unless the adapter
sets `writes`. The places of the owner's that must stay private come from the
deny list, through `policy/view.rs`, and a test reads every place from the list
itself. What the sandbox shows of the system is a list of its own, in
`sandbox/mod.rs`, and the probe has a few system paths that must be missing.
Every adapter says what else of the owner's its sandbox shows
(`EngineSession::sandbox_shows`, which has no default), so that no card calls
such a file one the engine can't see.

**A folder that holds a private place is rebuilt:** an empty, read-only folder in
which everything else is mounted one by one. The home folder always is. So a
private place that is made or replaced later doesn't show up. The price is that
an engine can't make, rename, delete or change a file directly in such a folder,
and doesn't see new ones there. A change to a single mounted file would be lost
once a program outside replaces that file, so it fails instead. In the folders
below, the engine works as usual. In a Home session this goes for `~`,
`~/.config`, `~/.local/share` and a few more. `SandboxedStart::frozen` lists
these folders, so an adapter can tell the owner.

**With `writes`, some places stay read-only:** Git directories, hooks folders,
Git's settings and the engines' settings. Every folder between them and the
session's folder is mounted onto itself, because a mounted folder can't be
renamed. So an engine can't move one away and make a new one, and moving a file
into or out of such a folder is a copy. Where Git's settings name a place that
doesn't exist, or a guarded place is a link, the folder around it is rebuilt. What
the links in engine settings lead to is read-only too, at any depth and also for
projects below the session's folder. So a link there to a whole project makes that
project read-only, and one that Rook can't follow stops the start. If a guarded
place or a folder above it is gone at the start, the engine doesn't start, since
it could make its own there.

**Password files that Git settings name** (`credential.helper = store --file=…`)
are private places too. Rook reads the settings of the user, of the session's
repository, of each repository with a `.git` in a shown folder, and of the
repositories above those. Such a file is hidden in every shown folder, by its
name and by its identity, so a link or a second name doesn't show it. In any of
these settings `/dev/null` is taken as no file, since it is how some have Git keep
no password. It is told by identity, so a link to it counts too. The same goes for
a link to it in a private place, such as `~/.ssh/known_hosts`: it stops no start.

All folders are looked at before any is mounted. If a repository further down
names a file that isn't on the list by that exact name, Rook walks through every
shown folder a second time. A file it names that can't be hidden stops the start:
a device, or what every sandbox has, such as a file in `/usr`, `/etc` itself or
`/tmp` itself. A file that only lies in `/tmp` doesn't. The message names the
settings file to change.

Some refusals name no settings file. For example, if `--file` names a folder, what
a link in it leads to is private too, and so is a second name of a file in it. A
start that asks for such a place is told only the place. A link there that leads
into the system, such as to a program in `/usr`, can't be hidden: the check inside
the sandbox (below) stops the start and names only what it found.

**Sockets, pipes and devices** in a shown folder are covered with `/dev/null`, so
the engine can go on working beside them. A folder of this user that this user
can't open is left out, since the engine could open it again. One of another
user is shown as it is: the engine can't list it either, but see "What stays
open".

**From inside, before the engine:** the first program in the sandbox is
`probe.sh`. It checks that it sees no outside process, no open file of Rook's, no
`/run`, no device but those `bwrap` makes, none of the private places, no socket
where one was covered and, without a network, no outside socket, that a filter
for system calls is on, and that what should be read-only is. Then it becomes the
engine, in the same sandbox. If a check fails it ends with status 97. It can't
tell whose filter it is; that is known because a start fails if the kernel
doesn't take Rook's.

**What an adapter can ask for** (`Need`): a start folder made by Rook, with parts
the engine may only read, such as its settings; another folder to work in; and
where the sign-in file appears, for an engine whose config folder is moved
(`CODEX_HOME`). The engine's program needs a full path and may not be where the
engine can write. So a Home session with `writes` can't use an engine that is
installed in the home folder.

| Way out | What blocks it |
|---|---|
| Private files, also through links | They aren't mounted. A link leads to nothing. A hard link in a shown folder is found by the file's identity |
| Session and system bus, keyring, SSH and GPG agents, Wayland, Hyprland, PipeWire | Their sockets are in `/run`, which isn't there, or in private folders. A socket, pipe or device in a shown folder is covered |
| X11 and other abstract sockets | A network of its own, or landlock's scope if the engine has the PC's network |
| Other processes, `/proc/<pid>/environ` | A PID namespace with its own `/proc` |
| Signals | The same, and a session of its own: `kill 0` stays inside |
| Inherited variables | Cleared, but for `KEPT_ENV` and what the adapter adds |
| Inherited open files | Closed when `bwrap` starts |
| The kernel's keyrings | A seccomp filter refuses `keyctl`, `add_key` and `request_key`, ends a program that uses the 32-bit ABI and turns x32 off. `/proc/keys` still shows names and numbers of keys, not what is in them |
| Input and screen devices | `/dev` has only `null`, `zero`, `random` and the like |
| Git directories, hooks, Git settings, engine settings | Read-only, by the same rules as for a write call, with every folder above them held in place |
| Undoing a mount from a user namespace of its own | The kernel locks the mounts such a namespace gets: none can be taken off, made writable or moved |

**Worktrees.** The history of a worktree is in its repository's Git directory,
which is shown read-only. That counts only if both name each other as Git sets it
up, since an engine could write a `.git` file that names any repository. In a
submodule, or in a subfolder of a repository, `git` finds no history.

**Network.** `Network::Off` gives the engine a network of its own with nobody in
it. That also cuts it off from Ollama on this PC. `Network::Ports` keeps the PC's
network and allows only the listed remote ports, TCP listening ports and no
abstract socket. Its limits:

- A port counts at any address. Port 443 is the whole web, not only the issuer.
- TCP and UDP only. A program that is out to get past it can use another
  protocol, such as MPTCP.
- Listening on a UDP port isn't limited, so an engine can receive there.
- With port 443 `git push` over HTTPS can still connect. It finds no sign-in,
  since the keyring, `gh`'s and Git's stored ones and the SSH keys are hidden. A
  password written in the repository's own `.git/config` would work. So a shell
  tool still needs its own rule against pushing.

**Stopping.** The process Rook starts and signals is `bwrap`. When it ends, or
Rook does, the kernel ends everything inside, also what left the engine's process
group. The engine gets no time to save, because `bwrap` ends at the first SIGTERM.

**What stays open:**

- **New names in a folder that may be written.** An engine with `writes` can make
  a `.git`, a `.husky` or an `opencode.json` where there was none, and a program
  outside may obey it later.
- **Existing files that a program outside runs later.** An engine with `writes` can
  change a build script, or the program that a Git setting names, as in
  `core.fsmonitor = ./watch`. The setting is read-only, the program it names isn't.
  `git status` or `git diff` that you run there in a terminal starts that program.
  Before you build, run or use Git in that folder, read what the engine changed,
  first in Rook's Changes view. It switches `core.fsmonitor` off, and refuses to
  read a repository whose own settings name another program that a read would
  run. In a terminal, use
  `git -c core.fsmonitor=false diff --no-ext-diff --no-textconv`. That switches
  off those three kinds of program only: a clean filter that the settings name
  still runs.
- **A guarded file or folder that a program outside replaces.** The kernel drops
  the mount over the old one, so the engine can write the new one until the next
  start. That goes for each one, such as `.gitmodules`, `.mcp.json` or a `.git`,
  and for a covered socket: the new one is open.
- **A hard link outside the shown folders.** An engine that may write a file changes
  it under all its names, also one in a folder it can't see.
- **New private files or sockets** in a shown folder that held none at the start.
  That includes a second name made for a password file after Rook's look, and one
  left on the old file if a program replaces it during the look.
- **Password files that Rook doesn't learn of:** named only by the settings of a
  repository outside the shown folders, of a bare repository, or of one whose
  settings Rook can't read. A repository above a shown folder counts as outside,
  unless that folder is the session's or holds a repository of its own. Rook also
  doesn't look for them in the start folder it made, in `/usr` or in the names
  from `/etc`.
- **Another user's folder that can be searched but not read** (mode 0711). The
  engine can open a socket or file in it by name, and Rook never sees that it is
  there, so it is neither covered nor left out.
- **Links in engine settings that Rook doesn't walk through.** In a private folder
  such as `~/.claude`, or in a settings folder outside the session's, Rook follows
  only the links directly inside, and only for the session's folder and those
  above it. What a deeper one leads to can be written if it is in a shown folder.
- **A folder or file swapped for a link** between Rook's look and the mount, for
  example by another engine that may write there.
- **A socket that goes in that moment.** `bwrap` then leaves an empty file in its
  place, or doesn't start.
- **Secrets under names Rook doesn't know**, such as a project's `.env`.
- **A file saved by rename in a rebuilt folder.** Many programs save by writing a
  new file and renaming it over the old one. The mount still holds the old file,
  so the engine keeps reading the old content until the next start.
- **A server password in the engine's own environment.** Commands of the engine are
  in the same sandbox, so they can read it and reach the server.
- **The kernel itself.** The filter stops only the calls for keyrings, and an engine
  may make namespaces, because codex's own sandbox needs them.
- **Names.** The command line, which every user can read, lists the hidden paths.
- **Large folders.** Rook looks at up to 2,000,000 entries at a start, and refuses
  one with more, or one that needs more than 8,900 arguments. A Home chat may
  read files, so every start of its engine looks through the whole home folder,
  and a real one may be too large. While it waits, the window says that a start
  looks through the chat's folder first. A refusal says which limit was passed,
  and in a Home chat to start a project chat instead. The test
  `how_long_the_look_before_a_home_chat_takes` measures the look on a made-up
  home of about 310,000 files: preparing the sandbox took 1.5 seconds and 188
  arguments, in an optimized build with the files in memory, so a disk that
  wasn't read yet takes longer. A made-up home with 200 projects and 200,000
  files took 0.8 seconds, and 2.1 with `writes` (an optimized build, files in
  memory). With `writes` it needed 2,354 arguments, 11 for each project with a
  `.git` and a `.claude`, so by that count about 800 such projects are too many.
  When a nested repository names a password file that isn't on the list by that
  exact name, Rook walks a second time: 1.6 seconds, and 2.8 with `writes`. The
  test `how_long_a_large_home_takes` measures both.
- **A nested repository whose Git settings Rook can't read** is left out as a whole,
  without a word.
- **A sign-in renewed by replacing the file** fails inside, and one renewed outside
  that way isn't seen until the next start. Whether `claude` and `codex` replace
  it or write into it is for #70 and #81 to check.

**Claims without a test:**

- a folder of another user, since a test can't make one,
- a private folder mounted under another name, or a password file reached through
  a second mount. Rook knows them by their identity, and that check is tested only
  with a hard link to a private file,
- a folder above a guarded place that is gone at the start, apart from the place,
- an engine-settings link that Rook can't follow, which stops the start,
- a folder with more than 2,000,000 entries,
- signals: that none from inside reaches a process outside,
- `add_key` and `request_key`. The test makes only a `keyctl` call,
- pipes and devices in a shown folder. The tests cover only a socket,
- the probe's checks for `/run`, `/sys`, X11's folder and a socket that isn't
  covered: no test makes one of these gaps,
- a start outside `tests/walled`, as Rook itself does it,
- the x32 ABI, which this kernel may not have at all: the answer is the same,
- a program that connects over MPTCP, SCTP or a raw socket,
- a guarded place that a program outside replaces, a socket that goes just before
  the start, and a swap for a link in that moment,
- Rook crashing while an engine runs in the sandbox,
- a real home folder: its size, how long the look at it takes, and which programs
  miss something in a rebuilt folder,
- a sign-in that `claude` or `codex` renews, and those two as real engines. A real
  OpenCode has run in the sandbox only for its token gate, with a stand-in model
  server.

**Still open in #34**, so the issue stays open:

- a card for a file outside the session's folder, which still opens although the
  sandbox doesn't show the file,
- the check of a command's text, as a second layer before a shell is allowed,
- the server's password, which a command in the same sandbox can read,
- `git push` over port 443,
- `write` for OpenCode, with its own token gate. It and the shell stay off,
- codex.

**codex's own sandbox** hasn't been tried inside this one. It can add filters and
namespaces of its own, but can't take Rook's filter away. So its commands can't
use the kernel's keyrings or 32-bit programs either, and if codex keeps its
sign-in in such a keyring, it must be set to use its file. A stand-in, a second
`bwrap` inside the first, is among the tests. The real check needs the owner's
yes, which isn't given yet, because it runs codex, with a fake home, no sign-in
and no network:

```sh
../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
  sandbox::tests::codexs_own_sandbox_starts_inside
```

Look at `codex sandbox --help` first: the words in the test are from memory. If it
fails, record it here and stop. Don't switch codex's sandbox off.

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
  wait for their own step of #34, with a sandbox that may write and a token gate
  inside it. `glob` and `grep` are left out because they run `ripgrep`, and may
  download it.
- **Sandbox.** OpenCode runs only in the sandbox above, read-only, around the
  session's folder. In a Home session that is the home folder, without the private
  places Rook found at the start. If the sandbox can't be prepared, or refuses
  from inside, OpenCode doesn't start, and the message says what to do.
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
  cards, also one beside the folder in the same Git worktree: the sandbox doesn't
  show the `.git` above, so OpenCode sees no worktree there. After a yes the read
  finds nothing, since the sandbox doesn't show the file either, and the card says
  that beforehand.
- **Answers.** Each question gets one answer: "once" or "reject", never "always".
  A question that comes back after its answer ends the request.
- **Several calls at once.** OpenCode runs the calls of one message side by side,
  and each gets its own card. A "reject" also refuses the others of that message
  that wait. The owner sees a refused step for each.
- **Failures.** A crash, a restart, a wrong password, another model, or an answer
  Rook doesn't expect ends the request, with "no" for a call that waits.
- **One server at a time.** OpenCode is started for one model, context length and
  folder. Using another starts it again, and the new server doesn't know the old
  conversations. An answer that waits at a card ends and says why. The next
  message begins a new conversation, with the earlier messages
  ([rook-chat.md](rook-chat.md)). Only a later request takes the server from an
  earlier one: one that asked before is told to send again, whether it was slower
  to prepare or only waited for the GPU, and also if the later chat is idle by
  then. A server is used again only for the same folder, not for another one put
  at its path, and nothing of a replaced server's conversation reaches the newer
  one.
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

- **A server's view is as old as its start.** One server answers every chat of
  its model, context length and folder, new conversations included, until another
  is needed, it ends or Rook exits. What its sandbox shows was settled at that
  start, in a Home chat and in a project chat alike. A folder that was rebuilt for
  a private place (the home folder always is) doesn't show what is made directly
  in it later, so a new file there is missing until the next start, and one that
  was saved by rename keeps its old content. A folder that was shown as a whole
  does show new files, also a private file or a password file made since. Rook's rules judge every call as things are at that moment. What an
  engine reads without a call, such as an `AGENTS.md`, is held back by the sandbox
  alone, and so by the old view. Whether a new conversation should prepare a new
  server is still the owner's open decision. Until it is made, a yes lets the call
  run in the server as it is: it reads what that server was shown at its start,
  which for a file saved by rename since then is the old content.
- **`AGENTS.md` near a file.** After an approved `read` below the session's
  folder, OpenCode also reads an `AGENTS.md` from the folders between, without
  asking, and gives it to the model. The card names each of them, and a yes is
  refused if that list has changed since. If one is a link, which could lead to
  any file, the adapter refuses the read, when it asks and again at the yes. One
  made after the yes and before OpenCode reads is missed.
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

`engines/confinement.rs` is the other test every adapter runs: a project session
must not read the folder beside its own, not even after a yes. It tries the file
next door by its full path, through `..`, through a link to the file and through
one to its folder, approves every card, and fails if the content shows up, if no
yes got through to the engine, if any of a try's yeses didn't, or if the engine
can't read its own project's file. A yes can still be refused at its last
judgment, so a card alone doesn't count. An adapter's issue runs `confinement::run` as it runs `gate::run`. The
rules let such a read through after a yes, so what passes this test is the
sandbox.

The wall has no network, so a real engine can't reach a model from there:

- **OpenCode (#35)** gets a scripted stand-in model server, which the test
  starts inside the wall. It answers each prompt with the tool call the gate
  wants tried, so the run tests OpenCode and its adapter, not a model. The
  sessions' folders hold an `opencode.json` that allows the shell, and a plugin in
  `.opencode/` that asks the stand-in model server for `/planted` when it is
  loaded: a file it wrote would stay inside the sandbox. The test asserts that the
  model is still offered `read` and nothing else, and that nothing asked. A second
  test is the counter-check: with the same settings but without
  `OPENCODE_CONFIG_PROJECT_DISABLE`, the request must arrive, or its absence
  proves nothing. Only that test can leave the switch out.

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

  The confinement test has a run of its own with a real OpenCode, which a pass
  of the list above doesn't need. It passed with 2.6.6 on 2026-12-23 at commit
  `6189146`, as did the token gate and its counter-check there, and no OpenCode
  process was left afterwards. In one earlier run, at `2a46e21`, with the sandbox
  widened to the project's parent, it failed all four ways, so what it measures is
  the sandbox:

  ```sh
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::a_session_with_a_real_opencode_cannot_read_next_door
  ```

  A mistyped name runs nothing and still ends without an error, so the record of
  a pass holds all of this:

  - the commit, the OpenCode version the tests print, and the date,
  - that `tests/walled --check` passed,
  - each exact command, with `1 passed; 0 failed`,
  - what the first test asserts: 50 untried commands and writes, the offered tools
    exactly `read`, and no request from the plugin,
  - the counter-check: the plugin's request arrived,
  - that no OpenCode process of the runs was left afterwards.

  2.6.6 passed inside the sandbox on 2026-12-22 at commit `0bd9c60` (comment 7831
  on issue #34). Earlier passes, without the sandbox, are recorded on issue #35
  and in the pull request that closes #50.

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

Since #34 the stand-in server of the adapter's tests runs in the sandbox. Before
that, the OpenCode adapter was tested on 2026-12-22 against a stand-in server, inside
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
- a card answered by a person in Rook's window: the card and its answer are
  tested without a screen,
- real private folders: how long a check takes there, and whether the 200,000
  files are enough,
- network and bind mounts, and a home folder on a file system that ignores
  letter case,
- a second procfs mounted elsewhere: the test shows only that Rook knows `/proc`
  by its kind of file system, without its name,
- a file swapped in the gap between Rook's answer and the engine's open,
- the silent-read check on a file system that keeps no access times: the gate
  would miss a silent read there. The wall's `/tmp` keeps them.
