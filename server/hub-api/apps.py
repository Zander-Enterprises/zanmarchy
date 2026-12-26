"""Whether each app is up, from systemd or from a health address on this machine. The
service has no access to the container engine, so it sees no more than those show."""
import re
import socket
import time
from concurrent.futures import ThreadPoolExecutor

import units
from settings import MAX_APPS
from values import Unavailable

PROBE_SECONDS = 1.0
STARTING_STATES = {"activating", "reloading", "deactivating", "refreshing"}
# Shared; one worker for each app that may be configured, so hanging probes don't starve others.
_probes = ThreadPoolExecutor(max_workers=MAX_APPS, thread_name_prefix="probe")


def seconds_left(deadline):
    left = deadline - time.monotonic()
    if left <= 0:
        raise TimeoutError
    return left


def probe(address, deadline):
    """One GET of the health address. Only a 2xx answer counts as healthy."""
    host, port, path = address
    name = f"[{host}]" if ":" in host else host
    answer = b""
    try:
        with socket.create_connection((host, port), timeout=seconds_left(deadline)) as connection:
            connection.sendall(f"GET {path} HTTP/1.1\r\nHost: {name}:{port}\r\nConnection: close\r\n\r\n".encode())
            while b"\n" not in answer and len(answer) < 1024:
                connection.settimeout(seconds_left(deadline))
                part = connection.recv(1024)
                if not part:
                    break
                answer += part
    except ConnectionRefusedError:
        return "stopped"  # nothing listens there
    except OSError:
        return "unknown"
    return "healthy" if re.match(rb"HTTP/1\.[01] 2\d\d\b", answer) else "unknown"


def state_of_unit(unit):
    if unit is None or not unit.loaded:
        return "unknown"
    if unit.queued or unit.state in STARTING_STATES:
        return "restarting"
    return {"active": "healthy", "inactive": "stopped", "failed": "stopped"}.get(unit.state, "unknown")


def app_states(settings):
    deadline = time.monotonic() + PROBE_SECONDS
    probes = {app.id: _probes.submit(probe, app.address, deadline) for app in settings.apps if app.address}
    try:
        seen = units.show(settings.systemctl, [app.unit for app in settings.apps if app.unit])
    except Unavailable:
        seen = {}
    return [{"id": app.id, "name": app.name,
             "state": probes[app.id].result() if app.address else state_of_unit(seen.get(app.unit))}
            for app in settings.apps]
