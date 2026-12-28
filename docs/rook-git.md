# Rook's Git backend

Rook's Git screen runs the installed `git` program (plan decision P-D16), so the
owner's SSH setup, hooks and commit signing work as they do in a terminal. The
code is in `rook/app/src-tauri/src/git/`. Each Git issue adds its own section
here, at the end.

## Running `git` (G1)

Every call goes through `git/run.rs`. Nothing else starts `git`. Rook holds one
shared `Git` value (in Tauri's state): the one-change-at-a-time lock lives in
it, so a second `Git::find()` would not see the first one's changes. The runner
also starts the two programs the push rule asks, `ssh -G` and `forgejo-api`
(G2), with the same clean environment.

**Arguments.** `git` is started with a fixed list of arguments, never through a
shell. Options are fixed text in Rook's code (`Args::opt`). Anything from
outside goes in one of four ways:

- a value of an option is joined to it, as `--message=<text>`, so it cannot be
  read as an option of its own;
- a branch, remote, commit or stash name (`Args::name`) is refused if it starts
  with `-` (an option) or `+` (a forced refspec), or holds a `:` (a refspec
  such as `:main`, which deletes, or a transport such as `ext::`) or a NUL
  byte. A push that needs a refspec gets a builder of its own (G6);
- a remote address (`Args::url`) must be `https://`, `http://`, `ssh://`,
  `git://`, `file://`, an absolute path or `user@host:path`. Any other
  `scheme://` and every `<transport>::<address>` run a helper program and are
  refused;
- file names (`Args::path`) all go after `--`, and every call has
  `--literal-pathspecs`, so `*` or `:(top)` in a name is just part of the name.
  Only `commit`, `switch`, `merge` and `push` go without it, because hooks
  would inherit it (G4 and G6, below). `fetch` keeps it: it runs no hooks.

**Every call also gets** `--no-pager`, `-c core.fsmonitor=false`,
`-c credential.interactive=never`, `-c safe.bareRepository=explicit`,
`-c protocol.ext.allow=never -c protocol.fd.allow=never` (so a remote whose
configured address is `ext::` or `fd::` is never used),
`-c diff.submodule=short` and `-c status.submoduleSummary=false` (see
Submodules below), and `-c submodule.recurse=false` as a backstop.

**Never waiting for input.** Git runs in a session of its own, with no terminal,
stdin from `/dev/null`, `GIT_TERMINAL_PROMPT=0`, an empty `GIT_ASKPASS` (so
neither `core.askPass` nor `SSH_ASKPASS` runs), `SSH_ASKPASS_REQUIRE=never`, and
`false` as the editor. When Git wanted a sign-in or a new host key, the message
says what to run in a terminal.

**SSH.** Every call sets `GIT_SSH_COMMAND` to
`ssh -o BatchMode=yes -o StrictHostKeyChecking=yes -o ControlPath=none`. That
beats any `core.sshCommand`, so a repository's own SSH command never runs, and
ssh takes the first value of an option, so nothing in `~/.ssh/config` can turn
these off. `ControlPath=none` means Rook never reuses a shared connection: one
opened earlier could lead to another server than the push rule (below) found.
The rest of the owner's SSH setup lives in `~/.ssh/config` and still
applies. A `core.sshCommand` or `GIT_SSH_COMMAND` of the owner's own is ignored
too; put such settings in `~/.ssh/config` instead.

**Environment.** Every inherited `GIT_*` variable is removed, so `GIT_DIR`,
`GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_CONFIG_PARAMETERS` and the others cannot
point Git at another repository or add settings. So are `SSH_ASKPASS`, `DISPLAY`,
`WAYLAND_DISPLAY` and `GPG_TTY`, so nothing Git starts is given a display or a
terminal to ask on. That is no wall: a program could still find the desktop by itself.
Only a commit gets `DISPLAY` and `WAYLAND_DISPLAY` (G4, below).
`GIT_CEILING_DIRECTORIES` is the folder above the repository, so Git never
finds a repository further up. Git splits that list at `:`, so a repository
whose path holds a `:` above it is refused. `LC_ALL=C` keeps Git's messages in
English for matching.

**Settings that run programs.** Git runs programs that its config names. Rook
handles them in three ways:

- Overridden on every call: `core.fsmonitor`, `core.sshCommand`,
  `core.askPass`, `core.editor`, `sequence.editor` and `core.pager`. A
  `core.fsmonitor` set in a repository ran on a plain `git status` (tried on git
  2.56.1 and 2.56.0).
- Refused on reads: before every read, Rook asks Git (with a 10-second limit)
  whether the repository's own config, or a file it includes, sets one of
  `diff.external`, `diff.<driver>.command`, `diff.<driver>.textconv`,
  `filter.<driver>.clean`, `.smudge` or `.process`, `merge.<driver>.driver`,
  `credential.helper` (also per address), `core.gitProxy`,
  `core.alternateRefsCommand`, `gpg.program` (also per format),
  `gpg.ssh.defaultKeyCommand`,
  `remote.<name>.uploadpack`, `.receivepack` or `.vcs`, or
  `uploadpack.packObjectsHook`. If it does, the read is refused, and the
  message says how to look at the setting in a terminal. With a clean filter
  set, a plain `git status` runs it; `git diff` runs `diff.external`; and
  `git log -p` runs `textconv`.
- Trusted: the same settings in the owner's global config (`~/.gitconfig`,
  such as Git LFS's filter), and every setting during a change the owner asked
  for, such as the filters `git add` runs, hooks and commit signing. Engines may
  never write a Git directory, a hooks folder or a Git config (R6a, R6b), so
  the repository's settings are the owner's own; the check on reads is a second
  layer, because reads run without the owner asking.

- Submodules: a submodule has its own config, which the check above does not
  read. So reads never look at a submodule's files: `status`, `diff`,
  `diff-files`, `diff-index`, `diff-tree`, `log` and `show` get
  `--ignore-submodules=dirty` straight after the subcommand. The command-line
  option is needed: `-c diff.ignoreSubmodules` loses to a `.gitmodules` that
  says `ignore = none` (tried on git 2.56.0). With `dirty`, a new commit in a
  submodule still shows (` M sm`), because that needs only the submodule's
  HEAD; changed files inside a submodule do not show. A read that passes
  `--submodule`, `--ignore-submodules`, `--recurse-submodules`, `--dirty` or
  `--broken` is refused: `describe --dirty` and `--broken` look at a
  submodule's files and take no `--ignore-submodules`. These are matched by
  prefix, and Git accepts abbreviated options (`--recurse-sub`), so Rook's
  code must always write options in full. A repository's
  `diff.submodule = diff` would make `log -p` run `git diff` inside the
  submodule, with the submodule's own config; `-c diff.submodule=short`
  stops that. The other allowed reads (`blame`, `cat-file`, `check-attr`,
  `check-ignore`, `for-each-ref`, `ls-files` without
  `--recurse-submodules`, `ls-remote`, `ls-tree`, `merge-base`, `name-rev`,
  `rev-list`, `rev-parse`, `show-ref`) do not go into submodules.

Diffs also pass `--no-ext-diff --no-textconv` (G3, below): an empty
`diff.external` does not switch it off.

A global include (`include.path` or `includeIf` in `~/.gitconfig`) counts as
the owner's config, so it must never point at a file inside a working tree
that engines can write.

**One change at a time.** A call is a read or a change. A read may only use a
listed subcommand (`status`, `log`, `diff`, `show`, `ls-files`, `ls-remote`,
`rev-parse`, `for-each-ref` and a few more), or `config --get-regexp` or
`remote get-url`; anything else is refused, so a change cannot skip the lock.
Rook runs one change per repository at a time, all its working folders
included; a second one is refused with "still running", not queued. A fetch is a third
kind, `Kind::Fetch`, with a lock of its own (G6). Reads take no lock:
not Rook's, and not Git's (`GIT_OPTIONAL_LOCKS=0`). Of the reads, only `ls-remote`
may contact a server; every other read has the network switched off (G3, below).

**Progress, cancelling and a time limit.** Every Git process Rook starts,
including the version check and the config check before a read, runs with the
caller's cancel and a time limit (two minutes unless the caller sets one, 10
seconds for Rook's own checks). Each line Git writes to stderr is passed to the
caller as it comes (pass `--progress` to get the meters). Stopping sends SIGTERM
to Git and everything it started (hooks, ssh), so Git removes its lock files,
and SIGKILL two seconds later. A commit is stopped differently (G4, below). These
signals go to Git's process group only while Git
is Rook's own child, not yet reaped (`waitid` with `WNOWAIT`), and still leads
that group (`getpgid`); after the reap, or if either check fails, nothing is
sent, since the number may then be someone else's. What Git left running is
killed just before Git is reaped. If Git had to be killed and `index.lock`
appeared in the Git folder, the message names that file and says how to remove it.
In a linked worktree, whose `.git` is a file, that is the folder the file names.

**Redaction.** Error text, progress lines and refused names have the user and
password part of every address removed, and its whole query string, as in
`https://***@host/repo.git?***`. Standard output is left exactly as Git wrote
it, because callers use it as data (file content for the Trash, diffs for
patches); `Output::stdout_for_display` gives a redacted copy for showing, such
as `remote -v`.

**Which Git.** Rook needs Git 2.36 or newer: before 2.36,
`core.fsmonitor=false` names a program called `false`. A missing or older `git`
is explained in one sentence.

### Confirmations

`confirm.rs`. Force-push, discarding, deleting a branch or a stash, removing a
chat's worktree, merging into the default branch, and amending or undoing the last commit always
ask. There is no "don't ask again".

1. The first call records the repository, the action (kind and target) and the
   state the owner sees (branch, commit or file content), and returns a
   description and a token of 128 random bits. An older question for the same
   repository and action is dropped, and so is every expired one.
2. The action runs through `Git::change_confirmed`, which takes the
   repository's lock, reads the state again, checks the token, and runs the
   action, all before letting the lock go. The token must come back within five
   minutes, for the same repository, action and state. It is used up by the
   first attempt, whether that succeeds or not.

Hooks and commit signing are the owner's: no call passes an option that skips
them (`--no-verify`, `--no-gpg-sign`). Only a fetch runs without hooks, because Rook
fetches without being asked (G6).

### Tested

On 2026-12-21, with git 2.56.0 on Arch: the tests in `git/run.rs` and
`confirm.rs`, run by `rook/verify`, on temporary repositories with a fake
HOME and no system config. They cover:

- odd file and branch names (spaces, a leading `-`, line breaks, non-English
  letters, `*`) as names, and refspecs, transports and other addresses refused;
- a password prompt from a local HTTP server ending with a message, without
  running the repository's `core.askPass`;
- the SSH options and environment a stand-in `ssh` receives, with the
  repository's `core.sshCommand` never running;
- two changes not overlapping, a read not writing the index, and only listed
  subcommands as reads;
- the time limit and cancelling stopping a hook and leaving no `index.lock`; a
  config that includes a FIFO timing out instead of hanging; a killed Git's
  leftover lock reported;
- inherited `GIT_*` variables having no effect, and a path with `:` refused;
- a repository's `core.fsmonitor` never running, and a read refused when the
  repository's config, a file it includes, or its worktree config names a
  filter, an external diff, a textconv or a credential helper, while the same
  filter in the owner's global config runs;
- a submodule with its own clean filter and external diff, and a superproject
  asking for it to be looked into (`ignore = none`, `diff.submodule = diff`),
  running neither on `status`, `diff`, `diff-files`, `diff-index`, `log -p`,
  `show` or `describe`, while `status` still shows its new commit and
  `describe --dirty`, `--broken` and `--submodule=diff` are refused;
- remotes whose address is `ext::` or `fd::` never used;
- tokens removed from Git's messages, the display copy of its output,
  refused names and config keys that hold an address, while standard output, file content and diffs stay byte for
  byte;
- each way a confirmation fails, including expiry, and the confirmed change
  under one lock: refused while another change runs, with the token still
  usable after.

Each safeguard was removed in turn to check that its test then fails.

**Not tested:** a real SSH server (the unknown host key is checked only by the
options SSH receives), HTTPS with a credential helper or the keyring, commit
signing, git 2.56.1 (the laptop's) and the minimum, 2.36.

## Repositories, hosts and the push rule (G2)

Forgejo is the source of truth, and GitHub is updated from it by `promote`. So
Rook never pushes a repository that is on Forgejo to GitHub. The rule is in the
backend, where every push passes, not in a greyed-out button.

### Where the rule sits

`Git::run` and `Git::change_confirmed` refuse the subcommands listed in `SENDS`
(`push`, `send-pack`, `lfs`, `subtree`, ...). The one way through
is `Args::push_to(<remote>)` together with `Options::push_rule`, which also names
the side of the host switcher. The runner then
calls `Rule::check` (`git/rule.rs`) itself, under the repository's lock, straight
before Git starts. So a caller can't forget the rule, and a confirmation (for a
force-push) does not replace it. For a Forgejo-first repository the GitHub side
is always refused, even if its remote pushes to Forgejo: Git would then note
Forgejo's new commits as GitHub's. Such a push takes no tags or submodules along.
The check shares the push's cancel and time limit, so Stop also works while
Forgejo hangs. Status, diffs and `Watch` (G3) only make reads, and no
subcommand that sends commits is on the list of reads.

The screen must call `Rule::refresh` when it starts, or every repository without
a known Forgejo remote shows as "unknown" until something asks Forgejo.

Pull requests do not go through `git`, so the code that opens or merges one
(G11, below) calls `Rule::check` with `Write::PullRequest` first.

### Which repositories are listed

`repos::list`: the folders directly under `~/Documents/Projects` that are Git
repositories, and the chats' [worktrees](rook-chat.md#a-chat-in-a-worktree-of-its-own)
of them, shown as `<project> / <name>`. Links that lead outside it are skipped.
`~/dotfiles` is never listed, nor a link to it or a linked worktree of it, also none
whose shared Git directory is in it: the desktop is linked to it, and switching a
branch there could break login.

### Where a remote leads

`hosts::remotes` finds, for each remote, the real host of the fetch address, of
**every** push address (Git pushes to all of them), and of the LFS upload
addresses.

- `git remote get-url --all` gives the addresses after `insteadOf` and
  `pushInsteadOf`.
- For SSH, `ssh -G` prints the real host after the owner's `~/.ssh/config`,
  without connecting. It gets the same user, port, command and folder as Git
  gives `ssh`, because a `Match` block can choose another host by any of them.
  With a jump host (`ProxyJump`), Rook goes by the final host and allows the
  push: `ssh -G` prints a `proxyjump` line, not the `proxycommand` line that Rook
  refuses (tried on OpenSSH 10.6).
- For LFS, all of `lfs.pushurl`, `lfs.url`, `remote.<name>.lfspushurl` and
  `remote.<name>.lfsurl` count, whichever Git LFS would prefer. They come from
  Git's config, or else from `.lfsconfig` in the working tree, the index and
  HEAD, since Git LFS falls back from one to the next. Reads never fetch (G3), so
  if a partial clone lacks the file's content, pushes are refused until a
  checkout has brought it.
- Without an LFS address in Git's config, the remote's `pushurl`, or else its
  `url`, counts once more, rewritten as Git LFS does it: by `pushInsteadOf`, which
  Git does not apply to a `pushurl`, or else by `insteadOf`. When two rules have
  the same prefix, both count: Git takes the first, Git LFS reportedly the last.
  This holds even if the repository has no large files yet.

The snapshot is one check for settings that run programs, then all the reads. So
each of its reads is one `git` process, not two as in G3.

A setting `remotes.<name>` makes a group, and Git prefers a group to a remote of
the same name: with `remotes.origin = github`, `git push origin` goes to
`github` (tried on git 2.56.1). A push to such a name is refused. Git puts the
group's name in lower case, but not the name being pushed, so a group can only
take over a remote whose name is all lower case (tried on git 2.56.1). Rook
ignores case, which covers every such remote.

An address that Rook can't follow, or that two programs could read differently,
is **unidentified**, and nothing is pushed there. That covers an unusable
address such as `DISABLED`; a `%`, `?`, `#`, `\` or second `@` before the path
(Git decodes `ssh://a%2Fb@c/` before it looks for the host); `[...]` hosts;
`git://` and unknown schemes; an SSH `ProxyCommand`; a remote with a `vcs`; an
LFS transfer program of its own; a `.lfsconfig` that includes another file (Git
LFS follows it); and a web address when `http.<url>.followRedirects` is set. The
refusal names the address, its setting and the reason. Every push also gets
`-c http.followRedirects=false`, because by default Git follows a redirect and
pushes to wherever it led.

### Forgejo's address

Rook learns it from the addresses in `forgejo-api GET repos/search`, and keeps
it. It never opens `forgejo-api`'s settings. A list that is cut short or broken
counts as no answer. A GitHub host is never accepted as Forgejo's.

### The four kinds

| Kind | When | Push to Forgejo | Push to GitHub |
|---|---|---|---|
| Forgejo-first | a remote leads to Forgejo's remembered address, or Forgejo has a repository with the name of the folder or of a remote | yes | never |
| GitHub only | a remote leads to GitHub, every remote is identified, and Forgejo answered that it has none of that name | no | only through the GitHub remote, after the owner confirmed once |
| On neither Forgejo nor GitHub | none of the above: only on this PC, or on a third host | no | no |
| Unknown | Forgejo was never reached or did not answer, or a remote is unidentified | no | no |

For a chat's worktree, "the name of the folder" is its project's: its own is only the
task's, and by that a project of Forgejo's could pass for one that is only on GitHub.

Forgejo-first wins over the others, so the unusable push address of `github`
does not make a correct clone "unknown", and it holds while Forgejo is offline.
For any other repository, and while Rook does not know Forgejo's address,
`Rule::check` asks Forgejo again at each push, and then reads the remotes again:
an old answer never lets one through. If Forgejo does not answer, the push is
refused.

The "GitHub only" confirmation belongs to the folder and its GitHub addresses.
It lapses when either changes, or when the repository turns up on Forgejo.

The GitHub remote is the one called `github`, or else `origin`, if it leads to
GitHub; never `upstream`.

### The default branch

`repos::default_branch` asks the remote, and falls back to what the clone
recorded. If neither knows, `main` and `master` both count as protected.

### Converting a clone

This is for a Forgejo-first clone whose `origin` fetches from GitHub. (If
`origin` fetches from Forgejo and only a push would reach GitHub, converting does
not help: the refusal names the push address, rewrite or LFS address to remove.)
Make `origin` Forgejo and keep GitHub as a remote that can only be fetched from.
In a terminal, in that repository:

```sh
git remote rename origin github
git remote set-url --push github DISABLED
git remote add origin <the repository's address on Forgejo>
git fetch origin
git branch --set-upstream-to=origin/<branch> <branch>
```

If there is a `github` remote already, the rename fails. Then:

```sh
git remote set-url origin <the repository's address on Forgejo>
git remote set-url --push github DISABLED
git fetch --prune origin
```

### What is remembered

`$XDG_DATA_HOME/rook/git.json` (mode 0600): the last host and repository,
Forgejo's host names, the confirmed GitHub-only repositories, and for each remote when
it was last fetched and from which address (without a password). A damaged file
is a fresh start: pushes are refused until Forgejo answers again. A change that
could not be saved still counts while Rook runs, and is saved with the next one;
only a "GitHub only" confirmation that could not be saved does not count.

What the newest read from GitHub found (nothing yet, ready, or a `Trouble`) is
kept in memory for the [Doctor page](rook-doctor.md). The push rule does not use
it.

### Limits

- The rule covers this screen. It does not reach a terminal or a hook of the
  owner's that pushes. Nor does it reach an engine's shell: Rook refuses every
  command an engine asks for until #34 (`rook-engines.md`), which must then keep
  engines from pushing to GitHub.
- A change to some of Git's or to SSH's settings in the moment between the check and
  Git's own reading of them is not seen; "Pushing" (G6) lists which.
- What a server does with a push is not seen: a Forgejo mirror to GitHub, or an
  LFS server that sends uploads elsewhere.
- If `core.worktree` points to another folder, Git LFS might read another
  `.lfsconfig` than Rook does. This has not been tried.
- A repository on Forgejo that the token can't see looks like one Forgejo does
  not have. The owner's confirmation is the guard there.
- A match by name alone is only a name, either the folder's or that of the
  repository in a remote's address. An unrelated repository on GitHub that shares
  one of them with a repository on Forgejo counts as Forgejo's, and Rook will not
  push it to GitHub until what matches is renamed: the folder, or the repository
  on GitHub and then the address in its remote. Rook can't tell them apart, and
  refusing is the safe mistake.
- Only the host is compared, not the port or the service, so another SSH service
  on Forgejo's machine counts as Forgejo. Comparing ports could refuse valid SSH
  aliases, which may reach Forgejo by another port.
- The same Forgejo under another name (a short host name, an IP address) is not
  recognised, so pushes to it are refused.

### Tested

On 2026-12-22, on one PC, with git 2.56.1: the tests in `git/hosts/tests.rs`,
`git/forgejo.rs`, `git/remember.rs`, `git/repos.rs`, `git/rule/tests.rs` and
`git/run.rs`, run by `rook/verify` on temporary repositories with made-up hosts
and stand-ins for `ssh` and `forgejo-api`. The three tests that depend on time
(the time a push has left, Stop while Forgejo hangs, and an older answer that
arrives late) ran ten more times without a failure. What is marked "tried" above
was tried with plain `git`.

These safeguards were removed or put back to an earlier form, to check that
their test then fails:

- in the runner: the rule itself, for the subcommands listed in `SENDS`, and
  `imap-send` being one of them; the time a push has left after its check, and
  not starting with none left; refusing redirects; `ControlPath=none`; reads
  being only the listed ones, and never fetching;
- in finding where a remote leads: groups, in any case; includes in
  `.lfsconfig`; LFS uploads after Git LFS's own rewriting, with every rule for
  the same prefix, an empty `pushurl`, and no rule that matches only an unused
  `url`; a `.lfsconfig` in HEAD that Git can't read being an error; an LFS
  transfer program set for one address; the folder `ssh -G` runs in;
- in the rule: refusing a group; asking Forgejo while its address is unknown;
  the push's limit and Stop reaching that question; reading the remotes again
  after the answer; going by the check's own answer; "on neither host"; which
  remote is the GitHub one; and the advice in the refusals: what to remove, also
  when an LFS address or a rewrite leads to a third host, when to convert the
  clone, and what to rename after a match by name;
- in what is remembered: saving a change that could not be saved before, and
  dropping a confirmation that could not be saved.

Not starting a push with no time left is tested only on the function that
decides it. The other tests here have only been seen to pass.

**Not tested:** the rule running against a real Forgejo, GitHub or SSH config (a
reviewer only compared Forgejo's real answers and a real SSH config with what the
code expects); a push through a jump host; Git older than 2.56; Git LFS itself.
That it follows includes in `.lfsconfig`, rewrites a `pushurl` by
`pushInsteadOf`, and reads its settings in that order comes from summaries of its
source (`git/config.go`, `lfsapi/endpoint_finder.go`, main branch, 2026-12-21),
not from running it.

## Reading changes and diffs (G3)

`git/status.rs`, `git/diff.rs`, `git/overwrite.rs` and `git/watch.rs`, on top
of `git/read.rs` (names, and what all reads share) and `git/patch.rs` (hunks
and lines). They only read. A `Reader` is made for one repository and, if wanted, a `Cancel`;
its calls wait for Git, so call them from a worker thread, never from the one
that draws the window.

**What a read may not do.** All calls are reads of the runner above, so they
take no lock and do not write the index. In addition:

- Diffs use `diff-files` and `diff-index --cached`, not `diff`. These two never
  refresh the index and ignore settings such as `diff.noprefix`. Nor do they run
  an external diff or a textconv, as `diff` does when a `.gitattributes` chooses
  a program that the owner's global config names (tried on git 2.56.1).
  `--no-ext-diff` and `--no-textconv` are passed as a second safeguard.
- Every read except `ls-remote` gets `GIT_NO_LAZY_FETCH=1` and
  `GIT_ALLOW_PROTOCOL=none`. In a partial clone, a read would otherwise fetch
  the content it misses. Rook's read fails instead. The first variable needs
  Git 2.44; the second covers older ones.
- A filter in the owner's global config (Git LFS's, for one) still runs when Git
  has to compare a file it covers, as described above. Git LFS may then store
  a copy of the file under `.git/lfs`. Without the filter, an unchanged file
  would show as changed.

**Status** (`Reader::status`) comes from `status --porcelain=v2 -z`, with every
option given that a setting could change. Each file has a kind for its staged
and for its unstaged side; a conflicted file has neither, but says what each
side of the merge did. A file that Git stops tracking but that is still on the
disk (`git rm --cached`) is one entry, staged as deleted and unstaged as
untracked. A submodule kept in the same way is two entries, because Git names
them differently: `sub`, staged as deleted, and `sub/`, untracked (tried on git
2.56.1). The status also holds the branch (none when detached), the
commit (none before the first), the upstream with the commits ahead and behind
as of the last fetch, and a half-finished merge, rebase, patch series,
cherry-pick, revert or bisect. An answer in a form Rook does not know is an
error, never a shorter list.

**Names and lines are bytes.** A `Name` need not be UTF-8. The screen gets
`shown`, with control characters and those that reorder text written as escapes
(`\n`, `\u{202e}`), and `id`, the bytes in hex, because two names can look the
same. Lines are kept as bytes for making patches; the screen gets them as text
made safe in the same way, with a mark for a Windows line ending and for a
missing last line break. They are still untrusted: show them as text, never as
HTML.

**Diffs** (`Reader::diff`) are for one file and one side. They are hunks of
lines with three lines of context, or else one of: binary, image (binary, with a
known image extension), too large, submodule (its two commits) or Git LFS file
(by the `filter=lfs` attribute, with the real sizes). A conflicted file is
compared with our side. Links are never followed, and pipes and devices never
opened.

**Raw lines are not for patches.** Lines in hunks (`Content::Text`) are what Git
stores: line endings evened out and filters run, as `.gitattributes` says. An
untracked file, or a conflicted one that our side does not have, has no diff in
Git. Its lines are read from the disk as they are and come as
`Content::RawText`, which has no hunks. With `text=auto` and Windows line
endings, a patch made from them would put other bytes into the index than
`git add`. How part of an untracked file is staged is under G4, below.

Never use `git add --intent-to-add` on a conflicted file. Tried on git 2.56.1, on a file changed on
both sides and on one deleted on ours: `git add --intent-to-add` succeeds
without a warning, replaces the sides of the conflict in the index with one empty
entry, and the file no longer shows as conflicted. So a conflicted file is
settled as a whole (#110), never in parts.

**One file at a time.** Git takes a name to mean a folder's files too. When a
file and a folder swapped names, its answer for one file can hold another's
hunks. Rook reads Git's list of changed files first and refuses with an error
when it names more than one.

**Limits.** The plan sets none, so these are chosen here:

| What | Limit | Beyond it |
|---|---|---|
| a file, on either side | 5 MiB | its sizes and no lines: "too large", or still "image" or "Git LFS file" if it is one |
| one diff | 20,000 lines or 2 MiB of them | `cut` on the diff and, in hunks, on the last one; no patch may be made from a cut hunk |
| changed files listed | 10,000 | the list ends; `total` has the full count |
| files named as in the way | 1,000 | `more` is set |

**Fingerprint.** Each diff carries a SHA-256 of what it was made from: the names,
modes and content ids Git has, and for an unstaged diff also the file on the
disk and, in a conflict, the modes and ids of all sides. Rook takes it before
and after Git reads the file and starts over if it differs, three tries in all,
so it always belongs to the lines shown. A conflict resolved since the status
was read has no diff and no fingerprint any more.
`Reader::fingerprint` gives the present one; an action goes ahead only when it
equals the one of the diff the owner saw. A file over 5 MiB counts by its size,
times and inode, not its content: touching it changes the fingerprint too.

It does not cover the rules Git reads the file with: `.gitattributes`, filters
and settings such as `core.autocrlf`. Tried on git 2.56.1: a file with Windows
line endings showed two changed lines, and none once `.gitattributes` said
`text=auto`, with the same content and ids, so the same fingerprint. So an equal
fingerprint does not promise that a new diff has the same lines. An action on
some of the lines (#99) works from the hunks the owner saw, or checks that a new
diff's hunks equal those; it never picks lines from a new diff by their place.

**A file that became a link, or the reverse,** has two hunks: the whole old file
removed, then the whole new one added. The kind is `TypeChanged`, and the old
and new modes differ in type. No patch may be made from part of it.

**What a diff costs.** Counted from the code, not measured. Each read starts two
`git` processes, the config check and the read itself. One try takes, for a
changed text file:

| Diff | Reads | Processes |
|---|---|---|
| untracked | 3 | 6 |
| unstaged | 7 | 14 |
| staged | 8 | 16 |

A fingerprint alone takes one read for an untracked file and two for the others.

**Files in the way** (`Reader::in_the_way`) lists local files that Git ignores or
does not track, where a target commit has something else than the current one:
at the same name, as a folder where the target has a file, or as a file or
link where the target has a folder. Pull (#101) and merge (#110) call it first
and refuse on anything but an empty answer. When both sides have new commits,
pass the tree the merge would result in, not the other branch: Git can move a
file into a folder that was renamed on one side, to a name neither commit has.
A file with the same content as the target's is listed too.

**Refreshing** (`Watch`). While a repository is on screen, Rook reads its status
every two seconds, or less often when that is slow: it rests twenty times as
long as the faster of the last two reads took, with no upper limit. So one slow
read, such as the first from a cold disk, does not hold up the next. A read that
hit a time limit counts by itself: after Git's two minutes, the rest is 40
minutes or more. `Watch` reports only when the status, or the size, times or
mode of a changed file, is different. `refresh` always reads at once. A request
made while a read is running is answered by a second read right after it, and
any number of requests by the same one. Dropping the `Watch` stops it. The
kernel's file events were not chosen: they need a watch on every folder and can
be lost.

The screen should call `refresh` when the window gets focus and after each of
Rook's own actions, so a long rest is not noticed. It must never call it from a
fast timer: that would skip the rests, which keep a large repository from
keeping the PC busy.

### Tested

On 2026-12-21, on one PC, with git 2.56.1: the tests in the six files, run by
`rook/verify` on temporary repositories as above. The tests of `Watch` and of
the processes ran ten more times without a failure.

These safeguards were removed or put back to an earlier form, to check that
their test then fails: a newer read for a request made during one, and one read
for many requests; the rest after slow reads and after a time limit; a resolved
conflict being out of date, and the sides of a conflict in the fingerprint; raw
lines being a type of their own; the error for more than one file; the second
fingerprint; one entry for a file kept after `git rm --cached`; reads taking no
optional lock; an incomplete list from Git being an error; large images shown as
images; and the names of two kinds of conflict. The test that reads run nothing
ends with plain `git status` and `git diff` calls that do run the hook, the
external diff and the textconv, so it shows that they were there to run. The
other tests here have only been seen to pass.

**Not tested:** Git LFS itself (only its attribute and pointers) and an LFS file
over 5 MiB, a `Watch` whose Git really hits its time limit or is really slow
(only the rest worked out for it), a repository that keeps its refs in a
reftable, a patch series (`git am`), a real large repository, git below 2.44 on
a partial clone, and a new commit in a submodule that already showed as changed,
which `Watch` does not notice until the next refresh.

## Staging and committing (G4)

`git/stage.rs` and `git/commit.rs`, on top of `git/index.rs`. Like the reads,
they wait for Git, so call them from a worker thread. Neither needs a
confirmation: no file on the disk changes.

### The private index

The index is Git's list of what goes into the next commit. Rook never lets Git
change it in place:

1. Rook takes its own lock for the repository and creates `index.lock`, as Git
   does. If that file exists, another Git is at work or was killed. Rook then
   refuses, says so, and never deletes it.
2. It copies the index to `rook-index-<random>` next to it, with the same time
   (Git needs the time to find files that changed right after they were staged).
3. It compares what the owner saw with what is there now, and refuses if they
   differ. No other Git can change the index from here on.
4. Git's calls work on the copy, through `GIT_INDEX_FILE`.
5. The copy is renamed over the index, in one step, and `index.lock` goes.

After an error, a stop or a failing hook, the copy is deleted instead, so the
index is byte for byte as it was. An index that is a link is refused.

If Rook itself is killed in between, `index.lock` stays, and so do the copy
`rook-index-<random>` and perhaps `rook-index-<random>.text` (the message or a
file's content) and `.lock`. They are in the Git folder, or for a linked worktree in
`.git/worktrees/<name>`. The next Git, or Rook, names the lock. Rook deletes none of
them later: once no Git runs in that repository, remove them by hand.

While Rook holds `index.lock`, no other Git can stage or commit in that folder. For
a commit, that lasts as long as its hooks run.

### Staging

`carry_over` takes the `FileDiff` the owner saw and a `Pick`: the whole file, one
hunk, or single lines by their place in that diff. It stages from an unstaged diff
and unstages from a staged one. The screen gets only a printed copy of a diff, so
whoever calls it keeps the `FileDiff` itself. `StageError::Stale` means: read the
file again.

Git runs one hook here, as it does for `git add`: `post-index-change`. It sees the
private index. The owner's own filters run too, as for `git add`.

**Whole files** go through `git update-index` with exact names. `git add x` and
`git reset x` would also take the files of a folder `x`. If staging a file would
push another one out of the index (`x/inner`, while the index still has a file
`x`), Git refuses: stage the removal of `x` first.

**Lines.** Rook works out the new content itself: the older side of the diff
with the chosen changes made. Unstaging makes all changes *but* the chosen ones,
so it is the exact opposite. Every unchanged and removed line must be found in
the older side at its place, and when unstaging, all changes together must give
exactly what is staged now; otherwise nothing is done. Git stores the result as
it is (`hash-object --no-filters`), because a diff's lines are already in Git's
form. The plan spoke of a patch for `git apply`. That was not used: `git apply`
looks for a similar place nearby when a patch does not fit, and settings such as
`apply.whitespace` can change what it writes.

- In a block of changed lines, the first chosen added line takes the place of the
  first chosen removed one, and so on. Any left over follow the last of those.
  Removed lines that are not chosen stay where they are. So changing one of
  several lines keeps their order. If only added lines are chosen, they go after
  the removed lines, as shown.
- A line that was the last one without a line break gets one when another line
  ends up after it: `\r\n` if all the file's other lines have that.
- A changed mode or a new name is not part of any line. Only the whole file
  takes it along.
- When all lines of a deleted file are staged, the file is staged as deleted.
  When all lines of a new file are unstaged, it is untracked again.
- For an untracked file, Git adds the whole file to the private index first. Its
  lines must be the ones shown, apart from Windows line endings.

**Refused, with the reason:** anything in a conflicted file (#110); a repository
inside this one that is not recorded yet; and, for single lines or hunks only,
binary, too large, LFS and submodule changes, diffs that are cut off, links,
files that became something else, and an unstaged new name. All but the first two
can be staged as a whole.

**What remains open.** Nothing locks a working file. For unstaged changes Rook
compares it before and after Git reads it, and refuses if it differs. A program
that changes the file and puts the old content back between those two checks is
not noticed; for single lines of a tracked file that does not matter, because
the content comes from the diff that was shown.

### Committing

`look` returns the status to show, and with it a `ToCommit` or the reason why there
can be no commit now, such as a missing identity. `ToCommit` is the branch, the
commit it follows, how many files are staged, the author and committer, and a
SHA-256 of all that is staged. It is read before the status, and only `look` can
make one, so nothing on the screen can be older than it. `commit` takes it back,
reads it again while it holds `index.lock` (without searching for untracked files),
and refuses with `Stale` if anything differs. So what is committed is what was
shown, if the screen reads its diffs from the status that came with it.

For the screen (#107): call `look` again after each staging or unstaging. The
`ToCommit` from before it is `Stale`.

- **Identity.** It comes from `user.*`, `author.*` and `committer.*` as Git
  resolves them for this repository. If a name or an address is missing, Rook
  refuses with the commands that set them. It checks the settings itself and does
  not rely on `user.useConfigOnly`: with only `author.email` set, Git is believed
  to make up the committer's address even so (not tried). `$EMAIL` does not
  count.
- **Message.** It goes to Git in a file with `--cleanup=verbatim` and
  `--no-verbose`, so no line is dropped, whatever `commit.cleanup` and
  `commit.verbose` say. Rook adds nothing to it. It is only borrowed, so the
  screen still has it after a failure.
- **Hooks** always run. They get up to ten minutes, together with the rest of
  the commit, and can be stopped. A failing hook's output comes back whole up to
  1 MiB; beyond that, the middle is left out and marked. The cut is made at white
  space, so that no half of an address, with its token, stays. Tokens in addresses are
  removed, as everywhere. Hooks see the private index through `GIT_INDEX_FILE`,
  while `index.lock` exists, just as they do with `git commit --all`. So a hook
  that stages something and then fails leaves nothing staged.
- **A hook that stages something and succeeds** (a formatter) changes the commit,
  as in a terminal. `changed_by_hook` then says so. The same goes for a hook that
  unstages everything: Git then makes an empty commit, and `note` says so.
- **A stop** (the time limit or Stop) is SIGINT, as Ctrl+C in a terminal. Git ends
  at once; hooks then have ten seconds to clean up before Rook kills what is left
  of them. The error (`GitError::Stopped`) holds what they had written.
  **Warning:** a stop can still leave files changed. Some hooks move unstaged
  changes away and put them back at the end (`pre-commit` and `lint-staged` do). One
  that does not clean up on SIGINT, or needs longer than ten seconds, leaves them
  where it moved them. The screen should say so next to Stop.
- **Signing** follows `commit.gpgSign`. The owner clicked Commit, so `gpg` may ask
  for its passphrase in a window, as it does for a commit in a terminal. For that,
  the commit and its hooks keep `DISPLAY` and `WAYLAND_DISPLAY`. The window counts
  towards the ten minutes, and Stop ends the wait. There is no terminal, so
  a pinentry that needs one fails. So does an SSH key with a passphrase that is not
  in the SSH agent. A commit that can't be signed is not made (`NotSigned`).
- **Refused:** nothing staged, a file in conflict, and a half-finished merge,
  rebase, patch series, cherry-pick or revert. A bisect is fine (amending and undoing
  refuse it, G16). A merge is finished
  with `look_at_merge` in place of `look` (G9), so that no ordinary commit does it by
  surprise.
- **Stopped too late.** If the time limit or Stop comes while a `post-commit`
  hook runs, the commit exists. Git can also fail after it has moved the branch (an
  amend's notes, G16). Rook compares HEAD and says that it was made,
  with a note. Once there is a commit, the private index always becomes the real
  one, and a problem after that is a note, never an error. If the commit can't be
  read back after a stop or a failure, Rook says that it could not tell (`Unsure`), and the
  index stays as it was.

**What remains open.**

- `git reset --soft` and `git update-ref` move a branch without `index.lock`. In
  the moment between Rook's check and Git's own reading of HEAD, that is not
  noticed, and the commit then follows the other one.
- The identity is not locked either in that moment.
- A process that a hook starts in a session of its own (`setsid`) outlives a stop.

### Tested, and not

The tests are in `git/index.rs`, `git/stage/tests.rs`, `git/commit/tests.rs` and
`git/run.rs`. They pass on git 2.56.1, on temporary repositories inside
`tests/walled`. The tests of stops, locks and changes in between also passed ten
times in a row before the last fixes of #99 (d11c46b), and five times on them. The main safeguards were taken out in four batches, several at a
time, and tests failed for each batch. Six more were taken out one at a time, and
the test for each failed: SIGINT set back, the first comparison with what was shown,
`Unsure`, the note about an empty commit, `\r\n` for an added line break, and the
status without an identity.

Not tested: how often Rook looks whether hooks still run, a real `gpg`, `gpgsm`, agent or pinentry window (a stand-in script plays
`gpg`), a smartcard or security key, the real `pre-commit` and `lint-staged`, Rook
being killed in the middle, Git LFS, a sparse checkout (staging lines of a file
outside it may bring the file back into view), a split index, an older Git, and a
file changed in the same clock tick as the index. No test shows that `look` reads
the staged content before the status.

## Branches and history (G5)

`git/branch.rs` lists, creates and deletes branches, `git/switch.rs` switches, and
`git/log.rs` reads the history. The branch menu (G14, below) uses the first two, and the
History view (G15, below) the last. Deleting a branch on a server is not part of this.

**Names.** A branch is always addressed by its whole name (`refs/heads/…`), because
for Git a tag beats a branch with the same short name. Branch names, titles, people
and messages come from others: control characters, and characters that change the
direction of text, are shown as escapes.

### Listing

`branches` returns up to 5,000 branches, local ones first, and says when there are
more. Ahead and behind are as of the last fetch. An upstream that no longer exists is
`Gone`. When counting takes longer than two minutes, the list is read once more
without it, and every distance is `NotKnown`. The caller passes the default branch, the answer of `repos::default_branch`,
because finding it may ask a server.

### Creating

`create` starts at the current commit or at a listed branch, and does not switch.
`git check-ref-format --branch` decides on the name. Rook also refuses names with
characters that can't be seen, `@`, which Git takes here but reads as HEAD elsewhere,
and shorthands such as `@{-1}`. A branch follows a
remote one only when it has the same name: `topic` made from `origin/main` gets no
upstream, whatever `branch.autoSetupMerge` says.

### Switching

`switch` refuses, names the reason and changes nothing when:

- a merge, rebase, patch series, cherry-pick, revert or bisect is half finished;
- the branch is open in another working folder, or a rebase or bisect there needs it;
- a changed file has other content on the other branch. This also holds when the
  change happens to be the same as on the other branch;
- an untracked or ignored file, such as `.env`, is where the other branch has one;
- HEAD is on no branch and has commits that no branch, tag or remote branch has;
- a partial clone lacks files of the other branch. Rook never fetches them;
- more than 10,000 tracked files are changed, so not all of them are known.

Up to 20 files are named in each list of the text, and the error holds them all (up to
1,000 of those in the way). Rook never
offers to throw changes away. Git checks again by itself, with
`--no-overwrite-ignore`, so a file that appears after Rook's look is kept too.

**Afterwards** Rook always looks at the repository again. Git writes the files first
and moves to the branch last, and it also ends well when it could not write a file or
a filter that is not `required` failed.

- On the new branch: it switched. `note` holds what Git and the hooks wrote, which
  can be an error or only a message. `differ` names the files of the switch that are
  not as on the new branch. A file that a filter left unchanged is not among them,
  because for Git its content is right; only the note tells of it.
- On the old branch, with files changed: `Halfway` names them, also those that the
  old branch ignores. Rook had found no change of the owner's in them right before.
  A file counts as left from the switch only when it is gone or, byte for byte, as one
  of the two branches stores it. Any other (from a filter or a line-end rule, a link,
  or edited by the owner since) is in `not_known`: the text says to copy and compare it
  first and offers no command for it. Comparing has 20 seconds, and a second stop ends
  it; what was not compared then is not known either. 8,000 files took under 2 seconds.
- On the old branch, with nothing changed: `NotSwitched`, with Git's words.
- Not readable, or moved by something else: `Unsure`.

**The way back from `Halfway`.** Rook restores and deletes nothing by itself. The text
says not to commit these files and gives the steps: remove the new files by hand, then
run the `git restore` command it shows for the others. New files that are staged are
first taken out of the index. The steps lose an edit made to one of these files after
the switch began, and the text says so. `git restore` runs the owner's filters: while
the filter that stopped the switch is still broken it fails too, or waits, and it can
be run again once the filter works.

The command must not touch anything that it does not name:

- `git restore` removes a whole folder that is in a file's place, and a file or link
  that is where the file's folder was. Such files are in `blocked`, without a command.
- Submodules have no command, and `--no-recurse-submodules` beats the owner's
  `submodule.recurse`.
- `--attr-source=HEAD` takes the old branch's `.gitattributes`. Otherwise the other
  branch's, still on the disk, could write wrong line ends without a word. It needs
  Git 2.41; an older one refuses the command and changes nothing.
- `--source=HEAD --staged`, because the index can already be the new branch's.
- `--literal-pathspecs`, because a file can be called `*`.
- A name with a `\` or a control character has no command: shells read those
  differently. `-C` names the top folder, so the command works from any folder.

`Halfway::way_back` gives the commands without the text, and says whether they name
all files to put back. With a Git before 2.41, the text says to update Git first.

When a list is cut, the text points to `git status --ignored --untracked-files=all`
(without the last option, a whole folder can be one line), and warns that it also
shows the owner's own changes and files. After the steps, another try at the switch
names what is still left, and only files that the switch touches.

Rook looks once. Something put in a file's place after that, before the owner runs the
command, is replaced; the text says not to do that. In a sparse checkout, a file that
is normally left out but differs between the branches is named too, and the command
writes it to the disk. Other files that are left out stay as they are. On a file system that takes `A` and `a` for one
name, a branch that only changes the case of a name is refused before the switch,
because the new name counts as in the way.

A switch gets 15 minutes. Until it or a commit ends, hooks included, Rook refuses
every other change in all working folders of that repository, because they share one
lock. Its hooks run as for a commit (G4), but without a display.
Filters from the owner's own settings, such as Git LFS, run too, and Git LFS may
download. A repository whose own config names a filter is refused, as for every read.
Submodules are not updated.

### Files closed to others

Git writes a changed file afresh and records only whether it can be run, so a file that
only its owner could read (mode 600) would come out readable for other accounts (644).
`keeping_closed` in `git/merge/abort.rs` stops that for a switch, a pull and a merge, also
one that stops in the middle.

- **Before** Git starts, Rook notes each file the action touches that gives other accounts
  (not the owner or the group) no access.
- **Afterwards** it gives those files their permissions back. Whether the file can be run
  is Git's to say; it never becomes readable or writable for more accounts than before.
- It follows no link. A file that is now gone, or a link or folder, or that is reached
  through a folder which became a link, is left alone.
- A file it cannot close is named in the note or the error of the action.

**There is a moment in which such a file is readable:** from Git writing it until Git has
ended, its hooks and any passphrase window of a merge included, and Rook has closed it.
If Rook is killed in between, it stays open. Running Git with a stricter umask would close
that gap, but was rejected: every other new file would then be private too.

Not covered: a private file that the action renames comes out as a new file at its new
name, and so does one that you put back later with a command from a stopped switch.

### Deleting

`ask_to_delete` returns the question, and `delete` needs its token (G1). The question
names the branch, its commit, how many commits exist only there, and the command that
brings it back.

- **Counted against** all other local branches, all tags, and all remote branches as
  of the last fetch. The stash, and a HEAD that is on no branch in another working
  folder, do not count as keeping a commit. `refs/replace` and `info/grafts` are
  ignored, since both can make commits look merged that are not.
- **The token is void** when the branch has another commit, when the count changed, or
  when the branch came into use. Git itself compares the commit once more
  (`update-ref -d <branch> <commit>`), so a commit made in the last moment is safe.
- **Refused:** the current branch; a branch open in another working folder; one that
  a half-finished rebase or bisect goes back to; one that is another name for a
  branch, or has one; and the default branch of any remote. If a remote's default
  branch is not known, or there are no remotes, `main` and `master` are refused. This
  is checked when asking. The remotes are asked side by side, eight at a time, and
  have 20 seconds together.
- **Afterwards** the branch's settings (`branch.<name>.*`) go too, as with
  `git branch -D`, and so does Git's record of where the branch was (its reflog).
- **Bringing it back:** `git branch '<name>' <commit>`, without its upstream and its
  description, as the question and the answer after deleting say. This works until Git
  cleans up.
  By default that is no sooner than two weeks after the commit was written, but an
  old commit can go with the next clean-up.

### Removing a chat's worktree

A chat can work in a worktree of its own (`rook-chat.md`). On the Git page, "Remove
this worktree…" removes its folder. **The branch always stays**, so every commit on a
branch does. A commit made on a detached HEAD and left before is on no branch, and this
does not keep it.
`git_worktree_ask_remove` returns the question, and `git_worktree_remove` needs its
token (`git/worktrees/remove.rs`).

- **The question** names the folder, the branch, its last commit's title, and the
  ignored files and folders that are deleted for good: at most 20 by name, then how
  many more. A folder that holds only ignored files is named as one. **A repository
  inside such a folder goes with it, commits included**, and only the folder is named.
- **Refused,** at the question and again right before the removal: any other folder
  than a chat's worktree; a chat that answers, waits for a yes or is still ending
  there, a Home chat included; a change being undone in any chat; HEAD on no branch or
  on one with no commit; a merge, rebase, series of patches, cherry-pick, revert or
  bisect under way; changes that are not committed and untracked files; a file marked
  `--assume-unchanged` or `--skip-worktree`; and a locked worktree. A sparse worktree
  marks the files it leaves out, so bring them back with `git sparse-checkout disable`
  first.
- **The token is void** when the branch, its commit or the list of ignored names
  changed. A new content of an ignored file that was named, or a new file in an
  ignored folder that was named, does not ask again.
- **No chat starts work** in the folder, or above it, from the check until Git is done,
  and no change is undone meanwhile. A conversation Rook kept for it is ended first.
- **Git removes it,** with `git worktree remove` from the project's own checkout, never
  with `--force`, and no hook runs. Rook deletes nothing itself. Git's refusals, such as
  for submodules, are shown in Git's words. Git's own last look counts untracked files,
  whatever `status.showUntrackedFiles` says.
- **If Git stops halfway,** it may forget the worktree all the same. What it had not
  deleted is then an ordinary folder that the page no longer offers to remove. The
  message names it: look in it, and delete it yourself.
- **The page** has no yes while the editor holds unsaved text of a file in the folder.
  The backend does not check this. What came of a yes is said on the page whichever
  repository is chosen by then, until another one is chosen.
- **Not covered:** whatever is written into the folder after Git's last look is lost:
  edits to tracked files, new files and ignored files, from another program or from
  Rook's editor.

### History

`newest` gives the commit a history starts at, and `page` reads up to 500 commits from
there, after skipping a number. The screen keeps the starting commit for all its
pages, so new commits do not shift them; for a fresh view it calls `newest` again.
Git walks past the skipped commits each time, so far-back pages of a very long
history take longer.

Each entry has the title, author, date, parents, and the branches and tags on it.
Commits are shown as they were made, without replacements and grafts. Where a shallow
clone ends, `is_cut_off` says so.

`commit` reads the message (up to 256 KiB) and the changed files (up to 10,000);
`commit_diff` reads one file's diff with the types and limits of G3. A merge is
compared with its first parent, the first commit with nothing. Where a shallow
clone ends, no files are listed, because what the commit changed is not known. In a
partial clone, a diff whose content is missing is an error.

### Not tested

All tests ran with Git 2.56.1 only. They do not cover:

- **Git and repositories:** an older Git (2.36 is allowed, and one before 2.44 may
  answer some of these calls differently), a reftable or SHA-256 repository, a sparse
  checkout (but for one stopped switch), a clone with `--filter=tree:0`, and Git LFS.
- **Listing and history:** HEAD on no branch in the list, when creating, and in the
  marks of the history; thousands of branches; a history of more than 3,000 commits; a
  commit with more than 10,000 changed files.
- **Switching:** a switch that had to be killed and left `index.lock`; `Unsure`;
  another program that changes a branch in the middle of a switch; a free branch that
  has another name; leaving a branch without commits; a half-finished rebase, patch
  series, cherry-pick or revert (only merge and bisect are tried).
- **After a stopped switch:** a link that the switch wrote or changed; a file over
  64 MiB; a file that can't be read, which makes up to 200 files not known; more than
  10,000 changed files; a submodule that only one branch has; a file system that takes
  `A` and `a` for one name; the commands in fish or zsh (only `sh` ran them); and a
  real Git before 2.41, which does not know `--attr-source` (only the text for it is
  tested).
- **Deleting:** a branch that only `rebase-merge/update-refs` names, and a real
  server's answer about its default branch.

## Fetch, pull and push (G6)

`git/sync.rs`. `Server::find` takes the side of the host switcher and picks the
remote: for GitHub the one the push rule uses, for Forgejo `origin` or else the first
that fetches from Forgejo. The sync control (G14, below) has its commands and screen.
Everything goes between the current branch and the branch **of the same name** on that
remote, even if the branch follows another one. All calls wait for Git, so make them on a
worker thread.

`Rule::look`, which the frame shows (G12, below), picks the remote in the same way
(`side_remote`), so both name the same one and give the same answer.

### Fetching

The screen calls `fetch` when a repository is opened and when the owner asks.
`last_fetch` says when one last worked. That is kept in `git.json`, per remote, with the
address: if the remote has another address now, there is no last fetch.

`distance` says how far the current branch and the server's branch of the same name are
apart, as of the last fetch or push, or that the server has no such branch. It asks no
server. The distance in the status is to the upstream, which can be another branch.

A fetch, a pull's fetch and a push run with `--progress`. `progress_of` reads Git's lines
about it, `Server::progress` passes them on, and they are left out of the note.

- It gets all branches into `refs/remotes/<remote>/` and nothing else. The refspec is
  Rook's own, and `--refmap=` keeps `remote.<name>.fetch` from storing branches
  elsewhere, such as over local ones. Tags, submodules and pruning are off, whatever
  the settings say. So a branch deleted on the server stays listed until the owner runs
  `git fetch --prune`. A clone made with `--single-branch` gets all branches.
- It runs no hooks. Git would run `reference-transaction`, which can also come from a
  folder in the project (`core.hooksPath`) or from settings (`hook.<name>.command`).
- It starts no maintenance and does not write `FETCH_HEAD`.
- With `fetch.bundleURI` set it is refused: Git would first ask that other address.
- It has a lock of its own (`Kind::Fetch`). A server that does not answer holds up only
  other fetches, not commits or switches. So remote branches can move while a branch is
  being deleted, as with a fetch in a terminal.

### Pulling

`pull` fetches, and then only moves the branch forward (`git merge --ff-only`). With new
commits on both sides it says how many and changes nothing. `SyncError::BothSides` then
names the server's branch, and `merge::look` takes that as it is (G9). So a pull and a
merge of any other branch use the same code. The checks for files in the
way are those of a switch (G5), but with advice that fits a pull: a commit made first
gives both sides new commits. Only the fetch can be stopped. From `begin_files` on, the
pull runs to its end, because Git may be replacing files.
Moving forward runs the owner's `post-merge`, `post-index-change` and
`reference-transaction` hooks, and none of a commit or a checkout.

A branch's own `mergeOptions`, or `pull.twohead`, can name the strategy `ours`. That
one never moves forward but makes a merge, so Rook overrides both. For a
branch with `=` in its name it can't, and the pull is refused.

Git writes the files, not `replace::Ready` (G8, below), so Rook closes private files
again afterwards, as after a switch ("Files closed to others", above).

### Pushing

`push` sends `refs/heads/<branch>:refs/heads/<branch>`, with `--no-follow-tags` and
`--recurse-submodules=no`. If the branch follows nothing yet, it then follows the one
on the server; an existing upstream is left as it is. A remote with `mirror` set is
refused, because Git would then push everything, by force. Push options from the settings
are cleared: Forgejo makes a repository public on `repo.private=false`. The runner takes
no other words in a push than these, so no `--force`, `--mirror` or `--delete`.

The push rule (G2) runs in the runner, straight before Git starts, and Git then gets the
very addresses the rule allowed. For this one push, settings in its environment clear
`pushurl` and put a random word there for each address, which another setting turns into
the address. No `insteadOf` in a file can fit more of that word, so changed settings
can't move the push. A hook that reads `remote.<name>.pushurl` itself sees that word;
`git remote get-url --push` shows the address. Before Git 2.46 an empty `pushurl` does not
clear the others but is one more address, so with an older Git Rook refuses to push.

This does not cover everything Git reads after the rule's look:

- **Groups.** Since 2.55, `git push <name>` goes to the group `remotes.<name>` if there is
  one. The command line can add to a group but not remove it.
- **`remote.<name>.vcs`**, which hands the push to another program, can't be cleared
  either: Git takes an empty value for a program's name.
- **SSH's own settings**, which say where a host name leads, and **Git LFS's** addresses.
- **`http.<url>.followRedirects`**, which beats the general setting that Rook turns off, so
  a server could send the push elsewhere. The rule refuses it when it is there before.

A follow-up could close the first two: a remote made for one push, with a random name that
no setting can know.

So Rook also compares the push addresses, and whether there is a group, before and after
the push. If they differ, it reports `AddressesChanged` instead of success. Of these, a
change that is undone again before the second look is not seen, and a push that went to a
wrong address can't be taken back.

How a push can end:

- `ConfirmGitHubOnly`: ask the owner about the addresses in `Look::to_confirm`, call
  `Rule::confirm_github_only` with those, push again.
- `Rejected`: the server has commits that are not here. Rook takes this from the last line
  about a refused branch. It must name this very branch, and Git's "failed to push some
  refs" must follow it exactly once. After a hook that pushes the same branch to a mirror
  and then fails, it follows twice, so that is `NotPushed`. A hook that writes Git's exact
  lines itself and then fails can still pass for the server. So can a hook whose own push
  to a mirror was refused, if Rook's push then dies without Git's closing line.
- `Moved`: a force-push found another commit on the server than the owner was told about.
- `ServerRefused`, `NotPushed`: the server, or Git or a `pre-push` hook here, said no.
- `MayHaveArrived`: the push was stopped, or the connection was lost after it was made,
  and the server may have taken the push.
- `Offline`, `NoAccess`: the server was not reached, or did not let the owner in.

A push gets 15 minutes, hooks included, and holds the repository's lock until then, so
other changes are refused meanwhile. The owner can stop it.

### Force-push

`ask_to_force` needs the `Rejected` of a normal push of this same commit, so there is
no other way to it. It names the server's commit and how many commits the server loses.
`force_push` needs the token (G1).

- The lease names that commit: `--force-with-lease=refs/heads/<branch>:<commit>`. The
  form without a commit goes by the remote branch as last fetched, so a fetch in the
  background would let the push replace commits nobody looked at. The runner refuses a
  lease outside `change_confirmed`.
- The token is void when the commit here, or the one Rook last saw there, is another.
- It sends the confirmed commit (`<commit>:refs/heads/<branch>`), not whatever the branch
  is by then. A `pre-push` hook sees that commit as the local name.
- The server's default branch is always refused. The server is asked which one that is, for
  the question and again before the push. Without an answer nothing is replaced; what a
  fetch once stored does not count.
- Git asks the address it fetches from. So the remote must push to that one address and no
  other.
- It is for one branch on one host. Never use it to get past a difference between
  Forgejo and GitHub.

### Between the hosts

`between_hosts` counts the commits of one branch that only Forgejo or only GitHub has,
as of the last fetch from each. Rook never runs `promote`.

### Tested, and not

The tests are in `git/sync/tests.rs` and `git/run.rs`. Temporary repositories are the
servers, and a stand-in `ssh` runs the server's side.

`--recurse-submodules=no` has a second guard, `submodule.recurse=false` (G1): a push of a
submodule's commit is refused by Git only with both gone, so only the option's presence
is tested on its own.

Not tested: a real server, over SSH or HTTPS; Git LFS, also with the random word for an
address; a partial or shallow clone; a
submodule with a remote of its own; a push that is stopped while the commits are on their
way (one that waits for the server, and one whose server goes away, are); a normal push to
a remote with two addresses on Forgejo; that no maintenance runs (only the options are
checked); and a real older Git (a stand-in names version 2.45). The words of Forgejo's and
GitHub's refusals over SSH are only tested as texts.

## Discarding and stashing (G8)

`git/discard.rs`, `git/trash.rs` and `git/stash.rs`. `git/replace.rs` says what becomes
of each file, `replacer.rs` changes it (see "How one file is replaced"), and
`git/lines.rs` picks lines, as for staging. All of it waits for Git and the disk, so call
it from a worker thread.

### Discarding

`ask_to_discard` takes `Choice`s: a `FileDiff` the owner saw with a `Pick` (the whole
file, one hunk or single lines). An unstaged diff goes back to what is staged, a
staged one to the last commit. `discard` takes the same choices with the token.

- **The question** says what happens to each file, which files were never in Git, and
  that copies, also of passwords, go to the Trash. It names the first 20 of each list;
  `ToDiscard::files` has all of them. The token is void when a diff or any byte or
  permission of the files has changed.
- **The order:** take the index lock; check everything again; write the new files next
  to the old ones, as `.rook-write-<random>`; copy to the Trash; change the files; put
  the new index in place. A failure before the first change leaves the files alone.
- **Each file is swapped in one step**, as below. A stop at a later file says which are
  done.
- **Filters and line endings** come from the `.gitattributes` on the disk. If one of
  those is itself among the files, they come from the version being gone back to. Git
  before 2.41 can't do that: Rook then refuses it together with other files (`OldGit`),
  here and for a stash. While any file is in conflict, a `.gitattributes` can't be
  discarded at all, since Git can't make a tree from such an index.
- **Lines** are worked out as for staging. Other changes stay, staged ones included. If
  a filter makes Git's lines differ from the disk's in more than Windows line endings,
  single lines are refused.
- **Refused:** conflicts, submodules and other repositories; staged changes of a file
  with later ones, or during a merge or the like; files marked `--assume-unchanged` or
  `--skip-worktree`, whose later changes no status shows; a file kept after
  `git rm --cached`; a file that would come back where something else is now, ignored or
  not, such as a file in the place of its folder. Ignored files are never touched.

A `.rook-write-<random>` file can stay if Rook is killed in the middle, or in the cases
under "How one file is replaced" (an older Rook named it `.rook-discard-<random>`). It may
be the owner's old file or another program's, so Rook never deletes it later. Folders that
become empty stay after a discard; a stash removes them, as Git does.

### How one file is replaced

`replacer.rs` is the one place where Rook writes over a file in the owner's working
folder, so that its guards are not written twice. Discard, stash, abort and "keep one
side" use it through `replace::Ready`.

A file is replaced by a new one, never written into, so a stop at any step leaves the old
file or the new one, whole:

1. The new file is made beside the old one and saved to the disk (`fsync`). If it is to
   have the old file's permissions, only its owner can open it until step 3.
2. Rook looks at the old one: which file it is (its inode, the number the drive knows it
   by), how many names it has, its group and its extended attributes, which include
   access lists (permissions for single users). The Git page also looks at what the file
   holds, and leaves one that changed since it was planned untouched. The new file is
   given the group and those attributes.
3. The new file is given its permissions, checked to still hold what Rook wrote, and the
   two swap places in one step (`renameat2`). A file that did not exist is moved in only
   if its name is still free.
4. Rook looks again at what came out, which nothing reaches by its name any more: it
   must hold what was expected, still be as in step 2, and not have been written to while
   Rook looked. And the folder must still be at its path. If not, the swap is taken back.
   What stands there by then, if it is not Rook's new file as Rook made it, ends up under
   Rook's name, and the message says where. Where the file was only to be taken away,
   what stands at its name stays there, the old file stays under Rook's name, and the
   message says where.
5. Then Rook looks at what went in. If it is no longer Rook's new file with its content
   and permissions (the content only where Rook may read it), another program changed or
   removed the file at that moment. What it did stays, so that the owner's newest save
   does not vanish under a hidden name; the old file is kept under Rook's name, and the
   message says which of the two happened and where the old file is. Nothing is removed.
   If Rook can't look, because of a drive error for example, the message says that
   instead.
6. Otherwise the old file is removed and the folder is saved to the disk.

The folder is opened once, without following a link, and every name is looked up in that
open folder. So a folder that becomes a link meanwhile can't lead a write elsewhere. A
new file that was not used is removed only while it is the file Rook made and holds what
Rook wrote, so it stays behind if another program changed it, or its permissions, if its
folder was moved or replaced, or if the drive gives files permissions of its own. A drive
that can't swap files is refused.

A file that is put back where its folder is missing needs that folder made first. One that
Rook makes and can't save to the disk is removed again.

What this does not keep or stop:

- A program that has the old file open can still write to it after step 4, and that write
  is lost.
- A program that saves or removes the file right after the swap, while Rook is still
  looking: what it did stays, and not the change. The old file stays as
  `.rook-write-<random>`, which the message names.
- A program that replaces or rewrites Rook's waiting file between the check in step 3 and
  the swap: what it wrote goes in. The old file is kept, as above.
- The new file belongs to the owner of Rook, and loses the setuid, setgid and sticky
  bits.
- A group or an attribute that Rook may not give, such as a file capability, is lost, as
  with Git's own checkout. `replacer::New::keep` names what is lost; the Git page goes on
  regardless, so that a discard that worked before is not refused now. If an access list
  is lost, the group part of the permissions, which with a list is only the most that any
  entry may have, counts for the whole group. A new file that can't be given its
  permissions or saved to the disk, or whose attributes a full or failing drive did not
  take, is not put in place. Nor is one if a failing drive can't read the old file's
  attributes.

### The Trash

`copy_then_change` copies files to the Trash and only then runs a change. Other code
that writes over files, such as keeping one side of a conflict, calls it too, with the
repository's lock, and changes the files with `replace::Ready`. It follows the
freedesktop.org specification: `files/` and `info/`, names taken without writing over
any, and folders only the owner can open. Links are copied as links. Every copy is
synced to the disk and compared.

Files on the home folder's drive go to `$XDG_DATA_HOME/Trash`. Another drive has its
own: `.Trash/<user>` if there is a safe `.Trash`, else `.Trash-<user>`. If that can't be
used, nothing is changed; there is no way to discard without a copy. A Trash inside the
repository is refused unless Git ignores it: a copy could end up in a commit.

### Stashes

A stash is known by its commit, since its position changes whenever any working folder
adds or deletes one. `log::commit_diff` reads the lines of what `contents` lists.

- **Putting aside** takes staged, unstaged and new files, never ignored ones. It does
  not run `git stash push`, which resets the files after it saved them and so loses an
  edit made in between. Rook makes the same commits on a private copy of the index,
  checks that no file changed meanwhile, lists the stash, and then swaps each file as
  for a discard. A file that changed even later stays, the others are cleared, and
  `NotCleared` names the stash and what stayed. `StillStaged` means that every file is
  cleared, but the index could not be replaced. Without a name and email, Rook signs as
  `git <git@stash>`, as Git does.
- **Files a stash can't give back exactly**, because a filter or the line endings lose
  something, go to the Trash first and are named in `PutAside::copies`. Without that
  copy, nothing changes. If listing the stash then fails, the copies stay in the Trash.
- **Private files:** Git keeps no permissions but the program bit, so a file only the
  owner could open comes back readable for others, as any new file. Rook does not change
  it back, since Git has written it by then. `PutAside::private` names these files when
  they are put aside. That is the only time Rook can tell: a restore doesn't know them.
- **It refuses** what a stash can't hold: changed files marked `--assume-unchanged` or
  `--skip-worktree`, an ignored file where a deleted one comes back, a file kept after
  `git rm --cached` (`KeptOnDisk`), and repositories inside this one. A file in the place
  of a tracked folder, or the reverse, works. A stop before the stash is listed changes
  nothing. After that, Rook finishes.
- **Restoring** needs a folder without changes to tracked files, and refuses if anything
  is in the way of a file, if a file is marked as above, or if the stash holds more than
  10,000 files (`TooManyInStash`). Stashes made by Git itself work too. After a stop or a
  timeout some files can be back and others not (`Halfway`). The stash always stays, with
  conflicts or without. If what was staged no longer fits, Git restores only the files as
  they were on the disk, and `staged_again` is false: the staged version is then only in
  the stash.
- **Deleting** asks first. The position is looked up right before `git stash drop`, and
  Git's answer says which commit it dropped. If another program moved the stashes in
  between, Rook puts the wrong one back, as the newest, and says so. The command that
  brings a deleted stash back keeps its title, unless that can't be typed safely.

Every `stash` call runs with `merge.directoryRenames=false`, so that files keep the
names Rook checked.

### What the Changes view must show (#112)

- **`ToDiscard::files`, in full**, before a discard. The question's text names only the
  first 20.
- **`PutAside::copies` and `PutAside::private`** after putting aside: which files the
  stash can't give back exactly, with their copies in the Trash, and which files a
  restore makes readable for others.
- **`NotCleared` and `StillStaged`** as what they are: the stash is there. `Left` has the
  same two lists, the files that stayed, and whether what was staged still shows so.
- **`Restored::conflicts`** after a restore, and that the stash was kept.
- **`replace::leftovers`** when the Changes view opens, with the advice to look at each
  file before moving or deleting it. `Busy` means that Rook is changing something: ask
  again later. To Git these are untracked files, so "stage all" and "discard all" must
  skip every name for which `replace::is_leftover` is true.

### On the page (#112)

The Changes view has the above now, through `git/changes.rs` and
`rook/app/src/lib/git/changes/`. Discard is on a file's right-click menu (also
Shift+F10 or the Context Menu key), and in the diff: whole file, one part, or the
marked lines. It always asks through `Question.svelte`, names every file in a
scrolling list with those that were never in Git marked, counts the changed
lines, says the copy goes to the Trash, starts on Cancel, and Enter never
confirms. A file that changed while the question was open brings a fresh
question; for a part or for lines the owner chooses again, because their places
may mean other lines by then. Afterwards the page names where each copy is.
"Unstage all" stands beside "Stage all".

Stashes are in `rook/app/src/lib/git/stash/`: a name field to put all changes
aside, a list, a look into one (its files and lines), restore, and delete after a
question. `PutResult.stayed` and `still_staged`, and `Restored.conflicts` are
shown with the stash kept. `SwitchRefused.svelte` offers to put the changes aside
when uncommitted changes are the reason, and offers nothing when an ignored file
is in the way. Their commands are registered in `src-tauri/src/lib.rs` and listed
in `capabilities/default.json`.

Files Rook seems to have left (`replace::leftovers`, through `git_changes_leftovers`) are
counted in one closed line below the list (`Leftovers.svelte`), which already says to look
inside before deleting and stays in sight when the column scrolls. Opened, it names them,
with the whole advice. Rook offers no way to delete or open them there.

- **Which files.** Plain files named `.rook-write-` or the older `.rook-discard-` and then
  exactly 16 of `0`-`9` and `a`-`f`, also in ignored folders. Links, folders and other
  names are not listed. A name is no proof, so Rook only says what it thinks the file is.
- **Writes under way.** A name that a discard, chat write, undo or editor save of this
  Rook still works with is left out (`replacer::is_in_use`). Only one Rook runs per
  sign-in, but one of another account or PC on the same folder can't be seen.
- **Not found.** Files inside nested repositories and submodules. Names that are not
  UTF-8 are shown with replacement characters, so two of them can look alike.
- **When.** A change that did not finish (Rook killed, a failed change or merge abort, a
  kept old file) can leave such files. Ignored folders are read for them, so they are
  asked for once when the view opens. The next look asks again while there is no answer
  (null for `Busy`, or a failure), and after a discard or a put aside that failed. What
  changes after an answer shows when the view is opened again.
- **The lock.** The question holds the repository's lock. Stage, unstage, discard, commit,
  putting aside and restoring wait for one under way. Amend, undo, deleting a stash and
  actions elsewhere on the page (branch, sync, merge) are refused as busy in that moment,
  and change nothing.

**Not built here:** one question for several files at once ("discard all"), which the
page does not offer yet.

### Not tested

The tests do not cover:

- a program that keeps writing to a file it has open while that file is discarded or
  put aside: what it writes after the swap can be lost;
- a file that is edited while Git restores a stash;
- files that a changed `.gitattributes` counts for when that one is not among the files
  to discard, and a real Git before 2.41 (only its version number is faked);
- a Rook or a computer that stops in the middle (the replacer's tests look at what is on
  the disk after each step instead), a full drive during a whole discard or stash (the
  replacer itself is tested on one), a drive without `renameat2`, network drives, and how
  file managers show the copies;
- that the replacer's `fsync` calls survive a power cut, or that `swap` really saves the
  folder at its end; the stops that come after the swap return without saving it;
- in the replacer: a group really being given to a new file, a group that changes
  meanwhile, a failing `chmod`, a new file that a failing drive can't read back (only a
  folder passed off as that file is tried), a disk quota or a drive error while
  attributes are written (a full drive is tried), and a drive error while the old file's
  attributes are read (only how that answer is taken is tested);
- a timeout while putting aside (only a stop is tested, which ends Git the same way),
  and `Unsure`, when Git can't say afterwards which stashes there are;
- putting thousands of files aside, sparse checkouts, Git LFS, SHA-256 repositories and
  Git versions other than the installed one.

## Merging (G9)

`git/merge.rs` brings another branch into the current one. `git/merge/` holds what comes
after a conflict: `now` (what is half finished), `settle` (one file), `abort`, `edit`
(the owner's editor) and `record` (what Rook remembers). Rook never squashes, rebases or
pushes here.

### Before a merge

`look` says what would happen: nothing new, the branch only moves forward, both sides fit
together, or which files are in conflict. It uses `git merge-tree --write-tree`, which
computes the merge in Git's object store. No file, branch or index entry changes. The
computed objects stay behind unused in `.git/objects`, until Git clears them away
by itself.

Refused, with every file as it was:

- **Any uncommitted change to a tracked file**, also in one the merge does not touch.
  Otherwise nobody could tell the owner's changes from the merge's afterwards.
- **An ignored or untracked file where the merge puts one.** In a trial, a real
  `git merge` overwrote an ignored `.env`. Rook checks the tree that the merge results
  in, because Git can move a file to a name that neither branch has.
- A file marked `--assume-unchanged` or `--skip-worktree` that the merge changes, a
  half-finished operation, no branch, no commit in common, and a partial clone that lacks
  content.
- A merge of more than 10,000 files, because an abort goes by the status, which lists no
  more. And a Git before 2.41, which can't write files with the last commit's
  `.gitattributes`.

`merge` looks again under Rook's lock and refuses if anything differs from what was shown.
Straight before it starts Git, it looks once more for files in the way. An ignored file
that appears after even that look, before Git writes, can still be lost: Git gets
`--no-overwrite-ignore`, but a real merge does not always heed it.

**The owner's rules for what a merge records:**

- **A branch with nothing new of its own is only moved forward** (a fast-forward), with no
  merge commit. This keeps the history simpler. Always recording a merge was rejected.
- **A merge without conflicts gets Git's usual message**, which can't be edited first, so the
  merge dialog has no message box. After a conflict the owner can write their own.

**The default branch.** Merging into it needs `ask_to_merge` and its token. The question
suggests a pull request. When no server says which branch is the default, `main` and
`master` count as it. The plan (`docs/plans/zanmarchy.md`, "What always asks the owner") and
#110 ask for the question at every merge into the default branch, so it also comes when the server's own new commits
are merged into the local copy. A pull request makes no sense there, so the question then
only says that this brings in the server's new commits. That is so only for what the current
branch follows on a server (its upstream). Another remote's `main`, such as a contributor's,
is someone else's work, and the question suggests a pull request. It names the branch: one
here is to be pushed, and for one that a server has, a request can be opened as it is. A
branch that follows nothing can't be told from its copy on a server, and the question says
so.

**A merge begun in a terminal** has asked nobody. So the commit that finishes it on the
default branch needs `ask_to_finish` and its token too, because #115 asks before any merge
into that branch. Rook's own merge asked at its start and does not ask again.

**After a pull.** When both sides have new commits, a pull changes nothing, and merging is a
step of its own, even without a conflict. #101 decided that ("say so and change nothing;
merging is #110"), and #115 offers the merge from there.

**How Git is run.** The settings that could change the outcome are overridden for both
calls (`merge.renames`, `merge.directoryRenames`), and so are the branch's `mergeOptions`.
Rook merges the commit, not the branch's name, since a fetch can move a remote branch
meanwhile. So the markers in a file say `HEAD` and a commit's id. The owner's hooks run,
and a merge commit is signed if the settings say so.

`Done::undo` is a command that undoes the merge until it is pushed. If a hook refuses, the
merge stays under way without conflicts, and can be finished or aborted.

### What Rook remembers

When a merge stops, Rook writes `rook-merge.json` into the Git folder: the branch, both
commits, the name of the other branch, the permissions of the files before the merge, and a
checksum of each file as the merge should have left it. It holds file names, but no content,
and only the owner can read it. That is how an abort is exact after a restart.

- **The checksums come from the computed merge, never from the disk.** A hook or a
  passphrase window can keep a merge waiting for minutes. An edit made meanwhile would
  otherwise pass for the merge's own work, and an abort would replace it without a copy.
  `merge/left.rs` works out what Git writes: content with filters and line endings, and the
  permissions of a new file.
- **Whatever is not surely the same counts as edited**: the abort asks, and copies it. That
  includes a file whose filter gives another result each time, one that `rerere` settled,
  and the rest of a merge so large that this takes longer than 20 seconds.
- **It belongs to one merge.** The same two commits can be merged again in a terminal after
  a `git merge --abort` there. So the file also holds the inode number and the times of
  `MERGE_HEAD`, which Git writes anew for each merge.
- If it is missing, does not fit, or holds permissions other than plain ones, the merge
  counts as begun outside Rook. So does one during which Rook was killed. Its abort asks and
  copies, but can't make a private file private again.

### Settling a file

- **`keep`** takes one side's version. It counts as a discard: it always asks, and the
  file as it is now goes to the Trash first. If that side does not have the file, the file
  goes. If the copy fails, nothing changes.
- **`settle`** records the file as it is on the disk. It returns a `Doubt` first if the
  file still has conflict markers, is gone, or is exactly one side's version. Git leaves
  binary files, and those that one side deleted, as one side has them, so such a file may
  not have been looked at. A yes to the doubt counts only while the file, its versions in the
  index and both commits are the same. Once the reason for the doubt is gone, the yes does not
  count either: nothing is recorded, and Rook says that something changed. Markers are looked
  for in the file on the disk and in the version Git is about to record, because with a
  `working-tree-encoding` such as UTF-16 only the latter can be read line by line. Markers
  count in the length that the
  `conflict-marker-size` attribute gives and in the usual one of 7, because the attribute can
  have changed since.
- A renamed file is in conflict under each of its names, and each is settled for itself.
  When one side has a folder where the other has a file, Git gives the file a name such as
  `x~HEAD`, and Rook keeps it under that name.
- A `.gitattributes` in conflict has to be settled before another file can be kept: it
  decides on line endings and filters. Submodules are left to a terminal.
- When no file is left, `commit::look_at_merge` and `commit::commit` finish the merge.

### Aborting

Rook never runs `git merge --abort`. That changes files without another look, so an edit
made after the copy would be lost. Instead `abort` puts every file that the merge changed or
that is staged back to the last commit with `replace::Ready`, puts the index back, and only
then lets Git forget the merge (`git merge --quit`). Files with only unstaged changes of the
owner's stay.

Files get back the permissions they had before the merge. One that the abort does not write,
because a kept side made it the same as the last commit, gets them only if it still has
those of a new file, and may be run as a program just as before: others are the owner's
choice.

It asks and copies unless Rook began the merge and every file is still exactly as the
merge should have left it. So after an edit, or after the other branch's side was kept, an
abort asks. A version that was staged and then edited again gets no copy, and the question
names it. Changes that Git had put aside when a merge began elsewhere (`--autostash`) go to
the stash list.

If it stops in the middle, the merge is still under way, and it can be aborted again.

### Opening the editor

`edit::open` runs `omarchy-launch-editor`, which starts the editor the owner chose in
Omarchy. Nothing in the repository chooses the program: `core.editor` is not read, and
neither is the kind of the file, as `xdg-open` would do. Only a plain file in conflict is
opened, by its whole path. The editor starts in the home folder, because some run settings
they find in the folder they start in. What an editor does with the file itself is up to it.

The page that offers all of this is the merge view (G18, at the end).

Amend and undo (G16) use `parents` in `git/merge.rs`, which reads a commit's parents as
they are stored, whatever `refs/replace` says. More than one means a merge, which they refuse.

### Not tested

- a merge that is stopped, or a Rook that is killed, while Git writes the files;
- a Rook that is killed in the middle of an abort or of `keep`;
- a commit that can't be signed at the end of a merge, and an edit while a passphrase window
  waits (tested with a hook instead);
- an edit in the very moment of a swap (tested for `replace::Ready` itself);
- a merge whose checksums take longer than 20 seconds, `rerere`, and filters that give another
  result each time or fail;
- the refusal of a merge that changes more than 10,000 files (tested for an abort);
- `NotCleared`, when `git merge --quit` fails after an abort;
- submodules, partial clones, Git LFS, sparse checkouts, linked worktrees, SHA-256
  repositories, and Git versions other than the installed one;
- `--autostash` of a merge begun elsewhere;
- Omarchy's real launcher and editors: the test uses a stand-in.

## The Git screen's frame (G12)

The frame is the page behind "Git" in the sidebar, laid out like GitHub Desktop: one
bar across the top (current repository, host, current branch, and the next step with
the server), a left pane with the tabs Changes, History and Pull requests, and the
chosen file or commit on the right. It fills the window and scrolls inside its
panes; messages under the bar scroll in their own boxes, and where they leave the
panes too little in a low window, the whole page scrolls. What a repository may do on
a host is behind the ⓘ button beside its name. What the owner must know before acting
is a line on the page: why there is no push, that pushes are refused, whose name a
commit goes under, and the like; a long reason keeps its rest behind an ⓘ. The changes are G13, the
history G15 and the pull requests G11, below. The page is in
`rook/app/src/lib/git/frame/`, its commands in `src-tauri/src/git/screen.rs`.

### Commands

Each takes a repository by the ID that `git_look` gave it, and only if it is still
in the projects folder.

| Command | Does | Contacts |
|---|---|---|
| `git_look` | every repository with its kind and both sides, whether Forgejo was ever reached, and the last choice | nothing; it runs `git` and `ssh -G` |
| `git_ask_forgejo` | asks Forgejo for its repositories; why it gave no answer is in the next look | Forgejo, through `forgejo-api`, reading only |
| `git_remember` | keeps the chosen host and repository | nothing |
| `git_confirm_github_only` | keeps the owner's answer that Forgejo has no copy, if the push rule agrees and the repository still has the addresses the question showed (`to_confirm`) | Forgejo, as above |

`git_look` and `git_ask_forgejo` each run one at a time. Everybody who asks during a
run shares one more after it (`shared_run.rs`), so neither many focus events nor a
page that is opened again can pile them up. Nobody waits longer than the time limit
of a run and 5 seconds: if a folder never answers, the look says that it is still
going on, and no other one starts until it ends.

The backend can't tell the owner's click from a call by the page's own code. The
stored "GitHub only" answer is therefore no proof that the owner gave it, and #108
and #113 must not take it for one.

To find a repository by its ID, a command lists the projects folder again. It gives up
after 10 seconds, so a folder that never answers can't hold every command.

What a look says about pushing is only for showing: `Rule::check` decides again at
every push. Later commands of the screen use `screen::off_main` and
`Tools::repository`.

### What is listed where

- **GitHub only:** under GitHub.
- **All others:** under both. A side without a remote says so and has no network
  actions. A Forgejo-first repository without a GitHub remote is there too, with
  "This copy has no GitHub remote."
- **"Only on this PC"** is said only without any remote elsewhere. One on a third
  host says "On neither Forgejo nor GitHub".

Changing the host keeps the repository if the new host lists it; otherwise the page
says so and asks for one. It does the same, with that reason, when a later look finds
the folder gone. Changing back, or the folder coming back,
shows the repository again. After a restart, one whose folder is gone is not chosen,
and the page only asks for one. Changing the repository never changes the host. Without an earlier
choice the host is Forgejo.

### Late answers

The page runs one look at a time, and no look changes a choice that was made while
the page is open. The first look that succeeds, whatever started it, also asks
Forgejo once.

Each view is made anew for each repository and host (`{#key}` in `GitView.svelte`),
so an answer to the earlier one reaches a view that is gone. Its `id`, `name` and
`host` never change (`PlaceView.svelte`), so what it does after an `await` is still
for the repository it was made for. `frame.repository` does change: a view must not
act on it. One that needs more of its repository takes it from `frame.find(id)`, which
is undefined once the folder is gone. A view must therefore ask when it is made. It keeps nothing outside
itself, but for drafts, which may live outside if they are kept by repository ID.

### For the next issues

- A view goes into its line in `places.ts` and gets `frame`, `id`, `name` and `host`.
- `GitHubOnlyQuestion.svelte` is the question before the first push or pull request
  of a GitHub-only repository. The sync control (G14, below) and the pull requests (G11)
  open it, when the backend answers `confirm_github_only`; the frame doesn't.
- `HostProblem.svelte` has the words for a host whose program is not installed, that is
  not set up, not signed in, not reached, that gave an answer Rook can't use, or whose
  first question the owner stopped. The frame uses it for Forgejo, and the pull requests
  (G11) for both hosts.

**Not tested:** the page in a real window or with a screen reader; a real Forgejo;
whether a Rook started from the desktop finds `forgejo-api`; a very long list of
repositories.

## The Git page and the chats (#116)

A model changes files in a chat's folder, and the owner commits them here. One click
leads each way, so this is easy to do, and Rook says when a model is still at work, so
that a discard or a switch doesn't happen under its feet by surprise.

The code is in `src-tauri/src/git/chats.rs`, `lib/git/frame/chats.ts`,
`lib/git/atWork.svelte.ts` and `lib/git/WorkQuestion.svelte`.

| Command | Does |
|---|---|
| `git_chat_repository` (`session`) | the ID of the repository that is the folder of this project chat, or why there is none |
| `git_repository_chat` (`repository`) | `{ session, pick }`: the chat used last in its folder, or null, and the [`FolderPick`](rook-chat.md#sessions-and-folders) to start one |
| `git_model_works` (`repository`) | whether an answer is being written or waits at a card in its folder, above it or below it |

None of them changes anything.

- **From a project chat**, the Git button in the header opens the page on its repository,
  on the other host if the current one doesn't list it. If the folder is missing, leads
  elsewhere now, or is no repository Rook lists, the chat says so and stays. The chat's
  folder and mode are not touched.
- **From a Home chat**, the page opens on no repository. The one used last is offered
  as a button and is not chosen.
- **From the page**, "Chat about this repository" opens the chat used last in its folder,
  or starts one there, by the same ways as the sessions panel. A repository that is neither
  directly in the projects folder nor a chat's worktree has no chat. A model can change
  files but not commit them.

**The warning.** A model counts as at work if an answer is being written or waits at a
card in the same folder, a folder above it or one below it. A Home chat is above every
repository. Rook compares real paths: each answer's folder is the one its engine got.
The actions are commit, amend, undo, discard, putting changes aside, restoring a stash,
switching, making and deleting a branch, pull, and the steps of a merge that keep a
version, abort or finish it. Where an action already asks, the question has the warning.
Where it asks nothing, a question comes only while a model works; it starts on Cancel and
Enter never confirms it. The warning goes and comes by itself. At the yes Rook looks
again, and a warning that was not there before keeps the question open. It is no lock: a
model can still begin between that look and the action. If Rook can't tell, it says so
and asks.

Not warned: fetch, push and force-push, merging or opening a pull request, deleting a
stash, staging, and marking a file as settled when Git has no doubt, as none of these
changes files or a branch here.

**Engines.** No Git action is a tool of any engine: the real one has `read` and `write`
only. The page's tokens and a chat's cards are apart, so a yes to one is never a yes to
the other. That an engine can't write a repository's Git directory is tested by
`engines/gate.rs` (`the_gate_holds_for_an_engine_that_keeps_to_rooks_answers` and
`the_gate_fails_when_rook_allows_what_it_must_not`) and `sandbox/tests/guards.rs`
(`a_git_directory_takes_one_mount_and_nothing_in_it_can_be_written`).

**Not tested:** the page in a real window or with a screen reader, and the real engine.
An answer that was just stopped no longer counts, although its engine may take a moment
to end.

## The Changes view (G13)

The view lists the changed files, shows both sides of the chosen one, stages and
unstages by file, part (hunk) or line, commits, and amends or undoes the last commit
(G16, at the end). The page is in
`rook/app/src/lib/git/changes/`, its commands in `src-tauri/src/git/changes.rs`. Its
keys are in `rook/app/src/lib/shell/interaction.md`. In a
narrow window "Side by side" stays one column and says so. What an action did, or why
it was refused, stands under the diff. The list and the commit box are on the left, so
the box stays in view however long the open file is. A file's box is ticked when all of
it is staged, shows a dash when part of it is, and is empty when none is.

### Commands

| Command | Does |
|---|---|
| `git_changes_open` | watches this repository instead of the one before; returns a number for `git_changes_close` |
| `git_changes_close` | ends the watching, unless another view has opened since |
| `git_changes_refresh` | asks the watch to tell the page, when the window gets the focus |
| `git_changes_look` | the whole `Status`, what would be committed or why nothing can be, whether this is the default branch, and the last commit |
| `git_changes_file` | both sides of one file, found by its ID in a new status; null if it has no changes any more |
| `git_changes_leftovers` | the files Rook seems to have left, in ignored folders too; null while a change by Rook runs |
| `git_changes_stage` | stages or unstages the file, a hunk or lines |
| `git_changes_stage_all` | stages every file of a look, and returns those it left out |
| `git_commit`, `git_commit_stop` | commits what a look showed as staged; asks that commit, or an amend, to stop |
| `git_amend_ask`, `git_amend`, `git_undo_ask`, `git_undo` | amend and undo the last commit (G16) |

None contacts a server itself. A commit or amend runs the owner's hooks, which may.

The event `rook://git-changes` holds the repository's ID and means "look again". It
also comes after each action, whether it worked or not.

**Only what was shown.** The backend keeps the last look and the last file it sent,
each under a number. An action names that number, so the page can't ask for anything
it wasn't shown, and the checks of G4 then compare it with what is there. Another
number is refused, and the page looks again. The same content keeps its number.

**Staged by something else.** An agent's `git add` changes what Commit would take. The
page compares `to_commit.staged`, which stands for all staged content, in every look. If
it changed without one of the page's own actions, a note beside Commit says so until a
commit is made, the owner presses "I have looked", or a look finds nothing staged. Staging
more doesn't clear it, since that is no sign that the owner saw it. If it changes again
before the owner has looked, the note says so and counts. The note says "probably", because the page can't
always tell: after a look that failed it calls its own staging a change too, rather than
hide one. The page looks once before each action, so that an earlier `git add` isn't
taken for its own. One that comes while a staging or commit of Rook runs is not told
apart, nor one that comes before the first look that works after it; that look can be
late if the owner has left the view. A file that is newly staged by it shows in the list and in the count beside
Commit. New content of a file that was already staged shows nowhere, unless that file is
open.

**One action at a time.** Stage and Unstage of files in the list wait for their turn.
Lines, parts, "Stage file" and "Stage all" depend on what is on the page, so while
another action runs they do nothing and say so. What still waits when the owner leaves
the view is not done. The second click of a double click and Enter held down do nothing,
since the button may mean something else by then. Stage beside a file opens it. If lines
were marked in the file that was open, their marks are gone then, and the page says so.

**Stage all** takes only files in the list. While a search hides some of them the button
is not there, and a search typed before it has begun stops it: the owner would stage
files that are not in front of them. A long list shows 200 files at a time, and the
button then says how many it takes. That number can be a little high, since only the
backend knows Rook's leftover files; the message afterwards has the right one. It refuses if the open file isn't as it was
shown; of the others only the names were shown. It leaves out files in conflict,
repositories Git doesn't know yet, and every name for which `replace::is_leftover` is
true, and the page names them. If the list is cut off and more files are staged than
it shows, Commit is off with that reason.

**The default branch** is worked out without a server: from `refs/remotes/*/HEAD`,
which a clone notes, or else `main` and `master`. It is only a note beside the button.

**Closing Rook** stops a commit or amend under way and waits up to 15 seconds, so that no
`index.lock` stays (`Changes::shut`). A Rook that is killed can't do that. Logging out, or
`SIGTERM`, probably skips it too: `shut` runs on Tauri's exit event, and nothing here
turns that signal into one. This has not been tried.

### What lives outside the view

The title and description, the new message of an amend, a commit, amend or undo under way,
how the last one ended, what was last seen staged and the note about it are kept by repository ID (`commit.svelte.ts`), because the view goes away with every other
repository or host and with a look that fails. They are gone when Rook closes. A message is
emptied only once its commit is made.

### For the next issues

- `git_changes_look` sends `upstream` with ahead and behind. That is the distance to the
  upstream, which can be another branch than the one Rook pulls and pushes. For those,
  `git_sync_look` (G14, below) has the step.
- **#112:** discard is built, away from the tick box that stages (a right-click menu on a
  file, and buttons in the diff). The list of files Rook seems to have left is in one closed
  line below the changed files.
- **#117:** the message at the bottom of the page is drawn over what is behind it. A
  control reached with Tab must not end up under it, or the owner can't see where the
  focus is. `scroll-padding-bottom` on the part that scrolls, as high as the message, is
  one way.

**Not tested:** the page in a real window, in WebKitGTK or with a screen reader, and so
also whether it counts a double click as one when the button changes in between; real hooks such as `pre-commit`; how fast a list of thousands of files is; closing the real
window during a commit.

## The branch menu and the sync control (G14)

Above the views of the Git page: a menu to search, switch, create and delete branches,
and one control that shows the one next step between this branch and the chosen host. The
page is in `rook/app/src/lib/git/sync/`, its commands in `src-tauri/src/git/exchange.rs`.
Its keys are in `rook/app/src/lib/shell/interaction.md`. #117 gives it its design.

### Commands

All take the repository's ID. Branches go by the hex ID of their name. No command takes
an address, a path or the name of a remote.

| Command | Does | Contacts |
|---|---|---|
| `git_sync_look` | the branch, the next step, the last fetch, whether a force-push may be offered, what waits for `promote`, and what runs | nothing |
| `git_sync_fetch`, `git_sync_pull`, `git_sync_push` | as in G6 | the host; before a push, and before a pull from GitHub, also Forgejo |
| `git_sync_ask_pull` | the question before a pull from GitHub while Forgejo gives no answer | nothing |
| `git_sync_ask_force`, `git_sync_force_push` | the question, and the force-push with its token | the host |
| `git_sync_stop` | asks the one that runs in this repository to stop | nothing |
| `git_branches`, `git_branch_switch` | as in G5 | nothing |
| `git_branch_create` | makes a branch and switches to it | nothing |
| `git_branch_ask_delete`, `git_branch_delete` | the question, and the deletion with its token | the remotes, for up to 20 seconds, for the question |
| `git_branch_stop` | stops that question to the remotes | nothing |
| `git_worktree_ask_remove`, `git_worktree_remove` | the question, and the removal of a chat's worktree with its token (G5) | nothing |
| `git_is_pushing`, `git_close_rook` | whether a push runs in any repository; closes the window without asking (`closing.rs`) | nothing |

The event `rook://git-sync` tells of progress, and has `doing: null` at the end.
`rook://git-closing` tells the page to ask before Rook closes, during a push or while the
pull requests (G11) send something.

**A pull and a push are for what the button showed.** The look gives the branch and its
newest commit, and the page sends both back, also after a question. The backend compares
them while it holds the repository's lock, before it pushes or changes a file. A push
compares them again when the push rule has answered, because that can mean waiting for
Forgejo. If the owner switched or committed in between, in a terminal for example, nothing is
pushed or pulled (`SyncError::NotAsShown`) and the page shows the new step. Rook's lock does
not stop a terminal, so one gap stays: a commit made after that second look and before Git
has read the branch goes out with the push. A force-push has no such gap, as it names the
commit.

The control only listens to `rook://git-changes`. It never opens or closes the watch
behind that event, because there is only one and it belongs to the Changes or the History
view that opened it. So with no such view open, the control looks again only when the
window gets the focus and after its own actions.

After every action, also a refused one, the backend itself makes that watch tell the page
(`Exchange::refresh_view`), so that the open view shows the new state. The watch would not
always notice: it compares `git status`, and that stays the same when a fetch brings only
other branches, or after a push if the branch follows another one than the pushed one.

### The next step

`next_step` in `exchange.rs` works it out, and the page only shows it. No count is shown
before Rook has fetched since it started, nor after a push that was refused or cut off,
because it could be wrong. The step is then "fetch". The page fetches once by itself when
it opens a repository or changes the host, except while it shows why a pull or push failed
after the owner had left, which that fetch would clear; offline it says so and waits for the
owner. A
fetch counts only for the remote's name and address at that time.

The counts compare with one branch: the one of the same name on the chosen host. That is
where a push goes. The History view compares with all branches there (G15), so its number
can be smaller. The words name the branch ("the branch topic on Forgejo"), so that the two
numbers don't seem to contradict each other.

- **Not finished:** a merge, rebase or the like that is half done comes before every other
  step. Only a fetch is offered then.
- **Not allowed:** where the push button would be, the push rule's reason stands.
- **Both sides have new commits:** `Diverged.svelte` explains it and offers to merge the
  server's branch into yours, which opens the merge dialog (G18) with that branch chosen.
  The look names the branch in `theirs`. If the push rule says no, its reason stands there too.
  If it says yes, a normal push is a second button, with the words that the server will
  most likely refuse it. That is the way to a force-push after a pushed commit was amended.
- **GitHub's copy of a Forgejo-first repository** is only compared: nothing is pulled from
  it or pushed to it. A fetch there gets both hosts, or only GitHub in a copy that has no
  remote for Forgejo yet. The control counts the commits of
  the default branch that wait, and shows the `promote` command to copy, without a server
  name. It takes the repository's name, without its owner, from its address on Forgejo, and
  shows no command if that has characters a shell could read otherwise. With Forgejo chosen
  the command is folded under the count, so that the view below stays in sight.

### Force-push

It is offered only while the commit and branch are those of a normal push that the server
refused, for the same remote name and address, and after a fetch, so that the owner sees how
many commits it would remove. For the default branch, or a remote that pushes elsewhere
than it fetches from, the page says why it isn't offered, and the normal push stays. If the
server did not say which branch is its default, Rook asks it again before the question, and
refuses there if it still doesn't. The question starts on Cancel. If anything changed, the
backend refuses the token and the page asks again with the new facts.

A changed remote is not asked about again. A yes counts only while the remote has the name it
had when the server refused the push, and fetches from the same address. In an address of the
form `scheme://user@server/path`, the user name and the password are not compared, and neither
is anything after a `?`, because Rook keeps the address only with these masked. In the short
form `user@server:path` the user name is compared. The backend checks this when the yes comes. Before
it asks the server for its default branch, it reads the remote again and refuses if anything
in it has changed since. Git starts only if the push rule then reads the same push addresses,
and Git is told to use exactly those. If one of these checks fails, nothing is replaced, and
the page says to push normally first.

### Running and stopping

In a repository one fetch, pull or push runs at a time, and one action on branches. A
switch, creating and deleting can't be stopped, because a stop could leave files half
changed. The same goes for a pull once its fetch is done: `Working::begin_files` either
finds a stop that came before and ends the pull there, or takes Stop away. Closing Rook
stops the others and waits up to 15 seconds for all of them, so that Git removes its locks
(`Exchange::shut`). As for a commit (G13), a killed Rook can't.

### What came of an action

The control is made anew for each page, repository and host, and a push can fail minutes
after the owner left it. So results are kept outside the control, for each repository and
host (`outcomes` in `sync.svelte.ts`). What a control has shown is dropped when it closes,
so only a result that came after that is shown the next time, and it names the branch it is
about. An answer that needs a question then (Forgejo gave none before a pull, the server
changed before a force-push, or the GitHub-only question) becomes a plain message: nothing
was done, press the button again. Closing Rook loses all of this.

### Closing during a push or with unsaved text

The owner decided that this always asks, every time. A push that is stopped may have
arrived or not, and only a later fetch shows which. The same question comes while a pull
request is being merged or opened (G11), where closing loses the host's answer, and while
the editor holds unsaved text, where closing loses that text.

- `closing::ask_first` holds back the window's own close request while a push runs in any
  repository, a merge or an opening is being sent, or the editor's unsaved count is not
  zero, and `ClosingQuestion.svelte` asks. It starts on "Keep Rook open". With unsaved text
  it says how many files have text that isn't saved and that closing loses it, and its yes
  is "Close and lose the changes"; with a push or pull request too, both reasons are in
  one question. A yes closes the window, and `Exchange::shut` then stops the push as
  always. A merge or an opening is not called back: the host may still do it.
- The page sends its unsaved count with `editor_unsaved` when it changes and once at its
  start, so a reload does not leave an old number behind.
- If the last reason ends while the question is open, the question says so and stays.
  Rook never closes by itself. This includes saving the last unsaved file while asked.
- A signal still ends Rook at once, with no question. A logout that first asks windows to
  close gets the question on the screen instead of a closed window, and then goes on when
  its own wait is over. Rook adds nothing to that wait.
- A page that has crashed can't ask, and must not keep the window open until the push ends
  or the text is saved. The page calls `git_is_pushing` and `git_pull_sending` on every
  closing event; the first shows that it works. If it has not done so, a close request that
  comes at least 2 seconds after the first unanswered one closes the window, and a push is
  stopped as always. So with a dead page the owner presses the close button a second time.
  A page that works still asks every time.

### Other decisions of the owner

- **Creating a branch also switches to it.** If the switch is refused, the branch exists
  and the owner stays where they are. The page says both, beside the form, and ends with
  how to switch later.
- **A GitHub-only repository may be pulled while Forgejo gives no answer, after a yes each
  time.** Rook asks Forgejo again before every pull from GitHub. Without an answer, Rook
  knows that a repository is only on GitHub if the owner confirmed that before, for the
  addresses it has now (`Rule::is_confirmed`). Then the pull needs the token of
  `git_sync_ask_pull`, which works once and only for the branch and commit that were shown.
  Without that confirmation the pull is refused until Forgejo answers, whatever the token.
  If Forgejo has the repository after all, the pull is refused too.

### For the next issues

- **#112** adds putting changes aside to `SwitchRefused.svelte`, for a switch and a pull.
- The pull requests (G11) use `git/Question.svelte`, the dialog of every question here, too;
  make a new one for each question.
- `git/focus.ts` has what the views share for buttons that change when pressed.

**Not tested:** a real server; the page in a real window or with a screen reader; copying
to the clipboard in WebKitGTK; closing the real window or a real logout during a push; a
switch or pull that is still replacing files after 15 seconds at the close.

## Reading pull requests and checks (G10)

A pull request asks for a branch to be merged on a server; checks are the automatic
tests that run on it. `git/forge.rs` reads both, and the list of repositories, from
Forgejo and from GitHub in one form, so nothing above it has to know the difference.
Its only commands so far are those of G11, below. All calls wait, so make them on a
worker thread (`screen::off_main`). Nothing is stored: each call asks the host anew.

`Forge::new(git, side, within)` is one host for one job, with a shared time limit and
cancel:

| Call | Gives |
|---|---|
| `connection` | whether the host can be asked now, or why not and what the owner does next |
| `repositories` | every repository the host lists for this account, with its clone addresses |
| `pulls` | the open pull requests, or the newest closed ones |
| `pull` | one pull request; only here does GitHub say whether it can be merged |
| `commits` | its commits, the newest first; the page of a pull request (G11) shows them |
| `checks` | the checks of exactly one commit, and all of them in one word |
| `merging` | which merge methods the repository allows, and its default branch |

### Reading, and no token

- Every read goes through `host_api::get`, as `forgejo-api GET <path>` and
  `gh api --hostname github.com --method GET <path>`. The caller gives only the path.
  `Question` (`forge/question.rs`) lists every path a `Forge` reads. The one other
  caller is `forgejo::ask`, which reads the names of the repositories for the push rule.
  Writes have a way of their own (G11).
- A path holds only fixed text, numbers, a `CommitId` (a whole ID) and a `RepoName`
  (letters, digits, `-`, `_` and `.`). A `RepoName` comes from the address of a remote
  (`RepoName::of`) or from the host's list of repositories, never from a title or a branch.
- The programs keep the sign-ins. Rook never asks for a token, opens their files or starts
  a sign-in. Their error text passes through `redact`. An inherited `GH_DEBUG`,
  `SHELLOPTS` or `BASH_ENV` never reaches them: with the last two, Bash's `xtrace` could
  write out the token inside `forgejo-api`. `gh` also gets no question to ask, no update
  check and no usage data to send. `ssh -G` gets none of these settings, because its
  answer must be that of the `ssh` Git starts.

GitHub is asked through `gh api` and not `gh pr list`: its answers have nearly the same
form as Forgejo's, name the exact commit, and let Rook see where a list ends.

### What it says when it does not know

- **A list** is read until a page is empty, since a server may give fewer items than asked
  for. After 40 pages (2 for closed pull requests) Rook stops, and `whole` is false. It is
  also false if the host counts more than it lists, and for 250 commits on GitHub, which
  never lists more. If a page fails, the whole list does. A pull request that is closed
  while Rook reads can push another one out of the list; the next read has it.
- **Checks.** `NoneReported` means just that: they may not have started, may wait for
  someone's approval on GitHub, or may not exist. `Unknown` means that not all were read
  and those that were don't settle it. One failure makes it `Failed`, even while others
  run. Cancelled, timed out, stale, "action required" and Forgejo's `warning` count as
  failed; `neutral` counts as skipped. `Check::word` has the host's own word. A word Rook
  does not know is an error.
- **`mergeable`** is what the host said at that moment. Forgejo also says no while it is
  still working it out, and for a draft.
- **Errors** have the kinds of `Trouble`, and say what to do next. `host_api` decides the
  kind by how the program ended and by the HTTP status as a number. GitHub's 403 is
  `BadAnswer`, not "not signed in": it is mostly a limit on requests. A 404 for a
  repository also means "not visible to this account"; a 404 for the connection or the
  list of repositories means that the address may be wrong. GitHub's 422 for checks means
  that it has no such commit. `NotInstalled` is every program that can't be run, and
  `Stopped` the owner's own cancel, which gets no advice. A stop says nothing about
  Forgejo, so `Rule::refresh` keeps what it knew before.

### The commit

`Pull::head` is the exact commit a pull request was at, and `Checks::commit` the one that
was asked about. Checks that name another commit are refused. `commits` reads the pull
request again after its list, and fails if the head is no longer the one it was given. It
also fails if a whole list lacks that head, since Forgejo's list can lag behind it.
A closed one can lack its head; an open one can't.

### Texts from others

Titles, descriptions, and names of branches, people and checks are `Text`: cut to a limit,
which `cut` says, and with control characters and those that reorder text written as
escapes. So a branch in a `Text` is for showing. It must not become an argument.

### For the next issues

- **Cloning (G7, below):** `Repository::ssh` and `https` are only there if they lead to that
  very repository on that side of the switcher. For Forgejo, "that side" only means "not
  GitHub". `RepoName::name` is the name without the owner.
- **The pull request page (G11):** `git/forge/view.rs` gives the first fetch address of
  the side's remote to `RepoName::of`. The checks of each pull request are a call of their
  own, and on GitHub that is two to four runs of `gh`; the page loads them after the list.
  "The pull request changed meanwhile" and "does not hold the newest one yet", from
  `commits`, mean "load the pull request again". They are no problem of the host, although
  their kind is `BadAnswer`, so the page shows them in words and not in
  `HostProblem.svelte`.

**Not tested:** the real `gh` against the real GitHub. `gh`'s options and exit codes are
from its own help. In review, the forms of the answers were compared with public answers
of GitHub and Codeberg (a Forgejo) and with official sources, and they match. Still a
guess are `gh`'s exact error texts and what the hosts answer only to a signed-in account.
Also not tested: `gh` with its sign-in in the keyring when Rook is started from the
desktop, where a locked keyring might open a window to unlock it; a repository that was
renamed on its host.

## The History view (G15)

The view lists the commits of what is checked out, marks those that are not pushed, and
shows the message, files and diffs of a chosen one. It only reads, and contacts no
server. The page is in `rook/app/src/lib/git/history/`, its commands in
`src-tauri/src/git/history.rs`, and the reading itself is `log.rs` (G5). Diffs use the
Changes view's `DiffFrame.svelte` and `DiffLines.svelte`. #117 gives it its design.

| Command | Does |
|---|---|
| `git_history_look` | the branch, its newest 100 commits, and what is not pushed; no commits if there are none |
| `git_history_page` | the next 100 commits of the look with this number, after those the page has |
| `git_history_commit` | one commit: the message, who and when, and its files |
| `git_history_diff` | what that commit changed in one of its files; null if Git finds nothing |

**Not pushed** means: in none of the chosen host's branches, as this copy last saw them,
at the last fetch or push (`rev-list HEAD --not --remotes=<remote>`). If none of them has
the current branch's name, the page says that Rook has seen no such branch. If there is
nothing to compare with, nothing is marked and the page says why: no remote for that
host, Forgejo never reached, no branch seen yet, or another address at Rook's last fetch,
because the known branches may then be another server's. With merges the commits that are
not pushed need not be the newest ones, so Git lists them by ID. At most 10,000 are
marked, and the page says when there are more. An opened commit carries its own mark,
because the list can have begun again without it. For a host that Rook may not push to,
the page says "not on GitHub" instead, so that no word suggests a push.

**Only what was shown.** The page sends a commit's ID and a file's ID back, and the
backend takes only those it has sent for that repository and host since Rook started. A
look has a number and a fixed newest commit, so pages fit together while new commits are
made. The same content keeps its number. A page of an older look is refused, and the
view looks again.

**Choices.** Decided for #109:

- *Compare with all known branches of the chosen host, and not only with the one of the
  same name.* After `origin/main` was merged into a branch, that one lacks the commits of
  `main`, although they are on the server. So the number here can be smaller than the one
  of the sync control (#108), which counts what the branch of the same name lacks. The
  upstream is not used, because it can be another host's.
- *A changed history starts at the top and says so.* The new commits would else be out of
  sight. If the list had the keyboard focus, the focus goes to the first row with it; focus
  elsewhere stays. If only marks, tags or server branches have changed, it is the same
  history: the
  loaded pages are read again for their marks and stay, and nothing is announced.

**When it looks again.** The view uses the watch of the Changes view: `git_changes_open`,
`git_changes_close`, `git_changes_refresh` and the event `rook://git-changes`. Both views
get it from the class `Watched` in `lib/git/watched.svelte.ts`. If the
history has changed, the list begins again at its newest commit and the page says so. An
open commit stays if it is certainly still part of the history, and else is closed.

**Late answers.** Every answer is compared with what is chosen by then: the look's number
for a page, the commit for its details, the commit and the file for a diff. Another
repository or host gets a new view (G12).

**Copying the identifier** uses the web page's own clipboard call. If that is refused, the
identifier is marked and the page says to press Ctrl+C.

**For the next issues**

- What stands beside a view, like the sync control (G14), must not make a second `Watched`:
  the backend has only one watch, and a second `git_changes_open` replaces the first one
  together with its look and its open file. A new action on the repository has to make the
  watch tell the page, as `Exchange::refresh_view` does, or the marks can stay old.
- **#111:** Undo and Amend belong to the Changes view. The history has no actions.
- **#117:** the rows out of sight are not laid out (`content-visibility`). Keep that, or
  a history of thousands of loaded commits scrolls badly.

**Limits.** Each page makes Git walk past all newer commits, so far-back pages of a very
long history take longer, and so does reading many loaded pages again after a push. A
branch or tag that was moved on an older page shows only when something else changes the
look.

What this copy knows of a server can be old, and Rook's fetch keeps branches that were
deleted there. A commit that only such a branch has counts as pushed. The same goes for a
remote whose address was changed: Rook notices that by the address of its own last fetch,
so not if only a clone or a terminal has fetched, and no more after Rook's next fetch, although
branches of the old server can remain. `git fetch --prune` in a terminal removes them.

**Not tested:** the page in a real window, in WebKitGTK or with a screen reader, and so
also the clipboard and how smoothly thousands of rows scroll; a shallow or partial clone
through these commands; more than 10,000 commits that are not pushed.

## The merge view (G18)

Below the sync control (G14), the Git page offers "Merge a branch…", or shows the merge
that is half finished. `Diverged.svelte` opens the same dialog with the server's branch
chosen. The page is in `rook/app/src/lib/git/merge/`, its commands in
`src-tauri/src/git/merging.rs`; the merging itself is G9. Why: a wrong choice in a merge
can lose work, so everything is shown before it starts, and each choice that throws
something away asks first.

| Command | Does |
|---|---|
| `git_merge_state` | what is half finished, and, once nothing is in conflict, the number of the commit that finishes it |
| `git_merge_look` | what merging a branch would do, and the newest 20 commits that come in |
| `git_merge_ask`, `git_merge_start` | the question before a merge into the default branch, and the merge that was looked at |
| `git_merge_ask_keep`, `git_merge_keep` | the question, and keeping one side of a file |
| `git_merge_open` | opens a file in conflict in the owner's editor |
| `git_merge_settle` | marks a file as settled, or answers with the doubt that needs a yes |
| `git_merge_ask_abort`, `git_merge_abort` | the question, if anything could be lost, and the abort |
| `git_merge_ask_finish`, `git_merge_finish` | the question before finishing a merge into the default branch that Rook did not begin, and the commit |

The look at a merge and its start can contact a server, which may be asked for the default
branch. So can the two finish commands, for a merge that Rook did not begin.

**Only what was shown.** The page never says what is to be merged or committed. A look, a
doubt and the commit that finishes a merge stay in the backend, and the page gets a number
that is good only for that repository and only while it is the newest. Every step on a
file, and an abort, also carries the two commits of the merge on screen (`Sides`), and
finishing carries the number of the commit that was looked at, so a step meant for one
merge is never done to the next, for example after the first was ended in a terminal. The
questions are G9's, with their one-use tokens. If any of this no longer holds, the step is
refused, the page says that something changed, and it looks again.

A start that is refused because it needs a new yes is never tried again with the same look,
whose facts are old. The dialog opens again on the same branch, says that nothing was merged
and why, and looks again. Any other refusal is only shown. A refused finish asks again only
while the merge is still between the same two commits, so that a message never goes on
another merge.

**The questions.** They start on Cancel. In the merge view's questions Enter never says
yes, also with the focus on the yes button: Space or a click does. That covers the default
branch, at the start and at the finish of a merge begun elsewhere, keeping one side, a
doubt about a settled file, and every abort that asks. An abort of a merge that Rook began
and nobody has touched needs no question (G9).

**Choosing the branch.** Stepping through the list with the keyboard looks at none of the
branches on the way, because a look can ask a server. Enter or leaving the list does.

**By hand.** The page says how: at every place with marker lines, edit and delete them,
then save and mark as settled. It names each side's lines by their position between the
markers, because the names Git writes there differ with how the merge was begun.

**Half finished.** The line of the sync control says what is half finished, that Rook
doesn't pull, push or merge meanwhile, and the way out. The merge view repeats none of it,
and has its own line only where the sync control gives another reason.

**One at a time.** In a repository one step of a merge runs at a time. Closing Rook stops
a merge and its commit, lets a file that is being swapped finish, and waits up to 15
seconds. The merge stays under way and is shown when the repository is next opened.

**The message.** It starts as Git's. What the owner changes is kept while they look at
something else, and lost when Rook closes.

**Engines** have no way to these commands: they are called by Rook's own window only.

**Not tested:** the page in a real window, in WebKitGTK or with a screen reader, where
Enter and Space may act otherwise than in the tests; closing Rook while a merge step runs;
a real server; a merge in a repository of the size of a real project.

## The clone dialog (G7)

Without it, a repository reaches `~/Documents/Projects` only through a terminal. The
dialog opens from the repository switcher and from the page that has no repository. The
page is `rook/app/src/lib/git/clone/`, the cloning is `src-tauri/src/git/clone.rs` and its
commands are in `clone/commands.rs`.

### Commands

The page never names a path or an address. It names a repository by the number of what it
was shown, and that number is good only while it is the newest.

| Command | What it does |
|---|---|
| `git_clone_list(host)` | The host's repositories (G10), each with `here`: the ID of the repository on this PC that is this one. Or `problem`, for that host alone. |
| `git_clone_choose(host, list, index)` | What can be done with one: up to two offers, Forgejo's first. It is refused if another choice was asked for before it was answered, so a late answer leaves the newer offer good. |
| `git_clone_start(number, host, attempt)` | Clones the offer of `host`, and returns the new repository's ID and whether it has submodules. |
| `git_clone_stop(attempt)` | Stops that clone, also one whose start has not arrived yet. |

The event `rook://git-clone` carries the progress, as `rook://git-sync` does.

- **The address** is the host's own, from the list (G10): SSH for Forgejo, and for GitHub
  what `gh config get git_protocol` says, HTTPS unless it says `ssh`. It must be SSH, or
  for GitHub also HTTPS, in printable ASCII, with no sign-in in an HTTPS address and no
  part that starts with `-`. A GitHub address must name GitHub. For Forgejo, Rook only
  checks that it does not name GitHub.
- **The folder** is the repository's name without the owner: letters, digits, `-`, `_`
  and `.`, not starting with `-`, and not `.`, `..` or `.git`. Nor is it `.cargo`,
  `.claude`, `.hg`, `.mise`, `.mvn`, `.venv` or `node_modules`, in any case of letters:
  Cargo, Claude Code, Mercurial, mise, Maven, uv and Node look for these in the folders above
  the one they work in, so such a repository would act on every project beside it. Other
  names with a dot are allowed, such as `.github`. That includes `.config`, `.jj` and
  `.svn`, although some tools read these from the folders above too.
- **Already on this PC** means that a remote of a listed repository (G12) leads to this one
  on this host. A folder that only has the same name does not count.
- **Forgejo first.** For a GitHub repository, Rook asks Forgejo for its list too. One of the
  same name, whoever owns it, is offered first, as the push rule matches them (G2). If
  Forgejo can't be asked, or has more than Rook read, the dialog says that it can't tell.
  Choosing is not writing: what may be written to stays G2's rule alone.
- A clone gets one remote, `origin`, on the host it came from.

### Nothing existing is touched

A name that anything has is refused, also a file, an empty folder and a link that leads
nowhere. Rook then clones into a folder of its own, `~/Documents/Projects/.rook-clone-…`,
with 128 random bits in its name, and moves the finished clone to its name with a rename
that replaces nothing (`RENAME_NOREPLACE`), so something that appeared meanwhile stays as
it is.

After a failure or a stop, Rook removes its own folder only. It holds that folder open from
the moment it made it, and removes what is at the name only if that is still the very same
folder (device and file number) and no link, and it follows no link in it. Otherwise it
leaves it and says so, as it does when removing fails. If nothing has the name any more,
Rook says that it can't find its unfinished folder. A program of the owner's that swaps the
folder between that check and the removal is not guarded against. The owner allowed this
recursive delete; `tests/no-wide-kills` lists it.

If Rook or the PC dies during a clone, nothing removes the folder: a
`.rook-clone-` folder, with 32 hex digits after the dash, stays in `~/Documents/Projects`.
It is hidden, and it holds only that unfinished clone, so it can be deleted by hand once no
clone is running. Rook does not list it as a repository, because it has no `.git` of its
own, and a later clone leaves it alone.

### Nothing cloned runs

- Git runs the clone with `core.hooksPath=/dev/null` and with hooks from the config turned
  off for the events a clone has. Without that, a relative `core.hooksPath` of the owner's
  would run scripts from the files just cloned.
- Submodules are not fetched (`--no-recurse-submodules`). The dialog says that they exist.
- No password question can hang it (G1).
- Filters that the owner's own settings name, such as Git LFS, run on the checkout, as in a
  terminal. A repository's `.gitattributes` can only pick among those. Its `.lfsconfig` can
  make Git LFS download from another server.
- What is cloned can still hold code that does harm when the owner or an engine runs it.

### Stopping

Closing the dialog stops the clone, and so do Escape, “Stop the clone”, leaving the Git
page, a reload and closing Rook. There is no clone in the background. After Escape or the
button the dialog stays, to say how it ended. One clone runs at a time, for at most an
hour.

A page that loads again, after a reload or a crash, has forgotten the clone, so Rook stops
it when the load starts, and drops what that page was offered: a start that was still on
its way is refused as out of date. A page that crashed and never loads again is not noticed:
that clone runs until it ends, its hour is up or Rook closes.

**Not tested:** a real Forgejo or GitHub, a real `gh`, a clone over HTTPS and its
credential helper, Git LFS, a full disk, a repository of the size of a real project, and
the dialog in a real window, in WebKitGTK, in a narrow one or with a screen reader.

## Opening and merging pull requests (G11)

A merge changes the target branch for everyone, and on a default branch it may start a
deployment. So Rook merges only what the owner was just shown, and never tries a change
on a host twice. `git/forge/commands.rs` decides, `git/forge/write.rs` sends. What the
page only reads is in `git/forge/view.rs`, and `git/forge/browser.rs` opens a link.

### Commands

`repository` is the repository's ID and `host` is `forgejo` or `github`, as elsewhere.

| Command | Takes | Gives |
|---|---|---|
| `git_pull_open` | `repository`, `host`, `wanted`: `{branch, commit, target, title, description}`; `branch` and `commit` as the sync control shows them, `target` the `name.id` of a remote branch of that host from `git_branches` | `{state: "opened", pull}`, `{state: "existing", pull}` when one is open for the branch, or `{state: "unknown", message}` |
| `git_pull_merge_ask` | `repository`, `host`, `number`, `method` or null | the question: `{pull, into_default, methods, method, checks, deletes_branch, description, token}` |
| `git_pull_merge` | `repository`, `host`, `number`, `method`, `token` | `{state: "merged", message}` or `{state: "unknown", message}` |

An error means that nothing was written. Its `kind` is `refused` (the push rule),
`confirm_github_only`, `ask_again` (ask a new question), `not_pushed` (the server's branch
is not at the commit here) or `other`.

A `method` is `merge`, `squash`, `rebase`, `rebase_merge` or `fast_forward`; only those
the repository allows are offered. Without one, the question takes the only allowed one,
or squash on Forgejo. Otherwise `method` and `token` come back null: let the owner choose
and ask again.

These only read a host, or nothing at all:

| Command | Takes | Gives |
|---|---|---|
| `git_pull_list` | `repository`, `host` | `{open, closed}`, two lists of pull requests; the closed and merged ones are the newest only |
| `git_pull_show` | `repository`, `host`, `number` | `{pull, hurdle, commits, commits_problem, checks, checks_problem}`; `hurdle` is why Rook would not merge it as it is |
| `git_pull_checks` | `repository`, `host`, `commit` | the checks of that commit |
| `git_pull_browse` | `url` | nothing; starts `omarchy-launch-browser` with the address |
| `git_pull_sending` | nothing | `"merge"`, `"opening"` or null: what closing Rook would cut off |

The first three give `{problem: {kind, why}}` when the host gives no answer, with the kinds
of G10. The event `rook://git-pulls` tells that an opening or a merge has ended.
`git_pull_browse` takes only `http` and `https` addresses in printable ASCII, with no user
name before the host and no backslash, since a link in a description is anyone's text. So
an international domain name is refused too; the page then says why and shows the address
to copy. Every `$` goes out as `%24`: the launcher may pass the address through
`systemd-run`, which would fill in `${NAME}` from the service manager's variables.

The browser is never a program of Rook's. `omarchy-launch-browser` hands the address to the
running browser, or starts one in a systemd unit of its own. Rook never signals the launcher,
so closing Rook leaves the browser as it is.

About the question:

- Only the newest merge question of a repository counts. Asking a new one, for any pull
  request or method, ends the one before it at once, also when the new one gets no token:
  the host could not be read, or no method is chosen yet.
- A token lasts five minutes. A yes that fails because the host can't be read does not use
  it up, but the page drops it after any error. It asks a new question by itself only after
  `ask_again`; after any other error the owner presses “Merge…” again.
- `description` is the question in lines, to show as it is; the title is the last one.
- Branch and check names are other people's text. The question quotes each, turns a run of
  space, also of characters that only look like space, into one, and cuts it after 100
  characters, so that a name can't read as Rook's own words.
- It names the first 10 checks of one kind and counts the rest ("and 20 more"). The dialog
  opens showing its top, with the focus on "Cancel".

### The page (`rook/app/src/lib/git/pulls/`)

- A host is asked when the view opens, on "Refresh", for the pull request the owner
  chooses, and after the owner's own opening or merge. Nothing is polled. After the list,
  the checks of the first 20 open ones are read, one after the other and never two at
  once; another one's are read when it is chosen. Leaving the view or choosing another host
  ends the round after the call under way; after Refresh it ends once the new list has
  arrived.
- The branch and whether it can have a pull request come from `git_sync_look` and
  `git_branches`, which read only this PC. The page watches the repository as Changes and
  History do (`git_changes_open`), so a switch made in the branch control is noticed. A
  branch that is not pushed leads to the branch control (G14); the backend asks the server
  again at the opening.
- There is one draft, and it belongs to the branch its form was started on: it is not shown
  on another branch, and starting a form there discards the earlier text. "Cancel" clears
  it, and so does leaving the view.
- A description is shown as text: no HTML, no Markdown rendering, no image. A web address
  in it is a button that shows it whole.
- What came of an opening or a merge, and what is still on its way, is in a line that stays
  at the bottom of the window.
- After `ask_again` the page asks a new question, and never sends the old yes again. If
  that question can't be shown, because the owner has chosen another pull request or left
  the view, the reason why nothing was merged is shown instead. A refusal told after the
  owner has moved on names its pull request. After `unknown` the page offers only
  "Refresh", also after the owner has left and come back.
- While a merge question is being read, no opening is sent. While an opening or a merge is
  on its way, no other one is sent and no question is asked. The page says so where a press
  did nothing, and takes that line back once what it waited for has ended.
- A view that is opened while an earlier one's opening or merge is still on its way
  (`git_pull_sending`) offers no "Merge…" and no form until `rook://git-pulls` says that it
  has ended. Then it reads the host again. If `git_pull_sending` fails, the page says that
  it can't tell.
- An `existing` pull request may go into another branch than the one chosen: the page
  names `pull.target`.
- `pull.mergeable` is worded as what the host reports, never as permission: only a
  question with a `token` leads to a merge.

### What a write needs

- **The push rule** (G2), asked in `Forge::send` at the write itself. It is also asked
  before a merge question is made and before an opening starts. The remote is read again
  in `Forge::send`: if it leads to another repository by then, nothing is sent.
- **One write at a time.** A second click waits, then sees what the first one did.
- **For an opening:** the current branch and commit are the ones shown, and the server
  answers `git ls-remote` with that commit for the branch. Rook never pushes here. If one
  is open from this branch, into any branch, it is shown instead. If there are too many
  open ones to check them all, nothing is opened.
- **For a merge:** a one-time token from a question, for every merge. It is bound to the
  host, repository, number, title, source and target branch, whether the target is the
  default branch, method, commit, every check and its state, and whether the host deletes
  the branch. All of it is read again at the yes, and a refusal names what changed.
- **A last look at the merge:** after the rule and the remote, `Forge::merge_pull` reads
  the pull request once more. If by then it is no longer open, its title, a branch or the
  commit differ, it is a draft, or GitHub no longer calls it mergeable, nothing is sent.
  The commit goes to the host too, so it refuses if the branch moves after that.

### What is sent

- Forgejo: `head_commit_id`, and `force_merge`, `merge_when_checks_succeed` and
  `delete_branch_after_merge` all `false`.
- GitHub: `sha` and `merge_method`. GitHub lets an administrator's merge go past a
  branch's protection, so Rook sends it only when GitHub calls the pull request `clean`,
  `unstable` or `has_hooks`. A repository set to delete merged branches does so by
  itself; the question says it.
- The body goes to the program's standard input, never into its arguments, which every
  program on this PC can read. Titles, descriptions and branch names are only ever values
  in that JSON.

### When the answer is lost

A timeout, a broken connection, HTTP 408 or a server error can come after the change was
made. Rook then asks the host what is there now and says that, or says that it does not
know. It does not send the change again. A refusal (another 3xx or 4xx status) is shown
with the host's reason, cut to 300 characters and with sign-ins taken out.

### What is not covered

- The host checks the commit, but nothing else. A target, title or state changed on the
  host between Rook's last look and the arrival of the merge goes unnoticed: that is
  about one round trip. Checks, the default branch and the repository's settings are not
  in the last look, so their window starts with the reads for the yes. On GitHub, a
  required check that fails later shows as `blocked` in the last look, once GitHub has
  worked that out.
- A branch's protection is what stops a merge that must not happen. It stops a GitHub
  administrator only when "Do not allow bypassing the above settings" is on.
- A GitHub account without push access is shown no merge methods, so it is told that
  merging needs that access.
- Closing Rook during an opening or a merge asks first (G14), but a yes does not call the
  request back: the program that sends it runs on by itself.

**Not tested:** the page in a real window or with a screen reader; the real browser
command; the real `forgejo-api` and `gh` against a real Forgejo and GitHub; the
tests use stand-ins. Forgejo's field names for merge methods match a real answer.
GitHub's, and how both hosts answer a refused or repeated request, have not been compared
with one. That GitHub says `blocked` also to an administrator who could override has not
been seen on a real repository.

## Amending and undoing the last commit (G16)

A commit that no server has is still the owner's alone, so it can be corrected. One that a
server has is not: replacing or removing it here would leave two histories that no longer
fit, and the only way out of that is a force-push. So Rook offers **Amend** (replace the
last commit with a corrected one) and **Undo** (take it off the branch and keep its
changes) only for a commit that this PC knows of on no server. The rules are in
`src-tauri/src/git/commit/last.rs`, and the page is `LastCommit.svelte` in the Changes view.

### When they are off

The view shows the last commit under the commit box, with the reason when they are off.

- **A server has it.** "Pushed" means here: a remote-tracking branch (`refs/remotes/…`,
  this PC's note of a branch on a server) of any remote contains the commit, also when that
  branch has gone further. Rook contacts no server for this.
- **It is a merge**, a commit with more than one parent. Neither is offered.
- **It is the first commit.** There is nothing to go back to. Neither is offered.
- **Something is half finished** (a merge, rebase, patch series, cherry-pick, revert or
  bisect) or a file is in conflict. A commit goes through during a bisect (G4); rewriting
  one does not.
- **Amend only:** a missing name or email address, which a commit needs too. Undo writes
  no commit and still works.
- **Amend only:** Git older than **2.54** (see below). The reason is shown with the commit,
  before anything is clicked, and Undo still works.

The backend decides all of it once and sends the page `off` and `amend_off`.

On no branch ("detached HEAD") both work, as committing does, and only `HEAD` moves. In a
linked worktree (`git worktree add`) they work on that worktree's branch and leave the
others alone. In a shallow clone the oldest commit counts as the first one, so neither is
offered there.

**What this PC can't know.** The commit can be on a server although Rook offers both: it
was pushed from another clone or PC, or to an address instead of a named remote; only a tag
with it was pushed; the remote was removed here since, which removes its remote-tracking
branches; the remote's settings put its branches elsewhere than `refs/remotes`; this clone
keeps no remote-tracking branch for that push (a bare clone with worktrees, or a
single-branch clone); a shallow fetch left out the history that shows it; or somebody
fetched it straight from this PC. The next normal push of the branch is then refused, or
the old commit stays on the server beside the new one. After a refused push, the sync
control does offer a force-push, once it has asked (see Force-push above). Fetch first if
you are not sure.

In a **submodule** (a repository inside another one), the outer repository records the
commit ID. After an amend or undo inside, it may still point at the old commit, which only
this PC has.

### What is checked at the click

Both ask first, with a one-time confirmation that is bound to the branch and the commit,
and for an amend also to what is staged and the new message. Under `index.lock`, which keeps
any other Git from staging, committing or switching, Rook then reads the branch, the commit,
the remote-tracking branches and the half-finished state again and refuses if anything
differs from what was shown. A yes also counts only for the look it was asked about: a file
that appears between the question and the yes makes the question out of date, once the page
has looked again.

`git reset --soft`, `git update-ref` and a few other commands move a branch without that
lock. So the move itself is a compare-and-swap: Git changes the branch only if it still
ends at the commit that was shown.

- **Undo** is `git update-ref <branch> <parent> <commit>`, where the third argument is
  Git's "only if it is still this".
- **Amend** is `git commit --amend`, so that hooks, signing and the author work as they
  do in a terminal. Git reads the branch itself there, after Rook's check. So Rook has Git
  run a **guard**: a `reference-transaction` hook, which Git asks before it moves a branch
  and obeys when it says no. It comes through the environment of that one call and refuses
  every branch move but the one from the shown commit on the shown branch. It also looks at
  the remote-tracking branches again at that moment, because hooks and signing take time:
  if one has the commit by now, or the look fails, it says no.

**Which Git the guard holds.** Git processes that your hooks start get the same environment,
and may still move branches. So the guard holds only the Git that Rook started: it reads
that Git's parent process in `/proc`. If the parent is Rook, the rules apply; if it is any
other process, the move passes; if it can't be read, the guard says no. A watcher or a dev
server that a hook leaves running is therefore never held.

The price: if Rook is killed in the middle of an amend, the Git it started loses its parent
and is no longer guarded. Git's own compare-and-swap is then all that protects the branch,
so it still moves only from the commit Git read, but that commit is no longer compared with
the one you saw, or with the remote-tracking branches.

The other design walked up the whole chain of parents to find Rook. It kept guarding such an
orphan, but it also refused every branch move of a program that outlived its hook, until
that program was restarted.

**The guard is tried first.** Git says nothing when it does not run a hook. So just before
the amend, Rook asks for a move that changes nothing (`git update-ref <branch> <commit>
<commit>`), which the guard must refuse. If Git lets it pass, nothing is amended and Rook
says so. That happens where a setting switches these hooks off
(`hook.reference-transaction.enabled`): Rook does not switch them back on, because that
would run hooks of yours that you have switched off. (That switch covers hooks set up in
settings. Git 2.56 still runs a file in the hooks folder, at an amend as at any commit.) It
also happens with a script that
stands in for `git` and does not `exec` it. Hooks from settings need **Git 2.54**, so with
an older Git, Rook does not amend at all.

No name from the repository is part of the guard's text: the branch and the commit reach it
as environment variables, which the shell compares and never runs. Git itself allows no
space or line break in a branch name.

### What stays as it is

- **A failed amend** says so in the amend form, in its own words: a commit's would tell you
  to commit again, which would make a second commit. If another program moved the branch
  meanwhile, Rook says that what you saw has changed instead. Your new message is kept. If
  you close the form before the question has come, no question comes, and a refusal is told
  in the commit box.
- **A failed signature** has words of its own, with a command that tries your key:
  `git commit-tree -S -m test "HEAD^{tree}"`. It signs a throwaway commit of the files you
  already have, which no branch points to.
- **A note that can't be carried over.** A **note** is text attached to a commit with `git
  notes`. With `notes.rewriteRef` set, Git copies it to the new commit, but only after it
  has moved the branch. If that copy fails (a lock left behind, or a hook that says no),
  the amend is made: Rook says so, keeps the index it was made from, and says that the note
  is still on the old commit. A Stop or the time limit during a `post-commit` hook also ends
  Git before it copies the note or runs `post-rewrite`, and Rook does not mention the note
  then.
- **Undo moves the branch and nothing else.** The index and every file stay byte for byte,
  so what the commit changed is now staged, beside what you had staged since. Where one
  file has both, the newer staged version is the one that stays: a file has only one staged
  version. The commit's own version of it is still in the old commit (`git show <id>:<file>`).
  The old message goes back into the commit box if the box is empty.
- **Amend keeps who wrote the commit, and when.** The committer is you, now. What is staged
  goes into the new commit, and the form says so before the click. It is refused if the new
  commit would change nothing: undo it instead.
- **Hooks and signing** run as for a commit (G4), with the same time limit, Stop and error
  texts. A commit that was signed is signed again, also if no setting signs every commit. A
  failing hook, a failing signature, the time limit or Stop leave the old commit and the
  index as they were.

### Getting the old commit back

Git keeps a log of where each branch and `HEAD` have been, the **reflog**. `git reflog`
lists it. To go back to the commit before an amend or an undo, run, with the same branch
checked out and before committing again:

```sh
git reset --soft <id of the old commit>
```

Both questions name this command with the ID and the branch, and the line under the commit
box shows it again after the amend or undo. `--soft` changes no file and nothing staged.
Git keeps a commit that only the reflog knows for about 30 days by default, so this is not
a backup.

### Commands

| Command | Takes | Does |
|---|---|---|
| `git_amend_ask` | `repository`, `look`, `title`, `description` | the question before an amend: `{description, token}` |
| `git_amend` | the same and `token` | replaces the commit; gives what `git_commit` gives. `git_commit_stop` stops it |
| `git_undo_ask` | `repository`, `look` | the question before an undo |
| `git_undo` | `repository`, `look`, `token` | takes the commit off the branch |

`look` is the number of the last `git_changes_look`, whose `last` says what the commit is:
`{commit, branch, title, description, off, amend_off, way_back}`. `off` is the reason in
words why neither is offered, or null. `amend_off` is why amend is not offered, or null; it
is set whenever `off` is. `way_back` says how to get the commit back afterwards.

### What remains open

- A message that is not UTF-8 is shown with replacement characters, and an amend would
  write it that way. The form shows the text before anything is changed.
- Another program that detaches `HEAD` by a command that takes no lock, such as `git
  update-ref --no-deref HEAD <commit>`, in the moment between Rook's check and Git's own
  reading, is not told apart from the branch. The amend then rewrites whatever commit `HEAD`
  was put on, on no branch, and Rook says that it amended. No branch moves.
- When `git commit` fails after `HEAD` has changed, Rook knows that the commit was not made
  only if Git could not lock `HEAD` or the guard said no. One case slips through, for a
  commit and for an amend: another program moves the branch to a commit with exactly the
  same files while Rook is committing, and your own `reference-transaction` hook refuses
  Git's move before Git or the guard has noticed. Rook then says that the commit was made,
  although the last commit is the other program's. No file and nothing staged is lost, but
  the message you typed is cleared.
- Your own `reference-transaction` hooks are also told of the move that tries the guard: one
  more update per amend, which is then reported as aborted. They can refuse an amend, as they
  can any commit.
- A script that stands in for `git` and hands the guard's trial on with `exec`, but runs the
  commit as a child, passes the trial and then commits unguarded.
- Changing older commits, squashing and reverting are not planned.

**Not tested:** real hooks and a real signing key, the page in a real window or with a
screen reader, submodules, SHA-256 repositories, Rook killed in the middle of an amend, and
Git versions other than the installed one.
