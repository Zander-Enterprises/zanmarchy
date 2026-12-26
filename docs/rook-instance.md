# One Rook at a time, and `rook --ask`

Two Rooks would share one conversation database and load the models twice, so
only one runs. The code is in `rook/app/src-tauri/src/`: `cli.rs` (arguments and
exit codes), `instance.rs` (the lock and the channel) and `ask.rs` (what the
running Rook does with a request).

## Calling it

- `rook` opens Rook, or brings the open one forward.
- `rook --ask TEXT` does the same and puts TEXT in the message box. TEXT is one
  argument and is taken as it is, even when it starts with a dash. It is added
  below anything already typed.
- `rook --version` prints the version and ends, without a window or a running Rook.
  A build by `rook/package` adds the commit, and `.dirty` or `unknown` when it was
  not built from exactly that commit.

**The text is never sent.** Any program can run `rook --ask`, and a cloud engine
must never get a prompt the owner has not seen. So the box grows to show the text,
up to a limit after which it scrolls, and Enter doesn't send until you press Send
or empty the box. Send itself does nothing for the first second after the text
came. If that Send fails, the text stays and Enter may send it: you have read it.
Characters nobody would see, such as direction marks and tags that can spell out a
hidden text, are written out in the box, like `\u{202e}`. They go out that way too.
An emoji made of joined parts is written out as its parts for the same reason, and
so are the joiners inside Persian and Indic words. One mark stays as it is, U+FE0F:
ordinary emoji are written with it.

In a path, Rook refuses these characters, all but U+FE0F: a model can't read or write
a file or folder whose name holds one, and the project list leaves such a folder out.
That catches some real names too: Persian and Indic ones with a joiner, emoji made of
joined parts, Mongolian ones with U+180E and Japanese ones with a variation selector
(U+E0100 and up).

| Exit code | Meaning |
|---|---|
| 0 | The running Rook took the request, or this call was the running Rook and was closed |
| 2 | Bad command line; nothing was sent or started |
| 3 | A Rook is running but the request was not confirmed in time; the text may still appear, so don't retry automatically |
| 4 | The private channel can't be made or isn't safe |
| any other | Rook could not start, for example without a display |

When no Rook is running, the call becomes Rook and lasts until its window is
closed. A caller such as the Super+Space menu (#85) must start it in the
background, and treat only an exit with a code other than 0 as a failure.

## How it works

The first Rook takes a `flock` on `$XDG_RUNTIME_DIR/rook/rook.lock` and listens
on `rook.sock` beside it. The system drops the lock when the process ends, so
files left by a crash don't stop the next start.

Only the same user can reach the channel: the folder must belong to the user
with no access for others (it is refused otherwise), the socket is mode 0600,
and Rook checks the user of every connection. There is no fallback to `/tmp`.

A second call succeeds only after the running Rook has kept the request. A Rook
that is closing refuses, and the second call then waits for it to be gone and
becomes the next Rook. If closing takes too long, it fails with code 3. The
running Rook gives each connection about one second to send its request, so a
stuck program can't block the others.

Tauri has its own plugin for this, `tauri-plugin-single-instance`. Rook doesn't
use it, for three reasons read from the Linux source of its current release,
2.5.5:

- It passes requests over the D-Bus session bus. Without a bus it logs a warning
  and starts anyway, so there could be two Rooks.
- The second call counts as delivered once the running app's callback returns.
  The callback can't refuse, so text sent to a closing Rook could be lost with
  exit code 0.
- It looks for the running app only after Tauri has started, which needs a
  display, and it has no exit codes of its own for a hand-over that failed.

**Known limit:** text that arrives just before the window closes, and that the
page has not read yet, is lost although the call ended with code 0. Closing that
gap would need a confirmation from the page.

The window may listen for Rook's events
(`core:event:allow-listen` and `allow-unlisten`); that is how it learns that text
has arrived.

## Tests

The Rust tests cover the channel, a killed Rook, closing, and the real `rook`
binary as the second call. They use Tauri's mock runtime and open no window.

**Not tested:** a real window coming forward, on Hyprland or anywhere else
(Hyprland only does it with `focus_on_activate` on, which is Omarchy's default),
the real hop from the backend to the message box (each side is tested against a
stand-in for the other), Tauri reporting that the real window was destroyed (the
mock runtime never does), two Rooks started at the same moment, the refusal of
another user's connection, and the real binary starting as the first Rook, which
needs a display.
