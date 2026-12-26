"""The drives: what the server's tools recorded, what is true right now, each backup
drive's state and why a backup to it would be refused. docs/hub-api.md has the rules."""
import os
import re
from dataclasses import dataclass
from datetime import datetime, timezone
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

import units
from files import MISSING, read_record, read_small
from settings import REASONS
from values import Unavailable, moment, number, shown_text, snapshot_moment, space_of, utc_text

MARKER_LIMIT = 1024
STALE_SECONDS = 2 * 60 * 60  # how old the hourly file's figures may be
OVERDUE_SECONDS = 36 * 60 * 60
AHEAD_SECONDS = 60  # how far in the future a file may be dated before it is stale
RESULTS = {"ok": "completed", "warning": "completed_with_warnings", "failed": "failed"}
UNKNOWN_RUN = {"result": "unknown", "reason": None, "started_at": None, "finished_at": None}
UNREAD_HARDWARE = {"model": None, "health": "unknown", "temperature_c": None, "hours_on": None,
                   "wear_percent": None}


@dataclass(frozen=True)
class Status:
    """The hourly file: each drive's entry, and when its figures were gathered."""
    entries: dict
    updated: int | None  # what the file itself says

    def fresh(self, source_id, now):
        """The drive's entry, or nothing if the figures are too old or dated ahead."""
        if self.updated is None or not -AHEAD_SECONDS <= now - self.updated <= STALE_SECONDS:
            return {}
        return self.entries.get(source_id, {})


@dataclass(frozen=True)
class Survey:
    """One look at the drives. `drives` holds each backup drive's facts by id."""
    now: int
    main: dict
    drives: dict
    request_unit_running: bool
    backup_running: bool
    watched: bool  # a new request would be noticed


# --- The hourly file

def read_status(settings):
    record = read_record(settings.status_file)
    listed = record.get("drives") if isinstance(record, dict) else None
    if not isinstance(listed, list):
        return Status({}, None)
    return Status({entry["id"]: entry for entry in listed
                   if isinstance(entry, dict) and isinstance(entry.get("id"), str)}, moment(record.get("updated")))


def health_of(smart):
    passed, bad_sectors = smart.get("passed"), smart.get("bad_sectors")
    if passed is False or number(bad_sectors, 1) is not None:
        return "failing"
    if passed is True and (bad_sectors is None or number(bad_sectors, 0) == 0):
        return "passed"
    return "unknown"


def model_of(smart):
    """The model's name, unless it isn't plain text or holds the serial number."""
    model, serial = shown_text(smart.get("model")), smart.get("serial")
    if model and isinstance(serial, str) and serial and serial.lower() in model.lower():
        return None
    return model


def read_hardware(smart):
    if not isinstance(smart, dict):
        return dict(UNREAD_HARDWARE)
    return {"model": model_of(smart), "health": health_of(smart),
            "temperature_c": number(smart.get("temp"), -50, 150), "hours_on": number(smart.get("hours"), 0),
            "wear_percent": number(smart.get("wear"), 0, 255)}


def main_drive(settings, status, now):
    entry = status.fresh(settings.main_drive.source_id, now)
    return {"name": settings.main_drive.name, "hardware": read_hardware(entry.get("smart")),
            "space": space_of(entry.get("used"), entry.get("total"))}


# --- What is true right now

def mount_points(proc_folder):
    try:
        with open(os.path.join(proc_folder, "self/mountinfo"), encoding="utf-8", errors="surrogateescape") as file:
            lines = file.read().splitlines()
        # The fifth field is where it is mounted, with spaces and such written as \ooo.
        return {re.sub(r"\\([0-7]{3})", lambda code: chr(int(code[1], 8)), line.split(" ")[4])
                for line in lines}
    except (OSError, IndexError):
        raise Unavailable("the list of mounts can't be read") from None


def marked_id(drive):
    """The drive id on the marker of what is mounted there (its first word; the filesystem's
    UUID follows). None if there is no marker."""
    try:
        words = read_small(os.path.join(drive.mount, drive.marker), MARKER_LIMIT)[0].split()
    except FileNotFoundError:
        return None
    except OSError:
        raise Unavailable("a drive's marker can't be read") from None
    return words[0] if words else b""


def connection_of(drive, entry, record, mounts):
    """Whether the drive is there and prepared. The mount and the drive's marker are
    looked at now; only an absent drive is judged by what was recorded before."""
    if drive.mount in mounts:
        named = marked_id(drive)
        if named is None:
            return "not_set_up"
        if named == drive.source_id.encode():
            return "connected"
    # Nothing is mounted there, or another drive is: this one is absent.
    set_up = entry.get("setup")
    copied_before = isinstance(record, dict) and moment(record.get("last_good")) is not None
    if set_up is True or copied_before:
        return "not_connected"
    if set_up is False:
        return "not_set_up"
    raise Unavailable("nothing says whether an absent drive was set up")


def copy_of(unit):
    if not unit.running:
        return None
    # A start that is only queued has no time yet: the unit's is the run before.
    started = unit.started if unit.state in units.RUNNING_STATES else None
    return {"started_at": utc_text(started), "progress_percent": None}


def daily_at(timer, now):
    """When the timer's daily schedule starts, in UTC. None if it isn't a single daily one."""
    if timer.state != "active" or len(timer.calendar) != 1:
        return None
    found = re.search(r"OnCalendar=\*-\*-\* (\d\d):(\d\d):\d\d(?: (\S+))? ;", timer.calendar[0])
    if not found:
        return None
    hour, minute, zone_name = found.groups()
    try:
        zone = ZoneInfo(zone_name) if zone_name else None  # none means the server's own zone
    except (ZoneInfoNotFoundError, ValueError):
        return None
    local = datetime.fromtimestamp(now, zone).replace(hour=int(hour), minute=int(minute))
    return local.astimezone(timezone.utc).strftime("%H:%M")


# --- What earlier runs left behind

def reason_for(message, reasons):
    """A reason code for the tool's message. The message itself is never passed on."""
    text = message.lower() if isinstance(message, str) else ""
    return next((reason for reason in REASONS if any(words in text for words in reasons.get(reason, ()))),
                "other")


def missed_by_record(unit, timer, finished):
    """Whether the latest run left no record: the unit failed after it, or the timer
    fired after it while the unit is not running."""
    if unit.state == "failed" and (
            finished is MISSING or unit.started is None
            or finished is None or finished < unit.started - 1):
        return True
    timer_fired = not unit.running and timer.triggered is not None
    if not timer_fired:
        return False
    return finished is MISSING or (finished is not None and timer.triggered > finished + 1)


def last_run(record, unit, timer, reasons):
    """The run to report, and when the last one that made a copy ended."""
    if record is MISSING:
        missed = missed_by_record(unit, timer, MISSING)
        return (dict(UNKNOWN_RUN) if missed else None), None
    if record is None:
        return dict(UNKNOWN_RUN), None
    last_good = moment(record.get("last_good"))
    result = record.get("result")
    result = RESULTS.get(result) if isinstance(result, str) else None  # "skipped" gives None
    started, finished = moment(record.get("started")), moment(record.get("finished"))
    if result is None or missed_by_record(unit, timer, finished):
        return dict(UNKNOWN_RUN), last_good
    if result != "failed":
        if finished is None:
            return dict(UNKNOWN_RUN), last_good
        last_good = finished
    reason = None if result == "completed" else reason_for(record.get("message"), reasons)
    return {"result": result, "reason": reason, "started_at": utc_text(started),
            "finished_at": utc_text(finished)}, last_good


def read_check(record, now):
    if record is MISSING:
        return None
    record = record or {}
    finished = moment(record.get("t"))
    if finished is not None and finished > now:
        finished = None
    if record.get("ok") is False:
        return {"result": "errors_found", "finished_at": utc_text(finished)}
    if record.get("ok") is True and finished is not None:
        return {"result": "passed", "finished_at": utc_text(finished)}
    return {"result": "unknown", "finished_at": None}


def kept_copies(entry, now):
    count = number(entry.get("copies"), 0)
    if count is None:
        return None

    def past(value):
        at = snapshot_moment(value)
        return utc_text(at) if at is not None and at <= now else None

    return {"count": count, "oldest_at": past(entry.get("oldest")), "newest_at": past(entry.get("newest"))}


# --- One drive, then all of them

def drive_facts(drive, settings, seen, status, record, scrub, mounts, now):
    """Everything about one backup drive except its state and its block."""
    connection = connection_of(drive, status.entries.get(drive.source_id, {}), record, mounts)
    facts = {"id": drive.id, "name": drive.name, "daily_at": None, "connection": connection,
             "hardware": dict(UNREAD_HARDWARE), "space": None, "last_good_at": None, "last_run": None,
             "copy": copy_of(seen[drive.unit]), "kept_copies": None, "read_check": None}
    if connection == "not_set_up":
        return facts
    present = connection == "connected"
    fresh = status.fresh(drive.source_id, now)
    run, last_good = last_run(record, seen[drive.unit], seen[drive.timer], settings.reasons)
    facts.update(daily_at=daily_at(seen[drive.timer], now), last_run=run, last_good_at=utc_text(last_good),
                 read_check=read_check(scrub, now))
    if present:
        facts.update(hardware=read_hardware(fresh.get("smart")),
                     space=space_of(fresh.get("used"), fresh.get("total")),
                     kept_copies=kept_copies(fresh, now))
    elif drive.mount not in mounts:
        # An unplugged drive may keep the copies it was last known to hold, however old.
        # (With another drive in its place, the figures could be that drive's.)
        facts.update(kept_copies=kept_copies(status.entries.get(drive.source_id, {}), now))
    return facts


def take_survey(settings, clock):
    drives = settings.backup_drives
    # One call, answered in this order: the request unit comes before the backups, so a
    # backup it has just started already shows among them. The timers come before the
    # backups too, so a timer firing between the two can't make a run look cut off.
    required = [settings.request_unit] + [drive.timer for drive in drives] + [drive.unit for drive in drives]
    seen = units.show(settings.systemctl, required + [settings.watch_unit])
    # Without its timer, a run that was cut off would go unnoticed.
    if not all(seen[name].loaded for name in required):
        raise Unavailable("a unit named in the settings isn't installed")
    # Files are read after the units: a run that has ended has written its record.
    status = read_status(settings)
    records = {drive.id: [read_record(os.path.join(settings.records_folder, f"{kind}-{drive.source_id}.json"))
                          for kind in ("last", "scrub")]
               for drive in drives}
    mounts = mount_points(settings.proc_folder)
    now = int(clock.time())
    return Survey(now=now, main=main_drive(settings, status, now),
                  drives={drive.id: drive_facts(drive, settings, seen, status, *records[drive.id], mounts, now)
                          for drive in drives},
                  request_unit_running=seen[settings.request_unit].running,
                  backup_running=any(seen[drive.unit].running for drive in drives),
                  watched=seen[settings.watch_unit].state == "active")


def state_of(drive, now):
    """The first state that applies, in the order docs/hub-api.md gives them."""
    if drive["connection"] != "connected":
        return drive["connection"]
    health = drive["hardware"]["health"]
    run = drive["last_run"]["result"] if drive["last_run"] else None
    check = drive["read_check"]["result"] if drive["read_check"] else None
    last_good = moment(drive["last_good_at"])
    recent = last_good is not None and 0 <= now - last_good <= OVERDUE_SECONDS
    order = (
        ("failing", health == "failing"),
        ("read_errors", check == "errors_found"),
        ("copying", drive["copy"] is not None),
        ("failed", run == "failed"),
        ("overdue", not recent),
        ("incomplete", run == "completed_with_warnings"),
        ("unknown", "unknown" in (health, run, check)),
    )
    return next((state for state, applies in order if applies), "healthy")


def block_of(drive, copy_running, too_soon):
    """Why Back up now would be refused: the first reason that applies, or None. The read
    check runs inside the backup's unit, so this server only ever says copy_running."""
    if drive["connection"] != "connected":
        return drive["connection"]
    if drive["hardware"]["health"] == "failing":
        return "failing"
    if copy_running:
        return "copy_running"
    space = drive["space"]
    if space and (space["total_bytes"] - space["used_bytes"]) * 100 < space["total_bytes"]:
        return "no_space"
    return "too_soon" if too_soon else None
