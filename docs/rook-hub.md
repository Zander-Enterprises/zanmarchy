# The hub in Rook

The hub is the web apps that your own server hosts, shown inside Rook (plan
decisions P-D27 to P-D29, Phase 10). The code is in
`rook/app/src-tauri/src/hub/`. Each hub issue adds its own section here, at the
end. Every address and token on this page is made up.

## Connect a server (HB2)

**Connect a server** is off until you turn it on. While it is off, Rook shows
no hub and reads nothing in `~/.config/zanmarchy/hub/`. A disconnect that you
confirm while it is already off still deletes a leftover connection file there,
without reading it; the screen offers that only when the status has a problem.
Its screen is in **Settings**
(`rook/app/src/lib/hub/ConnectServer.svelte`), and the backend's answers are
typed in `rook/app/src/lib/hub/protocol.ts`.

Turning it on asks for the server's address and, if you have one, its API
token. Turning it off asks you to confirm, then deletes the server's address
and API token. Your app list, with any addresses in it, stays. Connecting again
after Rook has asked cancels the question.

**Change connection** opens the form with the saved address filled in and the
token empty. Saving with the token empty removes the saved one, on purpose: a
token must never follow to another server. An `http://` address without a token
is accepted, and the screen notes that the connection isn't encrypted. The apps
open over it, but the Drives and Server screens say that they need `https://`
([Reading the server](#reading-the-server-hb6)). With a token, an `http://`
address is refused, with the reason, as the token is never sent over it.

### The files

| File | Mode | Holds |
|---|---|---|
| `~/.config/zanmarchy/hub/` | 0700 | the two files below |
| `~/.config/zanmarchy/hub/connection.json` | 0600 | the server's address and the API token |
| `~/.config/zanmarchy/hub/apps.json` | 0600 | your app list, once you change it |
| `$XDG_DATA_HOME/rook/hub-connected` | 0600 | nothing: it is there while a server is connected |

The last one is the switch. It lies outside the hub's folder, so that Rook
knows it is off without looking there. Engines can open none of these:
`~/.config/zanmarchy` and `$XDG_DATA_HOME/rook` are on the deny list
(docs/rook-engines.md).

Rook refuses a hub folder or file that is a link, belongs to another user or
gives others any access, and says which one and why. It does not repair it for
you. A switch like that, or one Rook can't read, counts as off, and the status
says why. The screen then offers Disconnect beside Connect. A confirmed
disconnect removes a switch that is a link (not what it leads to), is another
user's or is open to others; a linked one can't be cleared by connecting. Rook
writes each hub file whole under another name, at 0600 before
any text is in it, and then moves it into place.

`~/.config/zanmarchy` itself is refused too if it is a link or belongs to
another user, so nothing is read or written through it. Others may be able to
read it, as other things keep files there, but it is refused if your group or
others can write to it: they could then swap the hub folder. Mode 0755 or 0700
is fine. A disconnect still deletes the address and token from below a folder
like that, as long as the hub folder is your own.

If `connection.json` is a link, delete the link and enter the server's address
again. That works while connected, and after a first connect that failed and
left Rook off.

Connecting makes the switch first and writes `connection.json` second, so a
connect that fails or is cut off never leaves a token behind a setting that is
off. A failed connect takes the switch away only if it made it itself: one that
was there before stays. One that was open to others is then your own again, so
Rook shows as connected, says what is wrong and lets you disconnect. If a
connect is cut off in between, Rook shows as connected and says that the file is
missing: enter the server's address again.

Disconnecting deletes `connection.json` first and the switch second. If a
delete fails, Rook stays connected and says why: fix it and disconnect again.
If it is cut off in between, Rook shows as connected and says that the file is
missing.

Two cases turn Rook off and leave something for you to delete:

- `connection.json` is a link. Rook removes the link and tells you. The file it
  led to is not changed and may still hold the address and token.
- The hub folder, or `~/.config/zanmarchy` above it, is a link, belongs to
  another user or is not a folder. Rook does not touch what it holds, and tells
  you that any address and token saved there are still on disk.

`connection.json`:

```json
{ "address": "https://hub.example.invalid", "token": "made-up-token" }
```

`apps.json`:

```json
[
  { "id": "notes", "name": "Notes", "icon": "notes", "address": "/notes/" },
  {
    "id": "app-0123456789abcdef",
    "name": "Library",
    "icon": "books",
    "address": "https://hub.example.invalid:8450/#lang=eng"
  }
]
```

`id` is lowercase letters, digits and dashes, and no two apps share one.
`icon` is `notes`, `mail`, `git`, `photos`, `books`, `passwords`, `shelf`,
`globe`, `drives` or `server`; two apps may use the same one.

### The apps

The list starts with Notes, Mail, Git, Photos, Books and Passwords, on your
server, with no addresses. Drives and Server are Rook's own screens and are not
in it.

While a server is connected and its saved connection can be used, **Settings**
lists the apps under **Apps** (`rook/app/src/lib/hub/HubApps.svelte`), each with
its address. There you can give an app its address, rename it, add one with an
icon, and remove any of them. Removing asks first; it takes away only Rook's
entry, and deletes nothing on the server.

Changing an app, the form starts with its saved name and address. Emptying the
address removes it. An address that is no longer valid is filled in too, so you
can correct it, and renaming alone leaves it as it is. The exception is an
address that may hold a name or password: its field starts empty, and leaving it
empty keeps the saved one (see [What stays private](#what-stays-private)).

### Addresses

The server's address is a full `https://` or `http://` address with nothing
after the host and port: no path, no query and no `#` part. A `/` alone is
fine.

An app's address is one of these:

- a path on the server, such as `/jellyfin/`;
- a full `https://` or `http://` address on the server's own host, on any port.

Any other site is refused, because the hub shows only apps that your server
hosts. To have a public site's content in the hub, host a copy of it on the
server and add that.

The host must be the server's exactly. Capital letters make no difference, but
a name that only starts or ends like the server's, or has a dot after it, is
another site. An address with a name or password in it
(`https://name:password@…`) is always refused, and so is one with a space, a
line break or a backslash. An app's path, query and `#` part are kept.

If you connect another server, a path follows it. A full address that pointed
at the old server is marked as no longer valid until you change it.

### What stays private

Rook's main window, and no other, gets the connected server's address and each
app's, to show them and to fill in the forms that change them. It learns whether
a token is set, never its value. No message or log holds an address or a token.

One exception: a refused app address with an `@` in it, plain, escaped (`%40`)
or as a look-alike (`＠`, `﹫`), may hold a name or password, so it is not sent
to the window. The window only says that it can't be used; leaving the field
empty keeps it, and typing a new address replaces it. Rook searches the whole
address, so this errs toward hiding. A hand edit of `apps.json` can leave such
an address, and so can a change of server: `https://hub.example.invalid/@me`
holds no name, is accepted, and is withheld once you connect another server.

**The API token is for the server API alone.** It is never sent to, or made
available to, any app's address.

## The server API (HB3)

Rook's Drives and Server screens read facts from a small service on your
server, and "Back up now" is the one thing they can start there.
[The server API](hub-api.md) says what the two exchange. The service (#160) is in
`server/hub-api/`, and [installing it](hub-server.md) is a step you take on your server.
Rook's side is below.

## Reading the server (HB6)

`rook/app/src-tauri/src/hub/api.rs` is Rook's one way to the server API. It reads
the three `GET` endpoints for the Drives and Server screens (#163, #164); its one
write is [Back up now](#back-up-now-165). The screens read through `hub_server` and
`hub_drives` in `hub/commands.rs`. Each command copies the files under the hub's
lock, lets the lock go, and only then reads off the main thread, so a read never
holds up a connect or a disconnect. Each answer carries `age_ms`; a `null`
answer means no server is connected.

Each read takes a new `Api::new`, which reads the saved connection. While
Connect a server is off, without a saved token, or with an `http://` address, it
says so and starts nothing. **The token is sent to an `https://` address only.**
The connection is read again right before curl starts, and once it has ended. A
disconnect or a change in between doesn't stop a request on its way, but its
answer is refused.

### How the request is made

Rook has no TLS of its own, so it runs `/usr/bin/curl`. It is that full path, so
that no other program named `curl` is handed the token.

- The address and token go in on curl's input, as a config (`--config -`). They
  are in no argument, environment variable or file.
- curl gets an empty environment, so no proxy setting reaches it. `-q` keeps it
  from reading a `curlrc`, and `--noproxy '*'` turns proxies off.
- `--proto =https` allows nothing else, certificates are checked, and no redirect
  is followed.
- curl may write no core dump, which would hold the token.
- It has 5 seconds for the whole request. Rook counts them too, and stops an
  answer over 256 KiB itself, as curl's own limit misses one with no length.

### What is refused

An answer is taken whole or not at all. Rook refuses a field that is missing or
unknown, a value of another type or out of range, a status that doesn't go with
the body, and drives that contradict themselves: a `state` other than the first
that applies, a run whose reason or time doesn't fit its result, a
`backup_blocked` that the other fields rule out
([the blocks](hub-api.md#back-up-now)), and an id used twice. Another `schema_version` gives "Rook needs an update for this
server", whatever else the answer holds.

No error holds the server's words, its address or the token. Each answer carries
when it came (`Reading::age`, by a clock that counts sleep and can't be set
back), for the screens to clear it after 2 minutes.

## Drives and Server screens (#163, #164)

`rook/app/src/lib/hub/drives/DrivesView.svelte` and
`rook/app/src/lib/hub/server/ServerView.svelte` are the screens at the end of
`shell/navigation.ts`. The one thing on them that changes the server is
[Back up now](#back-up-now-165). **Browse old files** is not built.

Both read once when the page opens and quietly every 30 seconds only while the
page is open and the window is visible. A figure older than 2 minutes is cleared
and the page says why. A failed read clears the figures and shows "Can't reach
the server" with Reload. While no server is connected they show "No server
connected" with a button that opens Settings, where **Connect a server** is.
Figures vanish when the server is disconnected, and a late answer from before a
disconnect is thrown away.

Drives shows a summary line first, then one card for each drive. The summary
names the worst drive, in this order: failing, read errors, failed copy, overdue,
not connected, not set up, incomplete, unknown, copying. It is not the order the
server uses for one drive's state, so that a copy running on one drive never
hides another's failed one. Every state the API has is written in words with an
icon, never colour alone; unknown is never shown as healthy. Not set up names the
command to run on the server. Server shows up time, CPU, memory, disk, GPU and
the apps' health. On both, a missing figure says so, never 0.

## Back up now (#165)

Each backup drive's card has **Back up now**. It is off while the server says the
drive is blocked, and says why. The two steps are the
[API's](hub-api.md#back-up-now), in `hub/api/backup.rs` and
`hub/commands/backup.rs`:

1. `hub_ask_backup` asks the server, which starts nothing. Rook then asks you,
   naming the drive and its last good copy. Cancel has the focus; Enter, Escape
   and closing Rook or the question all mean no.
2. `hub_back_up` sends the server's confirmation back. It needs the one-use token
   of the newest question (`confirm.rs`), for that drive, with no connect since
   and the same saved address. The server's confirmation never reaches the window.

Both commands are allowed in the `main` webview alone. No engine tool, chat or job
calls them. A request is never sent twice by itself.

The page says what it knows:

| What it says | When |
|---|---|
| nothing started | the question or the yes was refused before the server could take it |
| started | the server took the request; this is not yet a running copy |
| running, done, failed | a later reading of the drives shows it |
| Rook doesn't know | the answer to a yes was lost or unreadable, or the server took the request and later shows no copy and no new run |

The server gives a yes one minute, and Rook's own token lasts five. A yes that
either no longer counts starts nothing and gets a new question, which needs a new
yes. Rook says the yes came too late only when its own time ran out; the server
gives no reason, so then Rook says it no longer counted the yes. What a yes led to is shown in the drive's card, under
the button, while the page stays open; after leaving it, the card shows only what
the server says. With no card to show it in, it stands under the heading.
