"""What systemd says about units, and the one start the root-run checker makes."""
import re
import subprocess
from dataclasses import dataclass

from values import Unavailable, moment

PROPERTIES = "LoadState,ActiveState,Job,InactiveExitTimestamp,LastTriggerUSec,TimersCalendar"
# A oneshot unit is "activating" for as long as it runs.
RUNNING_STATES = {"activating", "active", "reloading", "deactivating", "refreshing"}
KNOWN_STATES = RUNNING_STATES | {"inactive", "failed", "maintenance"}
SHOW_SECONDS, START_SECONDS = 0.8, 20


@dataclass(frozen=True)
class Unit:
    loaded: bool  # systemd has the unit's file
    state: str
    queued: bool  # a job for it waits to run
    started: int | None  # when it last left "inactive"
    triggered: int | None  # when its timer last fired
    calendar: tuple  # a timer's schedules

    @property
    def running(self):
        return self.queued or self.state in RUNNING_STATES


def _call(systemctl, arguments, seconds):
    try:
        # UTC and the C locale, so that times always read the same.
        return subprocess.run([systemctl, *arguments], capture_output=True, timeout=seconds, check=True,
                              env={"LC_ALL": "C", "TZ": "UTC"}).stdout.decode("utf-8", "replace")
    except (OSError, subprocess.SubprocessError):
        raise Unavailable("systemd did not answer") from None


def _timestamp(text):
    found = re.search(r"(\d{4}-\d\d-\d\d) (\d\d:\d\d:\d\d) UTC", text)
    return moment(f"{found[1]}T{found[2]}+00:00") if found else None


def _parse(block):
    lines = [line.partition("=") for line in block.splitlines()]
    values = {name: value for name, _, value in lines}
    state = values.get("ActiveState")
    if state not in KNOWN_STATES:
        raise Unavailable("systemd gave no state for a unit")
    return Unit(loaded=values.get("LoadState") in ("loaded", "masked"), state=state,
                queued=values.get("Job", "") not in ("", "0"),
                started=_timestamp(values.get("InactiveExitTimestamp", "")),
                triggered=_timestamp(values.get("LastTriggerUSec", "")),
                calendar=tuple(value for name, _, value in lines if name == "TimersCalendar"))


def show(systemctl, names):
    """Each unit by name, asked in the order given, which callers rely on."""
    if not names:
        return {}
    output = _call(systemctl, ["show", f"--property={PROPERTIES}", "--", *names], SHOW_SECONDS)
    blocks = output.strip("\n").split("\n\n")
    if len(blocks) != len(names):
        raise Unavailable("systemd did not answer for every unit")
    return {name: _parse(block) for name, block in zip(names, blocks)}


def start(systemctl, name):
    """Queues the unit's start without waiting for it to finish."""
    _call(systemctl, ["start", "--no-block", "--", name], START_SECONDS)
