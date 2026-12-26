"""What counts as a number, time or name when it comes from a file or a tool.
Anything else becomes None, which the API sends as "couldn't be read"."""
import math
import re
from datetime import datetime, timezone

EARLIEST_TIME, LATEST_TIME = 946684800, 4102444800  # the years 2000 and 2100
SNAPSHOT_NAME = r"[0-9]{4}-[0-9]{2}-[0-9]{2}_[0-9]{4}"


class Unavailable(Exception):
    """The facts can't be read. The message is fixed text: never a path or a tool's output."""


def number(value, low, high=None):
    """A whole number within range. Never a yes/no, NaN, text or one JSON can't hold exactly."""
    if type(value) not in (int, float) or (type(value) is float and not math.isfinite(value)):
        return None
    whole = round(value)
    # Other JSON readers hold whole numbers only up to 2**53 exactly.
    if abs(whole) > 2**53:
        return None
    return whole if whole >= low and (high is None or whole <= high) else None


def moment(value):
    """A time as unix seconds, from a number or from ISO 8601 text that says its zone."""
    if isinstance(value, str):
        try:
            parsed = datetime.fromisoformat(value)
        except ValueError:
            return None
        if parsed.tzinfo is None:
            return None
        value = parsed.timestamp()
    if type(value) not in (int, float) or not EARLIEST_TIME <= value <= LATEST_TIME:
        return None
    return int(value)


def snapshot_moment(value):
    """When a kept copy was made. The tools give its snapshot's name, in UTC, such as
    2000-01-31_2359. Any time `moment` reads is taken too."""
    if not isinstance(value, str) or not re.fullmatch(SNAPSHOT_NAME, value):
        return moment(value)
    try:
        named = datetime.strptime(value, "%Y-%m-%d_%H%M")
    except ValueError:
        return None
    return moment(named.replace(tzinfo=timezone.utc).timestamp())


def utc_text(seconds):
    """A time the way the API writes it, or None."""
    if seconds is None:
        return None
    return datetime.fromtimestamp(seconds, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def shown_text(value):
    """Text short and plain enough to send."""
    if isinstance(value, str) and 1 <= len(value) <= 200 and value.isprintable():
        return value
    return None


def space_of(used, total):
    """Used and total bytes, only when both make sense together."""
    total = number(total, 1)
    used = None if total is None else number(used, 0, total)
    return None if used is None else {"used_bytes": used, "total_bytes": total}
