"""Type text into the target window's text field through AT-SPI, as Rook will
(plan, Phase 9, hard requirement 4). Sends no key events.

    python3 type-into-target.py TEXT
"""
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402


def find(node, role, name):
    if node is None:
        return None
    if node.get_role() == role and node.get_name() == name:
        return node
    for i in range(node.get_child_count()):
        found = find(node.get_child_at_index(i), role, name)
        if found:
            return found
    return None


Atspi.init()
for _ in range(50):
    desktop = Atspi.get_desktop(0)
    apps = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
    field = None
    for app in apps:
        if app is not None and app.get_name() == "zanmarchy.target":
            field = find(app, Atspi.Role.TEXT, "Text")
    if field:
        break
    time.sleep(0.1)
else:
    sys.exit("type-into-target: no text field named Text in zanmarchy.target")

editable = field.get_editable_text_iface()
if not editable.insert_text(0, sys.argv[1], len(sys.argv[1].encode())):
    sys.exit("type-into-target: insert_text was refused")
