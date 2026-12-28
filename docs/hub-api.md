# The hub server API, version 1

Rook's Drives and Server screens are drawn by Rook itself, so they need facts from
your server rather than web pages. This page is the agreement between the two
sides: the service on the server (#160) and Rook's client (#161) are built from it
separately, and both are tested against the same samples. If either strays from it,
Rook could show a backup as good when it isn't.

The API only reads, with one exception: **Back up now** (plan decision P-D29).
Nothing here is installed on a server yet. Every name, figure and address on this
page and in the samples is made up.

| File | Holds |
|---|---|
| `server/hub-api/schema.json` | the exact shape of every answer, as a JSON Schema (a machine-readable description of JSON) |
| `server/hub-api/fixtures/` | the samples: a request with the status and answer it gets. `frame` is the screen in `rook/design/hub/` it belongs to, if there is one |
| `tests/hub-api-contract` | checks every sample against the schema and the rules below. Run it with `tests/walled tests/hub-api-contract` |

## Requests

| Request | Answer in the schema |
|---|---|
| `GET /api/v1/server` | `server_answer` |
| `GET /api/v1/apps` | `apps_answer` |
| `GET /api/v1/drives` | `drives_answer` |
| `POST /api/v1/drives/{id}/backup` | `confirm_answer`, then `started_answer` |

The paths are on the address saved by **Connect a server** (`docs/rook-hub.md`).

- **Sign-in:** every request carries `Authorization: Bearer <token>`, checked before
  anything else in the request is read. The token is at least 32 random characters.
  A missing and a wrong one get the same answer. The service compares them in
  constant time, so that the time it takes gives nothing away. Neither side logs one.
- **Encryption:** Rook sends the token to an `https://` address only. With an `http://`
  one the hub's apps still open, but these two screens say that they need `https://`.
- **Network:** the service listens on the private network only. It never redirects,
  and Rook follows no redirect and uses no proxy, so the token reaches no other host.
- **Browsers:** the service sends no header that lets another website read it.
- **Limits:** a request body is at most 1 KiB and an answer at most 256 KiB. The
  service answers within 2 seconds, and Rook stops waiting after 5.
- **Version:** every answer has `schema_version`, here `1`. Rook refuses any other
  with "Rook needs an update for this server". A new field or a new value in a list
  is a new version, because Rook refuses what it doesn't know.
- **Old figures go:** if a read fails, times out or gets an answer that doesn't fit the
  schema, Rook clears the figures and says it can't read them. It also clears them 2
  minutes after the last good answer, by its own timer. A refused **Back up now** leaves
  them up, beside the reason.

## What the values mean

- Times are UTC, such as `2026-05-30T16:30:00Z`. Sizes are bytes. Percentages are
  whole numbers.
- `checked_at` is the server's time when it answered. Every age is counted from it,
  never from the clock of the PC Rook runs on, which may differ.
- `null` means that a value couldn't be read or doesn't apply. It never means zero.
- Whole numbers are sent without a decimal point: `10`, never `10.0`.
- Names and ids come from the service's own settings, never from a drive or a tool,
  because those can hold serial numbers and folders. `model` is the one exception.
- Text is shown as plain text, never as HTML.
- These are never sent: serial numbers, folders on the server, and the backup tool's
  own messages, which can hold the names of your files.

### Server and apps

`disk` is the main drive's space. `gpu` is `null` if there is none or it can't be
read. An app is `healthy`, `restarting`, `stopped`, or `unknown` if its state
couldn't be read. No two apps share an `id`, and no two drives do.

### Drives

`main` is the server's own drive, and `backups` are the drives it copies to.

| Field | Meaning |
|---|---|
| `daily_at` | when the daily copy starts, in UTC |
| `connection` | `not_set_up`: the server hasn't prepared the drive for copies. `not_connected`: it has, but the drive isn't there. If the server can't tell, it answers `unavailable` |
| `hardware.health` | `failing` if the drive says so or has bad sectors. `unknown` if it couldn't be asked |
| `hardware.wear_percent` | the share of its rated life used, which can pass 100 |
| `last_good_at` | when the last run that made a copy ended, with or without warnings |
| `last_run` | the last run, leaving out only one that is still going and one that was skipped. `null` means there was none; if it can't be read, its `result` is `unknown` |
| `copy` | the copy running on this drive now. `progress_percent` is `null` if the server can't tell how far it is, and then the screen says "Copying" without a number |
| `kept_copies` | the older copies you can go back to |
| `read_check` | the last full read of the drive to find errors. `null` means there was none; if it can't be read, its `result` is `unknown` |
| `backup_blocked` | why **Back up now** would be refused, or `null` if it wouldn't |

`hardware`, `space` and `kept_copies` may be up to 2 hours old. After that they are
sent as unread. An unplugged drive may keep its last known `kept_copies`. **Everything
else is read at each request.** If the server can't tell whether a copy is running, it
answers `unavailable`.

A run's `result`:

| `result` | Meaning |
|---|---|
| `completed` | everything was copied |
| `completed_with_warnings` | a copy was made, but some files are missing from it |
| `failed` | no copy was made, even if the run ended before it copied anything |
| `unknown` | the server can't tell, for example because the power went out during the run |

Only a run that didn't start because the drive wasn't there counts as skipped. It is never
`last_run`, because it would hide a failed or incomplete one before it. If the server kept
no record of the run before the skipped one, the `result` is `unknown`.

The `reason` is `null` for `completed` and `unknown`, and otherwise one of
`some_files_unreadable`, `no_space` (the drive filled up), `drive_too_small` (the files
could never fit), `drive_unavailable` (it went away during the run), or `other`.

### A drive's state

`state` is the first of these that applies:

| `state` | When |
|---|---|
| `not_set_up`, `not_connected` | `connection` says so |
| `failing` | its health is `failing` |
| `read_errors` | the last full read check found errors |
| `copying` | a copy is running on it |
| `failed` | the last run failed |
| `overdue` | `last_good_at` is empty, more than 36 hours before `checked_at`, or after it |
| `incomplete` | the last run ended with warnings |
| `unknown` | its health, last run or read check is `unknown` |
| `healthy` | none of the above |

The order puts what needs attention first, so a failing drive stays `failing` while a
copy runs on it; `copy` still says so.

`state` and `backup_blocked` follow from the facts in the same answer: `state` is exactly
the first that applies, and `backup_blocked` is never `null` while the answer shows a copy
running on any drive, or that drive failing, not connected or not set up.

## Back up now

Two requests, so that a copy never starts from one stray call:

1. **Ask:** `POST` with the body `{}`. Nothing starts. The answer names the drive and
   its last good copy, for Rook's question box, and gives a `confirmation`.
2. **Confirm:** the same `POST` with `{"confirmation": "…"}`, sent only after you say yes.
   Status 202 means the request was handed over, not that the copy has begun or worked.

Both are refused with `backup_blocked` if the drive is blocked. `blocked` is the first
of these that applies:

| `blocked` | When |
|---|---|
| `not_set_up`, `not_connected` | `connection` says so |
| `failing` | the drive's health is `failing`. Copy to another drive and replace it |
| `copy_running` | a copy runs on any drive, or a request for one is waiting |
| `read_check_running` | a full read check runs on any drive. If the server can't tell it from a copy, it says `copy_running` |
| `no_space` | less than 1% of the drive is free, worked out from the `space` in the same answer, never from a newer figure |
| `too_soon` | a request for this drive was handed over less than 5 minutes ago |

**A confirmation** is random, works once, for one drive, for 60 seconds by the server's
clock. It is used up when it is presented, even if the backup is then refused. Asking
again for the same drive cancels the one before. All are forgotten when the service
restarts. A used, expired, cancelled or wrong one gets `confirmation_invalid`.

**The service** uses up the confirmation first. Then it checks the blocks and hands over
the request as one step that no other request can interrupt. From then on the request is waiting and
every drive is `copy_running`, until the copy itself shows as running, the backup ends
without ever showing, or the request is refused or thrown away. So two requests can never
start two copies.

**Rook** counts one yes for one confirmation. If that no longer counts, or you said yes
too late, it shows a new question; it never confirms by itself. If the drive is blocked,
it says why and asks no new question. It refuses an answer for another drive than the one
in the question. If an answer is lost, it doesn't send the request again, but reads the
drives to see what happened.

**The part that starts the backup** is run by the server's administrator account; the
service has no right to start one. It checks the blocks again, leaving out only the
request it is handling, which would otherwise block itself as waiting and `too_soon`. It
removes the request before it starts the backup, so that one request starts at most one
copy. It throws away a request that is more than 2 minutes old, so that a copy never
starts long after your yes.

## Errors

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | the body is too long, isn't JSON, or has other fields |
| 401 | `unauthorized` | no token, or a wrong one, on any path |
| 404 | `not_found` | no such path or drive |
| 405 | `method_not_allowed` | any other method on a path above |
| 409 | `backup_blocked` | the backup can't start now. `blocked` says why |
| 409 | `confirmation_invalid` | the confirmation doesn't count, or no longer does |
| 503 | `unavailable` | the facts can't be read |

An error has no text of its own: Rook words it from `code` and `blocked`.

## Differences from the design

- Frame `#h22` labels a full drive "Full". Here its state is `failed`, with `no_space` as
  the reason, from which Rook can write that label.
- Frame `#h23` shows "Missed · Server off". A server can't record a run it was off for,
  so the state is `overdue` and `last_run` is the last one that did run.
- Frame `#h27` says "Health unknown". Its state is `unknown`, which also covers a last run
  or read check that can't be read.
- `read_errors`, `incomplete` and an app's `unknown` have no frame.
- "Browse old files" is not built.
