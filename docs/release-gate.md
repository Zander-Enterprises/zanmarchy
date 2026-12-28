# The release gate

`tests/release-gate <folder>` is the last automatic check before anything is
published (#87). The folder is the export: a git repository with one commit.
The gate only reads it. It does not make the export (#90), push or publish.
It passes with exit status 0 only when every check ran and found nothing.

## What fails it

| Finding | Meaning |
|---|---|
| `email`, `tailnet-host`, `home-path`, `private-ip`, `private-key`, `denylist` | A rule of `tests/privacy-check`, in a file, a symlink's target, the commit or the branch name |
| `filename-<rule>` | The same, in a file or folder name |
| `bad-name` | A name with a quote, a backslash or an unprintable character, which `privacy-check` cannot open |
| `commit-email`, `commit-identity` | An author or committer email that is not a noreply address, or a missing name or email |
| `image-metadata` | A PNG chunk that does not only say how to draw (text, EXIF, time, colour profile), bytes after its end, or SVG metadata, editor attributes or embedded base64 data |
| `unreadable-image` | A damaged PNG |
| `unchecked-binary` | A binary file the gate cannot look into. It reads PNG images and TrueType or OpenType fonts; JPEG, PDF, archives and all others fail |
| `symlink-outside`, `symlink-broken` | A symlink that leaves the export or leads nowhere in it |
| `submodule` | A submodule. Its files are not in the commit, so they cannot be checked |
| `ignored-file` | A file that this repository's `.gitignore` names, even if it was added by force |
| `commit-count`, `extra-ref`, `unreachable-object`, `borrowed-history`, `git-dir` | More than one commit, a tag or second branch, leftover objects, a shallow or borrowing clone, or a `.git` that is not a folder |
| `untracked`, `differs-from-commit`, `unreadable` | The folder is not exactly the commit |

Findings are printed as `path:line: kind`, without the line number where there
is none. The matched text is never printed. A path that is itself private is
shown as `<name N>`: line N of `git ls-tree -r --name-only HEAD`, with the
untracked files counted after the last line.

## What makes it refuse to run

A missing tool, `privacy-check` or `.gitignore`; a folder or object it cannot
read; a `privacy-check` run that reports errors or misses the made-up value the
gate plants; and a deny list (`~/.config/zanmarchy/privacy-denylist`) that is
missing, holds no rule, has a line that is not a usable rule, or does not end
with a newline. `privacy-check` itself skips a missing list and drops a last
line without a newline, both in silence.

## What it cannot check

- What a picture shows, or hides in its pixels.
- Text that is encoded or compressed inside a text file.
- A private word that no rule and no deny list line names.
- Lines `privacy-check` excuses, such as one holding a noreply or example
  address. In the commit, the noreply address is removed first, so the name and
  text beside it are checked.
- Git's own settings and logs under `.git`, which are not pushed. Publish by
  pushing the commit, never by copying the folder.

`tests/walled tests/release-gate-test` plants one made-up violation of each
kind and checks that the gate catches it.
