"""The API's answers: the three reads, and the two steps of Back up now."""
import threading
import time
from contextlib import contextmanager

import handover
from apps import app_states
from drives import block_of, state_of, take_survey
from files import log
from machine import server_figures
from values import Unavailable, utc_text

SCHEMA_VERSION = 1
LOCK_SECONDS = 1.0  # how long a second backup request waits for the first


class Refusal(Exception):
    """A request answered with one of the contract's error codes."""

    def __init__(self, status, code, blocked=None):
        super().__init__(code)
        self.status, self.code, self.blocked = status, code, blocked


def error_body(code, blocked=None):
    return {"schema_version": SCHEMA_VERSION, "error": {"code": code, "blocked": blocked}}


class Api:
    def __init__(self, settings, clock=time):
        self.settings = settings
        self.clock = clock
        self.confirmations = handover.Confirmations(clock)
        self.lock = threading.Lock()

    def answer(self, checked_at, fields):
        return {"schema_version": SCHEMA_VERSION, "checked_at": utc_text(checked_at), **fields}

    # --- Reads. Each takes the time after reading, so nothing read is newer than it.

    def server(self):
        figures = server_figures(self.settings, self.clock)
        return self.answer(int(self.clock.time()), figures)

    def apps(self):
        states = app_states(self.settings)
        return self.answer(int(self.clock.time()), {"apps": states})

    def drives(self):
        survey, busy = self.look()
        backups = []
        # State and block are worked out from the very facts this answer sends.
        for drive in self.settings.backup_drives:
            facts = survey.drives[drive.id]
            backups.append({**facts, "state": state_of(facts, survey.now),
                            "backup_blocked": block_of(facts, busy, self.too_soon(drive, survey.now))})
        return self.answer(survey.now, {"main": survey.main, "backups": backups})

    def look(self):
        """The drives now, and whether a copy runs or a request for one is waiting."""
        # The request file is read before systemd is asked: once it is gone, either the
        # checker's unit or the backup it started shows in what systemd says.
        waiting = handover.request_waiting(self.settings.spool_folder, int(self.clock.time()))
        survey = take_survey(self.settings, self.clock)
        return survey, waiting or survey.request_unit_running or survey.backup_running

    def too_soon(self, drive, now):
        return handover.stamped_recently(self.settings.spool_folder, drive.id, now)

    # --- Back up now

    def backup(self, drive, confirmation):
        """Asks (no confirmation yet) or confirms, as one step after any confirmation is spent."""
        if confirmation is not None and not self.confirmations.use_up(confirmation, drive.id):
            raise Refusal(409, "confirmation_invalid")
        with self.one_step():
            if confirmation is None:
                return self.ask(drive)
            return self.confirm(drive)

    @contextmanager
    def one_step(self):
        if not self.lock.acquire(timeout=LOCK_SECONDS):
            raise Unavailable("another backup request is still being handled")
        try:
            yield
        finally:
            self.lock.release()

    def refuse_if_blocked(self, drive):
        survey, busy = self.look()
        if not survey.watched:  # a request left now would never start anything
            raise Unavailable("nothing is watching for requests")
        blocked = block_of(survey.drives[drive.id], busy, self.too_soon(drive, survey.now))
        if blocked:
            raise Refusal(409, "backup_blocked", blocked)
        return survey

    def ask(self, drive):
        self.confirmations.cancel(drive.id)  # asking again cancels the one before
        survey = self.refuse_if_blocked(drive)
        code, expires = self.confirmations.issue(drive.id)
        return 200, {"schema_version": SCHEMA_VERSION, "confirmation": code, "expires_at": utc_text(expires),
                     "drive": {"id": drive.id, "name": drive.name,
                               "last_good_at": survey.drives[drive.id]["last_good_at"]}}

    def confirm(self, drive):
        survey = self.refuse_if_blocked(drive)
        handover.hand_over(self.settings.spool_folder, drive.id, survey.now)
        log(f"handed over a backup request for {drive.id}")
        return 202, {"schema_version": SCHEMA_VERSION, "drive_id": drive.id,
                     "requested_at": utc_text(survey.now)}
