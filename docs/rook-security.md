# Rook: the Security page

**This PC → Security** shows what the last security audit found, from the copy
the root audit writes for you
([`rook/security/README.md`](../rook/security/README.md)). Rook reads that one
file, `/var/lib/zempire-public/status.json`. It runs nothing, fixes nothing and
never asks for sudo. A command on the page is only copied.

## What is checked before the file is believed

- It is an ordinary file, not a link.
- It belongs to root and its mode is `0640`.
- It is no larger than 64 KiB.
- It is version 1, with exactly the fields `bin/security-publish` writes, a real
  time, and totals that match its results.

Anything else is said as such: no copy, can't be read, can't be trusted,
another version or damaged. Nothing from such a file is shown.

## What the page says

- Each result, worst first: Failed, Warning, Not checked, Note, Passed. The
  copy holds a title per check, not the audit's messages.
- A copy more than 36 hours old is called old, with its date. One dated more
  than ten minutes ahead of the clock is said to be in the future.
- **Nothing found** appears only when the copy is current, nothing failed,
  warned or was skipped, and something passed. It can't speak for checks the
  audit did not run at all.

The page reads the file when opened, on **Read again**, when the window gets
the focus or becomes visible, and once an hour. The command it shows for the
details runs the installed audit, the one the timer runs.

## Not built yet (#36)

- Running the audit as you, without root, when there is no copy.
- A test comparing the page with the command line's output for the same data.
- Grouping by the security inventory of #9.
