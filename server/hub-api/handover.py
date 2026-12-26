"""Back up now, between the service and the root-run checker: the one-use confirmation,
the request file, and the stamps that stop a second request within five minutes."""
import hmac
import json
import os
import re
import secrets
import threading

from files import json_object, read_small, write_atomically
from values import Unavailable

CONFIRM_SECONDS = 60
REQUEST_SECONDS = 2 * 60  # an older request is thrown away
REPEAT_SECONDS = 5 * 60
AHEAD_SECONDS = 5  # a request dated further ahead than this is thrown away
REQUEST_NAME, REQUEST_LIMIT = "request.json", 256
CONFIRMATION = r"[A-Za-z0-9_-]{32,64}"


class Refused(Exception):
    """Why the checker takes a request no further. Fixed words, nothing from the file."""


class Confirmations:
    """At most one per drive, held in memory, so a restart forgets them all.
    Its own lock guards it, so a confirmation is spent even if the one-step lock times out."""

    def __init__(self, clock):
        self.clock = clock
        self.held = {}  # drive id: (confirmation, monotonic time it ends)
        self.lock = threading.Lock()

    def cancel(self, drive_id):
        with self.lock:
            self.held.pop(drive_id, None)

    def issue(self, drive_id):
        """A new confirmation and the server's time when it ends."""
        code = secrets.token_urlsafe(32)
        with self.lock:
            self.held[drive_id] = (code, self.clock.monotonic() + CONFIRM_SECONDS)
        return code, int(self.clock.time()) + CONFIRM_SECONDS

    def use_up(self, code, drive_id):
        """Spends the confirmation, wherever it is presented. True if it counts for this drive."""
        if not re.fullmatch(CONFIRMATION, code):
            return False
        with self.lock:
            for holder, (held, until) in list(self.held.items()):
                if hmac.compare_digest(held.encode(), code.encode()):
                    del self.held[holder]
                    return holder == drive_id and self.clock.monotonic() < until
        return False


# --- Stamps: when a drive's last request was

def write_stamp(folder, drive_id, now):
    write_atomically(os.path.join(folder, f"last-{drive_id}"), str(now).encode())


def stamped_recently(folder, drive_id, now):
    try:
        written = int(read_small(os.path.join(folder, f"last-{drive_id}"), 32, follow=False)[0])
    except FileNotFoundError:
        return False
    except (OSError, ValueError):
        raise Unavailable("the time of the last request can't be read") from None
    return abs(now - written) < REPEAT_SECONDS


# --- The request file

def parse_request(data):
    """(drive id, time) from exactly the request the service writes, else None."""
    request = json_object(data)
    if request is None or set(request) != {"drive", "requested_at"}:
        return None
    drive_id, requested_at = request["drive"], request["requested_at"]
    if not isinstance(drive_id, str) or type(requested_at) is not int:
        return None
    return drive_id, requested_at


def is_fresh(requested_at, now):
    return -AHEAD_SECONDS <= now - requested_at <= REQUEST_SECONDS


def hand_over(spool, drive_id, now):
    """Leaves the request for the checker. The stamp goes first: if the request then
    can't be written, a retry waits, which is the safe way round."""
    try:
        write_stamp(spool, drive_id, now)
        request = json.dumps({"drive": drive_id, "requested_at": now}).encode()
        write_atomically(os.path.join(spool, REQUEST_NAME), request)
    except OSError:
        raise Unavailable("the request can't be written") from None


def request_waiting(spool, now):
    """Whether a request is still to be handled."""
    try:
        data = read_small(os.path.join(spool, REQUEST_NAME), REQUEST_LIMIT, follow=False)[0]
    except FileNotFoundError:
        return False
    except OSError:
        raise Unavailable("the request file can't be read") from None
    request = parse_request(data)
    return request is not None and is_fresh(request[1], now)


def discard(path):
    """Removes whatever has the request's name, without following it."""
    try:
        os.unlink(path)
    except FileNotFoundError:
        raise Refused("the request was already taken") from None
    except IsADirectoryError:
        os.rename(path, f"{path}.refused-{secrets.token_hex(8)}")


def take_request(spool, owner, now):
    """Removes the request and returns the drive id it names. The file is treated as
    hostile: anything but a sound request from the service's user raises Refused."""
    path = os.path.join(spool, REQUEST_NAME)
    try:
        data, status = read_small(path, REQUEST_LIMIT, follow=False)
    except FileNotFoundError:
        raise Refused("there is no request") from None
    except OSError:
        data, status = b"", None
    discard(path)  # gone before anything starts, so one request starts at most one backup
    if status is None:
        raise Refused("the request is not a small regular file")
    if status.st_uid != owner:
        raise Refused("another user owns the request")
    if status.st_nlink != 1:
        raise Refused("the request has a second name")
    request = parse_request(data)
    if request is None:
        raise Refused("the file does not hold a request")
    if not is_fresh(request[1], now):
        raise Refused("the request is too old")
    return request[0]
