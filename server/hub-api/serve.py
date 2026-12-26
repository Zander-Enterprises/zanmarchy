#!/usr/bin/python3
"""Starts the hub server API: serve.py <settings file>. docs/hub-server.md installs it."""
import os
import stat
import sys

from api import Api
from files import log
from settings import SettingsError, load_settings, load_token
from web import Server


def check_spool(folder):
    """The request folder must be this user's alone, or others could ask for backups."""
    try:
        status = os.lstat(folder)
    except OSError:
        raise SettingsError("the spool folder is missing") from None
    if not stat.S_ISDIR(status.st_mode) or status.st_uid != os.geteuid() or status.st_mode & 0o077:
        raise SettingsError("the spool folder must belong to the service's user and give nobody else access")


def prepare(settings_path):
    """The server, listening, once every setting and file it depends on is sound."""
    settings = load_settings(settings_path)
    check_spool(settings.spool_folder)
    return Server(Api(settings), load_token(settings.token_file))


def main(arguments):
    if len(arguments) != 1:
        log("usage: serve.py <settings file>")
        return 2
    try:
        server = prepare(arguments[0])
    except SettingsError as why:
        log(f"not starting: {why}")
        return 1
    except OSError as error:
        log(f"not starting: can't listen ({error.strerror})")
        return 1
    log("serving the hub server API")
    with server:
        server.serve_forever()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
