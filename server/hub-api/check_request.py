#!/usr/bin/python3
"""The root-run checker: check_request.py <settings file>. A path unit starts it when a
request appears, so that the service itself needs no right to start a backup."""
import sys
import time

import handover
import units
from drives import block_of, take_survey
from files import log
from settings import SettingsError, load_settings
from values import Unavailable


def check(settings, clock=time):
    """Handles the waiting request, starting at most one backup. Says what it did."""
    try:
        wanted = handover.take_request(settings.spool_folder, settings.service_uid, int(clock.time()))
    except handover.Refused as why:
        return f"no backup started: {why}"
    # The unit to start comes from the settings, never from the request's text.
    drive = settings.backup_drive(wanted)
    if drive is None:
        return "no backup started: the request names no drive in the settings"
    survey = take_survey(settings, clock)
    # Every block again, leaving out this request: it is neither waiting nor too soon.
    too_soon = handover.stamped_recently(settings.checker_folder, drive.id, survey.now)
    blocked = block_of(survey.drives[drive.id], survey.backup_running, too_soon)
    if blocked:
        return f"no backup started for {drive.id}: {blocked}"
    # Stamped first, so that a failure here can't allow a second start.
    handover.write_stamp(settings.checker_folder, drive.id, survey.now)
    units.start(settings.systemctl, drive.unit)
    return f"started the backup for {drive.id}"


def main(arguments):
    if len(arguments) != 1:
        log("usage: check_request.py <settings file>")
        return 2
    try:
        log(check(load_settings(arguments[0])))
    except (SettingsError, Unavailable) as why:
        log(f"no backup started: {why}")
        return 1
    except OSError as error:
        log(f"no backup started: {error.strerror}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
