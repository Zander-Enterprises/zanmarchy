# Rook's Git backend

Rook's Git screen runs the installed `git` program (plan decision P-D16), so the
owner's SSH setup, hooks and commit signing work as they do in a terminal. The
code is in `rook/app/src-tauri/src/git/`. Each Git issue adds its own section
here, at the end.

## Running `git` (G1)

Every call goes through `git/run.rs`. Nothing else starts `git`. Rook holds one
shared `Git` value (in Tauri's state): the one-change-at-a-time lock lives in
it, so a second `Git::find()` would not see the first one's changes.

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
`ssh -o BatchMode=yes -o StrictHostKeyChecking=yes`. That beats any
`core.sshCommand`, so a repository's own SSH command never runs, and ssh takes
the first value of an option, so nothing in `~/.ssh/config` can turn these two
off. The rest of the owner's SSH setup lives in `~/.ssh/config` and still
applies. A `core.sshCommand` or `GIT_SSH_COMMAND` of the owner's own is ignored
too; put such settings in `~/.ssh/config` instead.

**Environment.** Every inherited `GIT_*` variable is removed, so `GIT_DIR`,
`GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_CONFIG_PARAMETERS` and the others cannot
point Git at another repository or add settings. So is `SSH_ASKPASS`.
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
`rev-parse`, `for-each-ref` and a few more); anything else is refused, so a
change cannot skip the lock. Rook runs one change per repository at a time; a
second one is refused with "still running", not queued. Reads take no lock:
not Rook's, and not Git's (`GIT_OPTIONAL_LOCKS=0`).

**Progress, cancelling and a time limit.** Every Git process Rook starts,
including the version check and the config check before a read, runs with the
caller's cancel and a time limit (two minutes unless the caller sets one, 10
seconds for Rook's own checks). Each line Git writes to stderr is passed to the
caller as it comes (pass `--progress` to get the meters). Stopping sends SIGTERM
to Git and everything it started (hooks, ssh), so Git removes its lock files,
and SIGKILL two seconds later. These go to Git's process group only while Git
is Rook's own child, not yet reaped (`waitid` with `WNOWAIT`), and still leads
that group (`getpgid`); after the reap, or if either check fails, nothing is
sent, since the number may then be someone else's. What Git left running is
killed just before Git is reaped. If Git had to be killed and `.git/index.lock`
appeared, the message says so and how to remove it. In a linked worktree, whose
`.git` is a file, that check is not made.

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

`git/confirm.rs`. Force-push, discarding, deleting a branch or a stash, and
merging into the default branch always ask. There is no "don't ask again".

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
them (`--no-verify`, `--no-gpg-sign`).

### Tested

On 2026-12-21, with git 2.56.0 on Arch: the tests in `git/run.rs` and
`git/confirm.rs`, run by `rook/verify`, on temporary repositories with a fake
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
`git add`. To stage part of an untracked file (#99), let Git add it with
`git add --intent-to-add` and work from the diff after that.

Never do that with a conflicted file. Tried on git 2.56.1, on a file changed on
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
