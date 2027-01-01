# Other PCs

Several PCs can sit at one desk and share a mouse and keyboard through
lan-mouse. That alone leaves each PC an island: nothing copied on one can be
pasted on another, and a program running on a second PC is only visible on that
PC's own screen. Two commands close those gaps.

Nothing pools the PCs into one machine. Each app still runs on exactly one PC,
with that PC's CPU and memory; these commands only decide where its window and
the clipboard appear.

## An app from another PC, shown here: `on-pc`

`on-pc` starts an app on another PC and shows its window on this one. The app
runs there; [waypipe](https://gitlab.freedesktop.org/mstoeckl/waypipe) carries
the window here over SSH.

| Command | What it does |
|---|---|
| `on-pc menu` | Pick a PC, then one of its apps, in the Omarchy menu's pick list |
| `on-pc app <host> <entry>` | Open one of that PC's apps by its entry name, such as `folio.desktop` |
| `on-pc <host> <label> <command...>` | Open the window of any command |
| `on-pc refresh [host...]` | Read again which apps each PC has |
| `on-pc hosts` | List the PCs |

- **The app list is the other PC's own.** `on-pc refresh` reads that PC's app
  entries over SSH and keeps them in `~/.cache/on-pc/<host>.tsv`. Entries
  that are hidden or that need a terminal are left out, because they have no
  window to carry.
- **Window titles start with the PC's name**, for example `[Study] Home`, so a
  window from another PC can be told apart from a local one.
- **The window is brought to the front.** A new window does not take focus
  while another window on the workspace is fullscreen, so it would open out of
  sight. `on-pc` focuses the window it opened, which applies whatever the
  desktop does when focus moves under a fullscreen window.
- **One copy at a time.** An app that allows a single copy of itself, and is
  already open on the other PC, hands the request to that copy and no window
  arrives here. Quit it on the other PC first.
- **The window is tied to the connection.** Closing it, or losing the
  connection, ends the app.

`on-pc menu` is meant to sit behind a menu row or a key. Zanmarchy never writes
`~/.config/omarchy/extensions/omarchy-menu.jsonc` (see [apply.md](apply.md)), so
it does not add that row itself. The row is one line:

```jsonc
"pcs": {"icon":"\uf108","label":"Other PCs","aliases":["pcs"],"action":"on-pc menu"},
```

## One clipboard: `clipboard-share`

`clipboard-share` keeps the text clipboard the same on every PC. lan-mouse 0.11
does not share the clipboard (its roadmap lists that as not done), so this is
separate from it.

It runs on **one** PC. That PC holds a connection to each of the others, which
reports every change of their clipboard, and it sends its own changes to them.
The other PCs need only `wl-clipboard` and an SSH login from the PC that runs
it. Turn it on there:

```bash
systemctl --user enable --now clipboard-share
```

Zanmarchy installs the unit and does not enable it, because running it on more
than one PC has not been tried.

- Text only, up to 1 MiB a copy. Images are not shared.
- **Everything copied is sent, passwords included.** It travels over SSH to the
  PCs you listed and nowhere else.
- The other PCs only stay in step with each other while the PC that runs it is on.
- What a PC already held when the connection was made is never pushed onto this
  PC, so a PC that wakes up cannot replace the clipboard with an old one.

## Setting it up

List the other PCs in `~/.config/zanmarchy/other-pcs`, one per line:

```
<ssh host> <name shown in menus and window titles>
```

That file is private to each PC and is never in a repository. Each PC in it
needs an SSH login from this PC that asks for no password, and `waypipe` must
be installed on both ends for `on-pc`.

## What is not tested

`tests/other-pcs` covers the list of PCs, reading app entries, the picker, the
messages, and which peers a copy is sent to. It uses stand-ins for SSH, waypipe
and the desktop, so these are untested there and were tried by hand on one desk
of three PCs only:

- a real window arriving and being brought to the front;
- the long-lived connection that reports a peer's clipboard changes;
- `clipboard-share` running on two PCs at once.

One app on one PC exited at once, with no error and no window, about 3 times in
20. The cause is not known. `on-pc` tries once more when an app ends within
three seconds without an error.
