"""The canary window: any key, click, scroll or touch that reaches it fails the run.

Writes its verdict to $NESTED_DESKTOP_DIR/canary.verdict: "clean" once shown,
then "hit: ..." on the first input it receives.
"""
import os

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

GLib.set_prgname("zanmarchy.canary")
verdict = os.path.join(os.environ["NESTED_DESKTOP_DIR"], "canary.verdict")
hit = False


def write(text):
    with open(verdict + ".new", "w") as f:
        f.write(text + "\n")
    os.replace(verdict + ".new", verdict)


def on_input(_widget, event):
    global hit
    if not hit:
        hit = True
        what = event.type.value_nick
        if event.type in (Gdk.EventType.KEY_PRESS, Gdk.EventType.KEY_RELEASE):
            what += " " + (Gdk.keyval_name(event.keyval) or str(event.keyval))
        write("hit: " + what)
    return True


window = Gtk.Window(title="Canary: any key or click here fails the test")
window.set_default_size(400, 200)
window.add(Gtk.Label(label="Canary: any key or click here fails the test"))
window.add_events(Gdk.EventMask.KEY_PRESS_MASK | Gdk.EventMask.BUTTON_PRESS_MASK
                  | Gdk.EventMask.SCROLL_MASK | Gdk.EventMask.TOUCH_MASK)
for signal in ("key-press-event", "key-release-event", "button-press-event",
               "button-release-event", "scroll-event", "touch-event"):
    window.connect(signal, on_input)
window.connect("destroy", Gtk.main_quit)


def shown(*_):
    if not hit:
        write("clean")


window.connect("map-event", shown)
window.show_all()
Gtk.main()
