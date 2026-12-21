"""The target window: a text field, a password field, a button and a dialog,
all reachable through AT-SPI. Writes what it received to
$NESTED_DESKTOP_DIR/target.json after every change.
"""
import json
import os

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk  # noqa: E402

GLib.set_prgname("zanmarchy.target")
folder = os.environ["NESTED_DESKTOP_DIR"]
state = {"text": "", "password_length": 0, "clicks": 0, "dialog": "closed"}


def save(*_):
    state["text"] = text.get_text()
    state["password_length"] = len(password.get_text())  # never the password itself
    with open(os.path.join(folder, "target.json.new"), "w") as f:
        json.dump(state, f)
    os.replace(os.path.join(folder, "target.json.new"), os.path.join(folder, "target.json"))


def labelled(widget, name):
    widget.get_accessible().set_name(name)
    return widget


def open_dialog(*_):
    state["clicks"] += 1
    dialog = Gtk.MessageDialog(transient_for=window, modal=False, buttons=Gtk.ButtonsType.OK_CANCEL,
                               text="Confirm the test step")
    dialog.get_accessible().set_name("Confirm")

    def answered(d, response):
        state["dialog"] = "ok" if response == Gtk.ResponseType.OK else "cancel"
        d.destroy()
        save()

    dialog.connect("response", answered)
    state["dialog"] = "open"
    dialog.show_all()
    save()


window = Gtk.Window(title="Nested desktop target")
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
text = labelled(Gtk.Entry(), "Text")
password = labelled(Gtk.Entry(visibility=False, input_purpose=Gtk.InputPurpose.PASSWORD), "Password")
button = labelled(Gtk.Button(label="Open dialog"), "Open dialog")
for widget in (text, password, button):
    box.pack_start(widget, False, False, 0)
text.connect("changed", save)
password.connect("changed", save)
button.connect("clicked", open_dialog)
window.add(box)
window.connect("destroy", Gtk.main_quit)
window.show_all()
save()
open(os.path.join(folder, "target.ready"), "w").close()
Gtk.main()
