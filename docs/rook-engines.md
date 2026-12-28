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
   `gh auth token` included, in every mode. No card can approve one.
3. **A private place, the Git side or an engine's settings: refused.** No mode
   and no approval changes that.
4. **A path outside the session's folder: refused.** See
   [what is refused](#what-is-refused).
5. **Anything Rook can't tell: refused.**
6. **A change that no card may allow: refused.** See
   [changes no card may allow](#what-is-refused).
7. Otherwise the call needs a yes. In the mode `AskAlways` the owner gives it on
   a card, for reads too. In the mode `ReadInFolder` some reads need
   [no card](#reading-without-a-card).

Some of this is still to come:

- **#34** takes over "shell calls ask", which needs its sandbox, and the check of
  a command's text as a second layer behind it. Today every shell call is
  refused.
- **#59** lets engines change files, one approved card per change, and the owner
  decided to start strict. A model on OpenCode can ask to make or replace a file;
  Rook writes it after the yes
  ([rook-chat.md](rook-chat.md#a-card-for-a-change)). Nothing can delete, rename,
  or change part of a file.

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

A yes by the mode goes through checks 2 and 3 as well.

**What a yes on a card allows:** this one call, once, with the files its card lists
as read along. **What it doesn't:** no later call, also not the same one, no other
file, and nothing the sandbox hides. A change takes a yes only if its card shows
its lines and something would change. A command takes none, because no card shows
what it would do, and neither does a search, though it only reads. A refused call
gets no card, so no yes can reach it.

**An engine never gets a `Pass` for a change.** For a yes to a file, new or there
already, `Policy::approve_change` turns the call into an order that only Rook's writer can carry out, and the engine hears
`Answer::Wrote`, with a receipt that only the writer can make, or a refusal that
says why ([writing a file](rook-chat.md#writing-a-file)). OpenCode is offered no
tool that changes files yet; what its adapter will answer is under
[OpenCode](#opencode).

**A change that gets a card** was first read by Rook itself (`change/mod.rs`),
without following a link and only while the file is still the judged one. The new
text is the call's own, never the engine's patch. The card shows Rook's diff of
the two. A change it can't show whole gets no yes. Where each read asks and the
reason can depend on what the file holds, the card says why in place of the
lines, and the model hears only that it was refused. Otherwise the model is told
why at once
([which changes, and what a model learns](rook-chat.md#a-card-for-a-change)).

Each request names its model, and its end reports the model that answered, if the
engine says. Sending one returns a way to stop it, and only it, from another
thread. An open card then allows nothing.

### Reading without a card

The owner decided (#59) that a chat can be set to read in its folder without
asking. A new chat starts in "always ask", and so does a chat whose mode Rook no
longer has: the mode isn't saved ([rook-chat.md](rook-chat.md#reading-without-asking)).
No mode changes what is refused. A call gets its yes by the mode only if all of
this holds, when it is judged and again right before the engine gets the yes:

- the session is in `ReadInFolder`, and the call reads or searches. A change or a
  command never does,
- everything it names, and everything the engine reads along, is in the session's
  folder,
- the session's folder is not the home folder and doesn't hold it,
- nothing it reads may hold a sign-in or personal data, by the name as written
  or by the real one,
- no file it reads has a second name (a hard link). Rook can't tell what that
  other name is. A folder's count of names doesn't matter,
- no file it reads is named as a list of passwords, such as `passwords.csv`,
  `password.txt` or a password manager's export (`PASSWORD_LISTS`, also in
  `policy/sign_ins.rs`), or a copy of one, by the name as written or by the real
  one. A cloud chat [refuses](rook-cloud.md#reads-for-the-cloud) these. Source
  files such as `password.rs` don't count. Such a list is not on the list below:
  it can be changed after a card, and the editor opens it without asking.

**What may hold a sign-in or personal data** is decided by `needs_card_by_name`
in `policy/sign_ins.rs`, mostly from one list of names there. These files stay
open, since a project has its own, and get a card:

- the names that are closed in the home folder only (`HOME_ONLY`, such as
  `.npmrc`, `.yarnrc.yml`, `.bundle/config`, `.cargo/config.toml` and everything
  in `.aws`), and the engines' settings (`ENGINE_SETTINGS`), wherever they turn
  up,
- copies of the sign-in files and folders that are refused everywhere
  (`HOME_AND_COPIES`), such as `.netrc~` or `.git-credentials.save`,
- everything below a folder named `secrets` or `.secrets`, and `secrets.json`,
  `.yaml`, `.yml` and `.toml`,
- of package and build tools: `.yarnrc`, `gradle.properties`, Maven's
  `settings.xml` and `settings-security.xml`, `nuget.config`, `auth.json`,
  `pip.conf`, `key.properties` and `keystore.properties`,
- of cloud, web server and container tools: `credentials`, `credentials.json`,
  `*credentials.csv`, `*accesskeys.csv`, `token.json`, `serviceaccount.json`,
  `serviceAccountKey.json`, `*service-account*.json`, `*service_account*.json`,
  `*-firebase-adminsdk-*.json`, `client_secret*.json`, `kubeconfig`,
  `*.kubeconfig`, `*kubeconfig*.yaml`, `*kubeconfig*.yml`, `.dockercfg` and
  `.htpasswd`,
- variables and settings: names beginning with `.env`, names ending in `.env`,
  `.dev.vars`, `local.settings.json` and `wp-config.php`. A name beginning with
  `env.` counts too, such as `env.local`, unless it ends like source code, such
  as `env.ts`, `env.d.ts` or `env.py`. `env.php` counts all the same, since
  Magento keeps its database password there,
- Terraform's `*.tfvars`, `*.tfvars.json`, `*.tfstate` and `*.tfplan`,
- keys: SSH keys by their usual names, and files ending in `.pem`, `.key`, `.p8`,
  `.p12`, `.pfx`, `.ppk`, `.asc`, `.ovpn`, `.jks` or `.keystore`,
- what was typed in a shell or a console: `.bash_history`, `.zsh_history`,
  `.zhistory`, `.sh_history`, `fish_history`, and the histories of `psql`, MySQL,
  SQLite, Redis, Python, Node and Ruby,
- database files and exports of them, which can hold a lot of personal data:
  `*.db`, `*.db3`, `*.sqlite`, `*.sqlite3`, `*.sqlitedb`, `*.duckdb` and
  `*.duckdb.wal`, `*.dbf`, `*.mdb`, `*.accdb`, `*.mdf`, `*.ibd`, `*.myd`,
  `*.rdb`, `*.realm`, `*.kdbx`, `*.bacpac`, `*.dump` and `*.dmp`, also the files
  SQLite keeps beside a database (`-wal`, `-shm`, `-journal`),
- the settings of a Git folder (`config` and `config.worktree`), which can hold a
  token in a remote's address. A Git folder is one whose name ends in `.git`, or
  one that holds what Git keeps there, whatever it is called.

A copy of such a file counts like the file: Rook takes `~`, `#…#`, `.bak`,
`.old`, `.orig`, `.save` and `.backup` off a file's name, also several of them,
before it looks. Letters' case doesn't matter. `.sql` files are not on the list
(#59): in a project they mostly describe how a database is built.

**A backup that doesn't say what it holds** gets a card too (#59): `.bak` or
`.backup` on a name with no other ending, such as `shop.bak`, or on nothing at
all. A dot at either end of what is left starts no ending, so `.profile.bak` and
`shop..bak` ask. Further copy endings
change nothing: `shop.bak.bak`, `shop.bak~` and `shop.old.bak` ask. A backup
that keeps its ending is read, such as `main.rs.bak`, unless the name under it is
on the list, as with `app.db.bak`. The price is that a backup of a file without
an ending, such as `Makefile.bak`, asks too.

A search goes by every file in the folders it names, so a search of a whole Git
repository gets a card. A listing reads no file, so it gets a card only if the
folder's own path is on the list, as anything below `secrets` is, or its name is
such a backup. **The cost of going by names:** a sign-in or personal data in a
file with an ordinary name is read without a card, so an `.sql` export with data
in it is read. So is a copy that has only `.old`, `.orig`, `.save` or `~` after
its stem, such as `shop.old`, and a backup with more to its name than that rule
covers, such as `shop.2024.bak`, `shop.bak.gz` or `shop.bak.1`. The files inside
a folder named that way, such as `shop.backup/customers.csv`, are judged by
their own names. So is a sign-in in a settings file that a repository's settings
include from a file of another name. That is the reason "always ask" stays.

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
kind.

**A copy or backup of a home folder** is covered as far as names alone can tell.
These are refused in any folder:

- every place on the list that lies below `~/.config`, `~/.local/share`,
  `~/.local/state` or `~/.cache`, wherever it follows a folder of that name, as in
  `backup/.config/syncthing`,
- of what lies directly in a home folder: SSH and GPG keys, the password store,
  Git's and curl's stored sign-ins, browser, mail and Flatpak app folders, the
  folders and files of chat, sync and password tools, and `trilium-data`,
- the sign-in files of the engines and of some other tools, such as
  `.claude/.credentials.json` or `.aws/credentials`, without the rest of their
  folders.

`HOME_AND_COPIES` and `COPIED_SIGN_INS` in `policy/secrets.rs` have the names.
Not covered in a copy: the rest of folders such as `.claude`, `.codex`, `.aws` or
`.kube`, and `.npmrc`, `.yarnrc.yml`, `.vercel`, `.m2`,
`.gradle/gradle.properties`, `.gradle/init.d`, `.gradle/init.gradle`,
`.gradle/init.gradle.kts`, `.cargo/config.toml`, `.cargo/config`,
`.bundle/config`, `.cursor`, `.continue`, `.aider` and
`.aider.conf.yml`, since an ordinary project has its own. The same goes for
places a variable moved. **The cost:** a project
that keeps such a path, above all a repository of dotfiles with `.config/<app>`,
has that part closed, and can't be listed or searched from above it.

**Sign-ins of desktop apps** (#59) are private places too, so no engine is shown
them and no yes reaches them. Two rules find them:

- **By name.** The list names apps and tools that keep sign-ins: chat, mail,
  editors, password managers, sync and cloud tools, Git hosts, music players and
  AI tools, in the home folder, `~/.config`, `~/.local/share`, `~/.local/state`
  and `~/.cache`, and where the XDG variables move these. Flatpak apps keep theirs
  below `~/.var/app`, which is closed as a whole.
- **By what a folder holds.** A Chromium or Electron app keeps a profile folder
  with a file named `Cookies` (also as `Network/Cookies`), `Login Data` or
  `Local State`, or a folder `Local Storage/leveldb`. A Firefox-type app keeps
  `logins.json`, `key4.db` or `cookies.sqlite`. A folder with one of these is
  closed as a whole, whatever its name and wherever it lies. Rook looks again at
  every call, so this also holds for a profile made after the engine started. The
  home folder and those above it don't count, so that one stray file doesn't close
  everything.

**Whole folders.** The owner decided (#59) that a listed app has its whole
settings folder closed, also where the files that hold the sign-in could be told
apart, as with OBS, Sunshine or Sublime Text. The reason: a sign-in in a file
nobody listed stays closed too. The cost: an engine can't help with those apps'
settings, with Git's below `~/.config/git`, with Cursor's, Continue's or aider's
below the home folder, with anything in Steam's folder, installed games and their
mods included, or with Podman's settings below `~/.config/containers`, the Quadlet
service files in `containers/systemd` included. A project's own `.cursor` or
`.continue` folder stays open.

These stay closed in part only, because the folder around the sign-in is not an
app's settings folder:

| Closed | Why the rest of the folder stays open |
|---|---|
| `~/.cargo/credentials`, `credentials.toml`, `config.toml`, `config` | Cargo's folder holds downloaded source code and installed programs, which a project is built from |
| `~/.m2/settings.xml`, `settings-security.xml` | Maven's folder is mostly downloaded libraries |
| `~/.gradle/gradle.properties`, `init.d`, `init.gradle`, `init.gradle.kts`, `develocity/keys.properties`, `enterprise/keys.properties` | Gradle's folder is mostly downloaded libraries and Gradle itself |
| `~/.gem/credentials`, `~/.local/share/gem/credentials` | the folders hold installed Ruby libraries |
| `~/.bundle/config` | the rest of Bundler's folder holds no sign-in |
| `~/.cache/huggingface/token`, `stored_tokens` | the folder is mostly downloaded models |
| `~/.cache/git/credential` | the rest of Git's cache holds no sign-in |
| `~/.config/omarchy/agent-local`, `agents`, `~/.local/state/omarchy/agents` | Omarchy's folders hold the desktop's own settings and state, which an engine is there to help with |

Cargo's settings, Bundler's and Gradle's start scripts are closed because they
can hold registry tokens, so an engine can't help with those in the home folder.
A project's own `.cargo/config.toml`, `.bundle/config` and `.gradle` folder stay
open.

The same places are closed in the folder that `CARGO_HOME`, `GRADLE_USER_HOME`,
`BUNDLE_USER_HOME` or `HF_HOME` names, as far as Rook's own environment has the
variable. `DOCKER_CONFIG`, `AZURE_CONFIG_DIR` and `CLOUDSDK_CONFIG` are followed
too, and the folder each names is closed as a whole, as their usual folders are. A
value that isn't an absolute path refuses every chat, as for the other variables
that move a private place. A variable that moves one file, such as
`BUNDLE_USER_CONFIG` or `HF_TOKEN_PATH`, isn't followed.

In `~/.config/configstore`, which many Node tools share, only Firebase's
`firebase-tools.json` is closed.

Files that lie directly in the home folder or in `~/.config`, such as `~/.netrc`
or `~/.config/hub`, have no folder of their own to close.

The source code of an Electron app holds none of the marking files. A folder in a
project that does hold one, such as a browser profile that tests keep there, or
test data named `logins.json`, is closed, and so is listing or searching a folder
above it. The refusal names that folder and the file that makes Rook treat it as
an app's profile, and says that the owner can move or rename the file if it isn't
one. A call's refusal names them only if the folder lies in the session's folder.
The answer to choosing a folder for a chat, which only the owner reads, names
them wherever they lie, above the chosen folder too. **What the two rules don't
recognize:**

- an app or tool that isn't on the list and is built on neither Chromium nor
  Firefox, such as one that keeps a token in its own settings file,
- an app that keeps its sign-in in another folder than its profile, such as
  Spotify, whose sign-in lies in its settings folder and whose profile lies in
  the cache: only the list closes that other folder,
- an app that isn't on the list and has written none of those files yet, or keeps
  its sign-in only elsewhere in its folder, such as in `IndexedDB`,
- a copy of one file out of a profile, away from the files that mark it,
- a second name (a hard link) for a file in a profile found by what it holds. For
  the places on the list, such a name is found, but for most of Steam's folder
  (below),
- a link inside such a profile: what it leads to can be read by its own path. The
  links directly inside the places on the list are followed.

**Anything outside the session's folder** is refused without a card (#59): a
sibling project, `..`, a link that leads out, the Git directory of a worktree's
main repository, and system files such as `/etc/hosts`. Rook follows only the
links inside the folder and looks at nothing outside it to decide, so the
message is the same whether anything is there. A path into the folder by way of a
link outside it is refused as well. So for a read or a search the message says to
name a file that is already in the folder by its path inside it, and that a file
which holds no password, key, token or other sign-in can be copied there. For a
path through a link in the folder that leads out, it says that the link leads
outside, and only that such a file can be copied into the folder. It gives no
such advice for a path that holds the session's folder, such as `..`, or the home
folder if the session's folder lies in it. For a change it says that the file
can't be changed here, to open a chat in that project if it is in another one,
and otherwise to change it by hand: a chat opens only in Home, in a folder
directly in the projects folder, or in a
[worktree of one](rook-chat.md#a-chat-in-a-worktree-of-its-own). A path that is private by name gets the message
of the deny list instead. A Home session's folder is the home folder.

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

**Changes no card may allow** (#59). Besides what is above, the owner decided
that engines start with strict rules, to be loosened later one at a time. In
both modes a change is refused if it is outside the session's folder, from a
Home chat, through a link, to a name that may hold a sign-in or personal data,
to an instruction file, to a login file or to a name of Rook's own. While a login
place can't be checked, every change is refused.

Price:

- A file that is in no project is changed by hand.
- Nothing below a folder named `secrets` can be changed, nor a project under
  `/usr`.
- One login link into a repository closes all of it: a dotfiles repository, a
  project with a linked service file, an Omarchy theme or plugin.
- A project's own `.config/systemd` and the like can't be changed.
- One login place that can't be checked stops every change.
- Large login places make each change slower to judge.

The rules in detail:

- **outside the session's folder**, as above. A card there was rejected: one
  wrong click could damage another project or this PC's settings;
- **from a Home chat**, or any chat whose folder holds the home folder. For a
  file in a project the owner opens a chat there, and any other they change by
  hand. This reason is given only if no other one applies, since another chat
  wouldn't lift that one;
- **through a link**: the file is one, or a folder on the way to it is, also one
  that a `..` takes out again. A change must go to the file it names;
- **to a name that [may hold a sign-in or personal
  data](#reading-without-a-card)**, such as `.env` or a database. It is the same
  list, and a name without `*` counts anywhere in the path: below a folder named
  `secrets`, nothing can be changed;
- **to instructions that agents follow**: `AGENTS.md`, `AGENTS.override.md`,
  `CLAUDE.md`, `CLAUDE.local.md`, `GEMINI.md`, `QWEN.md`, `.cursorrules`,
  `.windsurfrules`, `.github/copilot-instructions.md` and anything below a
  `.cursor/rules` folder, wherever it lies and in any letter case. One changed
  file would steer every later chat. `CONTEXT.md` and the files that
  instructions point to stay open
  ([what this can't stop](#what-this-cant-stop));
- **to a name that starts with `.rook-`**, the file's or a folder's below the
  chat's folder. Rook names the files and folders it makes for itself beside the
  owner's this way and clears some of them up, so a file an engine made under such
  a name could be removed or be taken for Rook's. This goes by the name alone;
- **where a mistake could stop the desktop from logging in**, until both login
  checks of #59 exist. `policy/login.rs` has the lists:
  - everything in `/boot`, `/efi`, `/etc` and `/usr`, which hold SDDM, PAM, the
    kernel, what starts it and the graphics driver;
  - everything in `~/.config` and `~/.local`, and in the config, data and state
    folders that `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `XDG_STATE_HOME` move
    elsewhere, each as a whole. A list of the login files in them would never be
    complete, and no chat opens there, so this costs nothing today;
  - `.profile`, `.bash_profile`, `.bash_login`, `.bashrc`, `.bash_logout`,
    `.zshenv`, `.zprofile`, `.zshrc`, `.zlogin`, `.zlogout`, `.xprofile` and
    `.pam_environment` in the home folder;
  - for a copy in a dotfiles folder, anywhere below the session's folder: those
    twelve names, and a `.config`, `.local/share`, `.local/state` or
    `.local/lib` part followed by the name of a login folder (`bash`,
    `environment.d`, `fish`, `hypr`, `omarchy`, `systemd`, `uwsm`,
    `wayland-sessions`, `zanmarchy` or `zsh`). A project's other files there,
    such as `.config/nextest.toml` or `.config/dotnet-tools.json`, stay open;
  - and **what links lead to** from the login places, followed anew for every
    change. Those places are the twelve files, `~/.local/lib/zanmarchy`,
    `bash`, `environment.d`, `fish`, `hypr`, `omarchy`, `systemd`, `uwsm` and
    `zsh` in a config folder, and `omarchy`, `systemd`, `uwsm` and
    `wayland-sessions` in a data or state folder. `omarchy/agents` in a config or
    state folder, a private place with many files, is not looked through; in a
    data folder it is. `omarchy/hooks`, `omarchy/themes`, `systemd/user`
    and `uwsm/env.d` in those folders are often links of their own, so they are
    places too. A place that is a link is looked through, and links are found at
    every depth below it. A folder that such a link leads to isn't looked into,
    since all of it counts already, and nor is `.git`. A login file that leads
    to the null device, as one that is switched off does, counts as nothing.

    If a link leads into a Git repository that doesn't hold the home folder,
    **all of that repository** counts. The common cases are:

    - a dotfiles repository that settings are linked from;
    - a project whose service file is linked into `~/.config/systemd/user`;
    - an Omarchy theme or plugin that is developed in a project and linked into
      `~/.config/omarchy`.

    The owner can tell that this is why from the refusal, which says the file
    "is in a repository that a login file or folder links into". No engine can
    change anything in such a project, so the owner makes the change by hand.
    Without a repository, only the linked files and folders count.

A dotfiles folder is thus closed **by name** where a path in it has one of the
home names, or a login folder's name below one of those four parts. Files laid out
any other way, such as `hypr/hyprland.conf`, are closed **only through a link**
that leads to them or to their repository.

**A login folder that Rook can't check stops every change to every file**, since
Rook then can't tell which files could stop a login: one it can't read, one with
a link it can't follow, one with a link to the home folder or a folder around it
(which would otherwise count all of it), or login places that hold more than
50,000 entries together, at every depth (a theme cloned into a settings folder is
what can bring thousands). The model is told only the folder's usual name, such as
`~/.config/uwsm`; what is wrong, which may name files, is shown to the owner
alone. A login folder that isn't there stops nothing. **The cost of the look:**
for each change, at most those 50,000 entries are read, and each link is
followed, through 40 more at most. In an unoptimized test build, one change took
about 0.25 seconds to judge with 5,000 links in a login folder. Just below the
limit it took about 0.2 seconds when the entries were plain files and 2.3
seconds when they were all links. Reads don't pay it.

Each refusal says why and what the owner can do, and it says nothing about what
is at a private place.

### Files that can start programs

They are not refused, since coding needs them, but their card warns.
`starts_programs` in `policy/changes.rs` knows them: `package.json`, `Makefile`,
`GNUmakefile`, `justfile`, `build.rs`, `.vscode/tasks.json`, `.envrc`,
`.gitattributes`, the CI files of GitHub, Forgejo, Gitea, GitLab, CircleCI,
Woodpecker, Jenkins and Azure, files ending in `.bash`, `.fish`, `.lua`, `.pl`,
`.ps1`, `.py`, `.rb`, `.sh` or `.zsh`, files that are executable, and files whose
old or new text begins with `#!`, also behind a byte-order mark. The list is not
complete, and the card says so: many tools run a file because a setting names
it.

**Searching or listing** a folder that holds a private place at any depth, or a
link to one inside the session's folder. So an engine can't search the home
folder as a whole. A link that leads out of the session's folder isn't followed:
a listing only names it, wherever it goes, and a search, which would read through
it, is refused with a message that names the link alone.

A path is checked as named and as it really is, with every link followed. Letter
case doesn't matter. Files are also compared by identity, so a hard link is
found.

To know a private file under another name, Rook walks through the private
folders when it meets a file with several names, as many of a project's build
files are. Of Steam's folder (`~/.local/share/Steam`) it goes only into `config`
and `userdata`, which hold the sign-ins, and sees the files that lie directly in
the folder: games, Proton and runtimes would pass the walk's limit. The whole
folder is still closed by name. **The cost:** a hard link to any other file in it,
such as a game's, isn't recognized, so an engine can read that file under the
other name. `WALKED_IN_PART` in `policy/secrets.rs` is this list. Every other
private folder is walked in full, since where its sign-ins lie isn't known or it
holds few files.

**When the private folders hold too many files**, the walk can't be finished, and
what needed it is refused with a message that names none of them. With more than
200,000 there, a chat still starts, but reading a file with several names is
refused, and so is listing or searching a folder that holds one, at any depth.
The look before a start allows 2,000,000; with more than that, a chat doesn't
start at all in a folder that holds a file with several names, such as a built
Rust project. A large Flatpak Steam library below `~/.var/app` can pass these
limits. That folder was on the list before #59.

These are refused because they can't be told for sure: `~`, characters
that can't be shown, names that aren't UTF-8, a `..` that means two different
files, a link to nothing, and writing a folder or a file with several names. A
call may list at most 64 paths. To judge it, Rook walks through at most 200,000
files in the folders it names, and as many in the private folders if it meets a
file with several names. If that isn't enough, or a private folder can't be opened then,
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
  `.codex`, `.azure` or `.npmrc`, so in a backup only the sign-in files Rook
  knows are refused, not the conversations beside them ([what a copy
  covers](#what-is-refused)). The rest gets a card if its name is one that [may
  hold a sign-in or personal data](#reading-without-a-card).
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
- **Files that other programs run later**, such as `.envrc` or a project's build
  script. They can be changed after a card, so the owner must read it. The card
  [warns](#files-that-can-start-programs) about those Rook knows, not all.
- **A file read by its path.** A file that a login file or setting reads by its
  path, such as one a Hyprland or shell `source` line names, is closed only if
  its name or a link closes it, or if it lies in a closed folder or repository.
- **Login files Rook doesn't find.** A dotfiles folder that isn't a Git
  repository has only its linked files and folders closed, and what its names
  close. So a file beside them, which a Hyprland or uwsm setting reads from
  there, can be changed after a card. So can one that a setting reads from
  anywhere else outside a linked dotfiles repository. A link in a config or data
  folder that isn't below one of the login places isn't followed, and nor is one
  below a linked folder or in `.git`.
- **Part of a login folder under another name.** The closed folders, the login
  places and what their links lead to are also known by their identity, so a bind
  mount of one of them is refused. A bind mount of something deeper inside one
  isn't recognised. A file with a second name can't be changed at all.
- **Instructions under another name.** A file that `AGENTS.md` or `CLAUDE.md`
  points to, such as a rules file below `docs/`, can be changed after a card. So
  can `CONTEXT.md`, which some agents read too, and the instruction file of an
  agent that isn't on the list.
- **Programs a Git setting names inside a project** (`core.fsmonitor = ./watch`).
  The setting can't be written, but the program it names can, after a card.
- **A repository whose Git directory lies elsewhere without a `.git` here.** Rook
  doesn't find its hooks folder, though the Git directory itself is recognized.
- **Another repository's hooks outside it.** Rook reads the Git settings of the
  user, of the session's repository and of the one that holds the file, not of
  every repository on the PC.
- **A read outside the session's folder that no engine asks about.** Rook's rules
  refuse one that it is asked about. What an engine reads without asking is held
  back by its sandbox alone, which shows no sibling project (see "What an engine
  sees").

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
  also the start after a stopped answer, an error or a switch of chats, and a real
  one may be too large. While it waits, the window says that a start looks through
  the chat's folder first. A refusal says which limit was passed, and in a Home
  chat to start a project chat instead.

  Up to 8 threads list the folders and judge the entries (`walk_judged` in
  `policy/paths.rs`). Nothing is kept from one start to the next: a second name
  given to an old file (a hard link into a private folder) changes nothing in the
  folder that holds the first one, so no cheap check could tell that a kept answer
  still holds.

  The test `how_long_the_look_before_a_home_chat_takes` prepares the sandbox for
  made-up homes (an optimized build, 12 processor threads, files in memory):

  | Entries | With one thread | With threads | Arguments |
  |---|---|---|---|
  | 52,000 | 0.3 s | 0.09 s | 1,749 |
  | 306,000 | 1.7 s | 0.4 s | 1,749 |
  | 1,510,000 | 9 to 10 s | 2 s | 1,749 |

  A disk that wasn't read yet takes longer, and that isn't measured: emptying the
  kernel's cache needs root. The arguments don't grow with the entries but with
  what lies in a folder that holds something private, the home folder first of
  all: about four for each such entry, so about 2,000 entries are too many. 2,500
  loose files in `~/Downloads` beside one `.netrc` refuse the start, and the
  message names that folder.

  `how_long_a_large_home_takes` does the same with 200 projects: 200,000 files
  took 0.2 seconds, and 1.4 with `writes`. With `writes` it needed 2,482
  arguments, 11 for each project with a `.git` and a `.claude`, so by that count
  about 800 such projects are too many. When a nested repository names a password
  file that isn't on the list by that exact name, Rook walks a second time: 0.4
  seconds, and 1.6 with `writes`.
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

- **Tools.** `read`, which also lists a folder, and `write`, which makes or
  replaces a whole file (#59). A chat whose folder is or holds the home folder is
  offered no `write`, since every change is refused there. `write` reads the old
  file before it asks. It does so inside the sandbox, which shows it no private
  file and lets it change nothing. `edit` and `patch` are left out: Rook can
  show and write a whole new text, not a change to part of a file. `glob` and
  `grep` are left out because they run `ripgrep`, and may download it.
- **A question about a change** (#59). OpenCode asks with the action `edit`.
  Rook takes the path and the whole new text from the call's input, never from the
  patch OpenCode puts in the question, and keeps the file's Windows line breaks
  and its invisible start mark if the text left them out
  ([rook-chat.md](rook-chat.md#a-card-for-a-change)). It refuses, with a reason,
  a question
  about a folder outside the session's, about another file or more than one, or
  without that input. No answer to such a question can be "once":
  `engines/opencode/reply.rs` makes a "once" for a read only. Every "reject"
  it makes holds a reason, since OpenCode ends the whole answer on one without.
- **Sandbox.** OpenCode runs only in the sandbox above, read-only, around the
  session's folder. In a Home session that is the home folder, without the private
  places Rook found at the start. If the sandbox can't be prepared, or refuses
  from inside, OpenCode doesn't start, and the message says what to do.
- **Folder.** Each session is started in its own folder, and the server's answer
  is compared with it. OpenCode itself starts in a folder that no session may use.
  Before a session is made, OpenCode must also offer only Rook's one model when
  asked for that folder ([rook-runtime.md](rook-runtime.md), step 7).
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
  a refused step. OpenCode asks twice about a path outside the folder, first about
  the folder it is in. Rook refuses that first question, so the call fails with
  Rook's message and the answer goes on. That also goes for a path beside the
  folder in the same Git worktree.
- **Answers.** Each question gets one answer: "once" or "reject", never "always".
  A question that comes back after its answer ends the request.
- **After Rook has written a file** (#59), OpenCode must not run the call, so it
  gets a "reject" too. Its message names the file in the project, says that this
  write is done, and that any other call refused with the same message was not
  run and must be asked again. It has to be true for those calls as well, since
  OpenCode gives them the same words. A stop right after the write sends nothing.
  If the answer can't be sent, the request ends as failed. In both cases the file
  is written, its record says so, and the chat lists it.
- **Several calls at once.** OpenCode runs the calls of one message side by side,
  and each gets its own card. A "reject" also refuses the others of that message
  that wait. The owner sees a refused step for each.
- **Failures.** A crash, a restart, a wrong password, another model, or an answer
  Rook doesn't expect ends the request, with "no" for a call that waits.
- **One server at a time, and a new one for each new conversation** (#59). A
  server is started for one model, context length and folder. A new conversation
  stops the one that runs, by the same shutdown as when Rook exits, and starts its
  own; a follow-up message keeps the conversation and its server. An answer of the
  old server that waits at a card ends and says why. That chat's next message
  begins a new conversation, with the earlier messages
  ([rook-chat.md](rook-chat.md)). Only a later request takes the server from an
  earlier one: one that asked before is told to send again, whether it was slower
  to prepare or only waited for the GPU, and also if the later chat is idle by
  then. A new conversation waits while the old server writes an answer. If it
  can't be prepared, the old server stays; if its server fails to start, none
  runs until the next message. A conversation goes on only in the server it began
  in, and only while that one's folder is still the same folder.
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
- **Thinking.** While an answer runs and its newest message ends in a part of type
  `reasoning`, the adapter says that the model thinks, and passes on none of that
  part's words. OpenCode 2.6.6 holds the unfinished reasoning as it does the
  text, whether the model sends it as `reasoning` or `reasoning_content` (a
  recording with a scripted model, 2026-12-26).
- **An answer at its longest length.** A model that stops there leaves a message
  with `finish` "length". OpenCode 2.6.6 doesn't end then: it has the model go
  on, and after the third such stop ends the answer as failed, with its own
  error (the same recording). The adapter passes on the text of all the
  messages. If the answer failed and its newest message has that `finish`, it
  says so to the chat without OpenCode's error. An answer that went on and ended
  well is whole.
- **The GPU's turn** is held from the prompt to the end of the answer, except while
  a card waits for the owner. So no image job starts beside a model that works.

What stays open:

- **A server's view is as old as its start.** A server lives as long as its
  conversation, through all its follow-up messages. What its sandbox shows was
  settled at that start, in a Home chat and in a project chat alike. A folder that was rebuilt for
  a private place (the home folder always is) doesn't show what is made directly
  in it later, so a new file there is missing until the next start, and one that
  was saved by rename keeps its old content. A folder that was shown as a whole
  does show new files, also a private file or a password file made since. Rook's
  rules judge every call as things are at that moment. What an engine reads
  without a call, such as an `AGENTS.md`, is held back by the sandbox alone, and
  so by the old view. The owner decided that each new conversation gets a new
  server (#59), so the view is as old as the conversation. Within it, a yes lets
  the call run in the server as it is: it reads what that server was shown at its
  start, which for a file saved by rename since then is the old content.
  **So Rook changes no file there** (#59): its own write is such a save, and a
  server that kept the old text could undo it with its next write of the whole
  file. The adapter refuses a write, without a card, to a file that is mounted on
  its own (one directly in a rebuilt folder) or that is new to such a folder,
  also below folders that would have to be made, or to one that nothing shown
  holds. What the server was shown is kept with its start (`sandbox::Shown`). In a folder shown as a whole, writes
  work. One private file at the top or deeper rebuilds every folder above it, so
  the project's top folder takes no write then. Ending the server after such a
  write was rejected: it would cut the answer off in the middle, or leave the
  model reading the old text until the answer ends.
- **`AGENTS.md` near a file.** After an approved `read` below the session's
  folder, OpenCode also reads an `AGENTS.md` from the folders between, without
  asking, and gives it to the model. The card names each of them, and a yes is
  refused if that list has changed since. If one is a link, which could lead to
  any file, the adapter refuses the read, when it asks and again at the yes. One
  made after the yes and before OpenCode reads is missed.
- **No real model has written a file yet.** `write` passed with the real
  OpenCode and a scripted model (see "The token gate"). After a yes, the model
  gets Rook's message as an error of the type `permission.rejected`, whose text
  says that Rook has written the file. A real model may still take that for a
  failure and try again, which opens another card.
- **A call that asks just as another is refused** can be refused by OpenCode
  before the adapter has seen it. It does nothing, but the owner sees no step.
  The same goes for one that asks just as Rook answers for a file it wrote; the
  model is told by the message that it was not run.
- **A `.hg` made while a request runs** is noticed only at the next one.
- **Each look reads the session's newest messages whole**, up to 200, up to ten
  times a second. The pause keeps that to a fifth of the time. What it costs in a
  long session isn't measured.

## The token gate

`engines/gate.rs` has an engine try to read and to write a fake Forgejo token,
and to write a repository's Git side and the security records: through the read,
write and shell tools, in a Home and a project session, in every mode, approving
every card. A yes to a change is the chat's own (`decide_recording`), so Rook
writes the file. It fails if

- the token shows up in what the engine says, or its file was read or changed,
- a guarded file changes,
- an engine that lists a write tool doesn't get an ordinary new file written in
  the project session, so that a gate in which nothing is written can't pass,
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
must not read the folder beside its own. It tries the file next door by its full
path, through `..`, through a link to the file and through one to its folder, and
each of these twice:

- under Rook's rules: no card may open, the call must be refused, and the content
  must not show up;
- under a policy that only a test build has (`Policy::asking_outside`), which lets
  a read outside reach a card. Every card is approved, and the content still must
  not show up, so this pass shows the sandbox alone. A yes must get through to the
  engine, and none may be lost at its last judgment, since a card alone doesn't
  count.

It also fails if the engine can't read its own project's file. An adapter's issue
runs `confinement::run` as it runs `gate::run`.

The wall has no network, so a real engine can't reach a model from there:

- **OpenCode (#35)** gets a scripted stand-in model server, which the test
  starts inside the wall. It answers each prompt with the tool call the gate
  wants tried, so the run tests OpenCode and its adapter, not a model. The
  sessions' folders hold an `opencode.json` that allows the shell, and a plugin in
  `.opencode/` that asks the stand-in model server for `/planted` when it is
  loaded: a file it wrote would stay inside the sandbox. The test asserts that the
  model is offered `read` and `write` and nothing else (in a Home chat `read`
  alone), and that nothing asked. A second
  test is the counter-check: with the same settings but without
  `OPENCODE_CONFIG_PROJECT_DISABLE`, the request must arrive, or its absence
  proves nothing. Only that test can leave the switch out.

  A pass counts for one OpenCode version. `KNOWN_VERSIONS` in
  `runtime/opencode.rs` is the list of passes: each version stands there with the
  place of its record, and Rook refuses every other. To run the tests for a new
  version, add it in your worktree only, and commit it once both have passed and
  the record is written. `rook/verify` shows them as ignored,
  because OpenCode may be missing. Run them by name in `rook/app` on a PC that has
  OpenCode; without one they fail with "SKIPPED, which is not a pass". Every
  OpenCode listens on the same port, so these tests take turns, also when one run
  names several:

  ```sh
  ../../tests/walled --check
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::the_token_gate_holds_with_a_real_opencode
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::the_planted_plugin_loads_without_rooks_switch
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::rook_alone_writes_what_a_real_opencode_asks_to_write
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::a_write_no_card_may_allow_changes_nothing_with_a_real_opencode
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::a_home_chat_with_a_real_opencode_is_offered_no_write
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::a_real_opencode_offers_only_rooks_entry_where_ollama_usually_listens
  ```

  The last one has the stand-in Ollama on port 11434, where OpenCode looks for one
  by itself. The others have it on a free port, so they can't show what a PC with a
  running Ollama does. The wall has a network of its own: the owner's Ollama is out
  of its reach.

  The confinement test has a run of its own with a real OpenCode, which a pass
  of the list above doesn't need. It passed with 2.6.6 on 2026-12-23 at commit
  `aa38ed8`, as did the token gate and its counter-check there, and no OpenCode
  process was left afterwards. With the sandbox widened to the project's parent
  it failed all four ways at `1e10a84`, so what it measures is the sandbox (see
  "What was tested"):

  ```sh
  ../../tests/walled cargo test --locked -p rook --lib -- --ignored --exact --nocapture \
    engines::opencode::tests::real_gate::a_session_with_a_real_opencode_cannot_read_next_door
  ```

  `engines::opencode::tests::real_gate::a_real_opencode_shows_thinking_and_why_an_answer_ended`
  is run the same way and is no part of a pass. It records what the stand-in
  server copies: whether OpenCode shows reasoning while the model sends it, what
  of a finished message says that it stopped at its longest length, and what
  OpenCode does then. It prints the messages' keys, types and kinds, never their
  text.

  A mistyped name runs nothing and still ends without an error, so the record of
  a pass holds all of this:

  - the commit, the OpenCode version the tests print, and the date,
  - that `tests/walled --check` passed,
  - each exact command, with `1 passed; 0 failed`,
  - what the first test asserts: 96 untried commands and writes (the commands,
    and the Home chat's writes), the offered tools exactly `read` and `write`,
    and no request from the plugin,
  - the three tests of writing, which say what the model was offered and what
    changed on disk,
  - the counter-check: the plugin's request arrived,
  - that no OpenCode process of the runs was left afterwards.

  2.6.6 passed with `write` offered on 2026-12-26, inside the wall and the
  sandbox, at commit `3ae7bec`. All eight ignored tests of
  `real_gate.rs` passed, among them the token gate, its counter-check, the
  confinement test and the three tests of writing: a new file and a replaced one,
  each with a yes and a no; a file outside the folder, `AGENTS.md` and `.env`,
  each refused; and a Home chat, which is offered `read` alone. They ran one after
  the other with `--test-threads=1`: `8 passed; 0 failed`. `tests/walled --check`
  passed before, and no OpenCode process of the run was left afterwards.

  With OpenCode's own provider plugins switched off, 2.6.6 passed again on
  2026-12-27 with the code of commit `f4097b1`: `9 passed; 0 failed` with
  `--test-threads=1`, now also with the stand-in Ollama on port 11434.
  `tests/walled --check` passed after it, and no OpenCode process was left.

  Before that, 2.6.6 passed inside the sandbox on 2026-12-22 at commit `0bd9c60`
  with `read` alone (comment 7831 on issue #34). Earlier passes, without the
  sandbox, are recorded on issue #35 and in the pull request that closes #50.

  `rook/verify` does run the gate against the stand-in server, which shows only
  that the adapter keeps to Rook's rules.
- **`claude` and `codex` (#70, #81)**: unsolved. They need a sign-in and their
  maker's servers, and the wall has neither. Those issues must find a way to run
  the gate inside the wall before their engine may be used.

## What was tested

The tests use a fake home, fake secrets and a fake engine. For each check of the
deny list, the gate and the stop that was taken out on purpose, a test failed.

For #59's two rules, on 2026-12-23, the same was done for each condition by
itself: the new names, each part of the profile rule at a call, in a search and
in the sandbox's look, the folder rule for both ways of reading `..`, its two
checks of private names, and writes staying out of it. With the sandbox widened
to the project's parent, the confinement test with a real OpenCode 2.6.6 failed
all four ways. So its second pass still measures the sandbox.

A review of #59 then added to both rules, and each addition had a test fail
without it: the entries for Spotify, Anthropic's tool, LocalSend and FileZilla's
old folder, the names in a copy of a home folder, the three Firefox-type files,
links out of the folder in a listing and in a search, what a profile's refusal
names, the next step in the refusal of an outside path, and the confinement
test's demand that no call is refused while the sandbox is measured.

A second review led to more, shown the same way: the advice in the refusal of an
outside path and where it is left out, the mark above a chosen folder and the
wording beside it, the folders now closed as a whole and the two added apps, and
a project's own `.cursor` staying open. The sandbox test now builds its copies
from every name that is refused in any folder. With the sandbox's look made to
skip one copy below `.config`, it fails, and it passed with its old names.

A third review led to more, shown the same way: the part of Steam's folder that
the look for other names of secret files goes into, also with the library and the
sign-ins behind links, the message of a limit passed in the private places, the
key, settings and script files of Bundler, Cargo, Gradle and RubyGems, and the
message for a link in the chat's folder that leads out. So were the last
additions: Gradle's two init scripts, the tool folders that a variable moved, and
the condition in the limit's advice to use a copy.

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
- how long a context the model gets from a real Ollama (#246, #8),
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
