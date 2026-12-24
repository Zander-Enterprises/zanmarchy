# The hub in Rook

The hub is the web apps that your own server hosts, shown inside Rook (plan
decisions P-D27 to P-D29, Phase 10). The code is in
`rook/app/src-tauri/src/hub/`. Each hub issue adds its own section here, at the
end. Every address and token on this page is made up.

## Connect a server (HB2)

**Connect a server** is off until you turn it on. While it is off, Rook shows
no hub and reads nothing in `~/.config/zanmarchy/hub/`. A disconnect that you
confirm while it is already off still deletes a leftover connection file there,
without reading it. There is no screen for it yet: the backend commands are
there, and their answers are typed in `rook/app/src/lib/hub/protocol.ts`.

Turning it on asks for the server's address and, if you have one, its API
token. Turning it off asks you to confirm, then deletes the server's address
and API token. Your app list, with any addresses in it, stays. Connecting again
after Rook has asked cancels the question.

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
says why. Rook writes each hub file whole under another name, at 0600 before
any text is in it, and then moves it into place.

`~/.config/zanmarchy` itself is refused too if it is a link or belongs to
another user, so nothing is read or written through it. Others may be able to
read it, as other things keep files there.

If `connection.json` is a link, delete the link and connect again. That works
while connected, and after a first connect that failed and left Rook off.

Connecting makes the switch first and writes `connection.json` second, so a
connect that fails or is cut off never leaves a token behind a setting that is
off. If it is cut off in between, Rook shows as connected and says that the
file is missing: connect again.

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
in it. You can add apps, remove any of them, and change a name or an address.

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

The window learns whether a token is set, never its value, and gets no address
back. No message holds an address or a token.

**The API token is for the server API alone.** It is never sent to, or made
available to, any app's address.
