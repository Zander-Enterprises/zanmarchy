"""Reading and writing the small files the service works with, without hanging or
half-written results."""
import contextlib
import json
import os
import stat
import sys
import tempfile

RECORD_LIMIT = 1024 * 1024
MISSING = object()  # there is no such file, which is not the same as one that can't be read


def log(message):
    """One line for the journal. Callers pass fixed words and configured ids only."""
    print(message, file=sys.stderr, flush=True)


def read_small(path, limit, follow=True):
    """The bytes and status of a regular file of at most `limit` bytes. Raises OSError."""
    # Non-blocking, so a pipe under this name can't stall the caller.
    flags = os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC | (0 if follow else os.O_NOFOLLOW)
    descriptor = os.open(path, flags)
    try:
        status = os.fstat(descriptor)
        if not stat.S_ISREG(status.st_mode):
            raise OSError("not a regular file")
        with os.fdopen(descriptor, "rb", closefd=False) as file:
            data = file.read(limit + 1)
    finally:
        os.close(descriptor)
    if len(data) > limit:
        raise OSError("too large")
    return data, status


def _without_repeats(pairs):
    names = [name for name, _ in pairs]
    if len(set(names)) != len(names):
        raise ValueError("a name is there twice")
    return dict(pairs)


def json_object(data):
    """The JSON object in these bytes, or None for anything else."""
    try:
        value = json.loads(data.decode("utf-8"), object_pairs_hook=_without_repeats)
    except (ValueError, RecursionError):
        return None
    return value if isinstance(value, dict) else None


def read_record(path):
    """A tool's JSON file: MISSING if there is no file, None if it can't be read."""
    try:
        data = read_small(path, RECORD_LIMIT)[0]
    except FileNotFoundError:
        return MISSING
    except OSError:
        return None
    return json_object(data)


def write_atomically(path, data):
    """Puts the whole file in place at once, readable only by its writer."""
    descriptor, temporary = tempfile.mkstemp(prefix=".new-", dir=os.path.dirname(path))
    try:
        with os.fdopen(descriptor, "wb") as file:
            file.write(data)
            file.flush()
            os.fsync(file.fileno())
        os.replace(temporary, path)
    finally:
        with contextlib.suppress(FileNotFoundError):
            os.unlink(temporary)
