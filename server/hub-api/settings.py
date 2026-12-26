"""Every setting and the token, read and checked once at start.
config.example.toml says what each setting is for."""
import ipaddress
import os
import pwd
import re
import tomllib
from dataclasses import dataclass
from urllib.parse import urlsplit

from files import read_small
from values import shown_text

# Failure reasons the API knows besides "other", in the order they are looked for.
REASONS = ("drive_too_small", "no_space", "drive_unavailable", "some_files_unreadable")
MAX_BACKUP_DRIVES, MAX_APPS = 16, 64  # the schema's caps, which also keep answers small


class SettingsError(Exception):
    """Why the service won't start. Names the setting, never its value."""


@dataclass(frozen=True)
class MainDrive:
    name: str
    source_id: str


@dataclass(frozen=True)
class BackupDrive:
    id: str
    name: str
    source_id: str
    unit: str
    timer: str
    mount: str
    marker: str


@dataclass(frozen=True)
class App:
    id: str
    name: str
    unit: str | None = None
    address: tuple | None = None  # (host, port, path)


@dataclass(frozen=True)
class Gpu:
    name: str
    source: str
    device: str | None = None
    command: str | None = None


@dataclass(frozen=True)
class Settings:
    listen_address: str
    port: int
    token_file: str
    service_uid: int
    spool_folder: str
    checker_folder: str
    status_file: str
    records_folder: str
    request_unit: str
    watch_unit: str
    systemctl: str
    proc_folder: str
    main_drive: MainDrive
    backup_drives: tuple
    apps: tuple
    reasons: dict
    gpu: Gpu | None

    def backup_drive(self, drive_id):
        """The configured drive with this id, or None."""
        return next((drive for drive in self.backup_drives if drive.id == drive_id), None)


# --- One check for each kind of value; each raises ValueError

def matching(pattern):
    def check(value):
        if not isinstance(value, str) or not re.fullmatch(pattern, value):
            raise ValueError
        return value
    return check


public_id = matching(r"[a-z0-9][a-z0-9-]{0,31}")
source_id = matching(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,63}")
service_unit = matching(r"[A-Za-z0-9][A-Za-z0-9@_.:\\-]{0,200}\.service")
timer_unit = matching(r"[A-Za-z0-9][A-Za-z0-9@_.:\\-]{0,200}\.timer")
path_unit = matching(r"[A-Za-z0-9][A-Za-z0-9@_.:\\-]{0,200}\.path")


def label(value):
    if shown_text(value) is None:
        raise ValueError
    return value


def absolute_path(value):
    if not isinstance(value, str) or not value.startswith("/") or os.path.normpath(value) != value:
        raise ValueError
    return value


def path_on_drive(value):
    if not isinstance(value, str) or os.path.normpath(value) != value or value.split("/")[0] in ("", ".", ".."):
        raise ValueError
    return value


def port_number(value):
    if type(value) is not int or not 1 <= value <= 65535:
        raise ValueError
    return value


def listen_address(value):
    """Loopback or a private address. Never a wildcard or one the internet can reach."""
    address = ipaddress.ip_address(matching(r"[0-9A-Fa-f.:]+")(value))  # names are refused
    if address.is_loopback:
        return value
    if (address.is_global or address.is_unspecified or address.is_multicast or address.is_link_local
            or address.is_reserved or getattr(address, "ipv4_mapped", None)):
        raise ValueError
    return value


def health_address(value):
    """A plain http address on this machine, split into host, port and path."""
    parts = urlsplit(matching(r"http://[!-~]+")(value))
    if "@" in parts.netloc or parts.fragment or parts.port is None:
        raise ValueError
    if not ipaddress.ip_address(parts.hostname or "").is_loopback:
        raise ValueError
    path = (parts.path or "/") + (f"?{parts.query}" if parts.query else "")
    return parts.hostname, parts.port, path


# --- The tables of the file

def read_table(table, where, required, optional=None):
    """The table's values, each checked. An unknown or missing name is refused."""
    checks = {**required, **(optional or {})}
    if not isinstance(table, dict):
        raise SettingsError(f"{where} is not a table")
    for name in sorted(set(table) - set(checks)):
        raise SettingsError(f"{where} has an unknown setting: {name}")
    for name in sorted(set(required) - set(table)):
        raise SettingsError(f"{where} is missing the setting {name}")
    values = {}
    for name, value in table.items():
        try:
            values[name] = checks[name](value)
        except ValueError:
            raise SettingsError(f"{where}: the setting {name} is not allowed") from None
    return values


def read_list(tables, where, limit, read_one):
    if not isinstance(tables, list) or len(tables) > limit:
        raise SettingsError(f"{where} must be a list of at most {limit}")
    items = tuple(read_one(table) for table in tables)
    if len({item.id for item in items}) != len(items):
        raise SettingsError(f"{where}: two have the same id")
    return items


def read_backup_drive(table):
    return BackupDrive(**read_table(table, "backup_drives", {
        "id": public_id, "name": label, "source_id": source_id, "unit": service_unit, "timer": timer_unit,
        "mount": absolute_path, "marker": path_on_drive}))


def read_app(table):
    values = read_table(table, "apps", {"id": public_id, "name": label},
                        {"unit": service_unit, "address": health_address})
    if ("unit" in values) == ("address" in values):
        raise SettingsError("apps: each needs a unit or an address, not both")
    return App(**values)


def read_reasons(table):
    """The words in a tool's message that stand for each reason, lowercased."""
    def phrases(value):
        if not isinstance(value, list) or not all(isinstance(word, str) and word for word in value):
            raise ValueError
        return tuple(word.lower() for word in value)

    return read_table(table, "reasons", {}, {reason: phrases for reason in REASONS})


def read_gpu(table):
    values = read_table(table, "gpu", {"name": label, "source": matching("amd|nvidia")},
                        {"device": absolute_path, "command": absolute_path})
    needed = {"amd": "device", "nvidia": "command"}[values["source"]]
    if needed not in values:
        raise SettingsError(f"gpu is missing the setting {needed}")
    return Gpu(**values)


def user_id(value):
    try:
        return pwd.getpwnam(matching(r"[A-Za-z_][A-Za-z0-9_-]{0,31}")(value)).pw_uid
    except KeyError:
        raise ValueError from None


def read_settings(table):
    values = read_table(table, "the settings file", {
        "token_file": absolute_path, "service_user": user_id, "spool_folder": absolute_path,
        "checker_folder": absolute_path, "status_file": absolute_path, "records_folder": absolute_path,
        "request_unit": service_unit, "watch_unit": path_unit, "port": port_number,
        "main_drive": lambda value: MainDrive(**read_table(value, "main_drive",
                                                           {"name": label, "source_id": source_id})),
        "backup_drives": lambda value: read_list(value, "backup_drives", MAX_BACKUP_DRIVES, read_backup_drive),
    }, {
        "listen_address": listen_address, "systemctl": absolute_path, "proc_folder": absolute_path,
        "apps": lambda value: read_list(value, "apps", MAX_APPS, read_app),
        "reasons": read_reasons, "gpu": read_gpu,
    })
    sources = [values["main_drive"].source_id] + [drive.source_id for drive in values["backup_drives"]]
    if len(set(sources)) != len(sources):
        raise SettingsError("two drives have the same source_id")
    values["service_uid"] = values.pop("service_user")
    defaults = {"listen_address": "127.0.0.1", "systemctl": "/usr/bin/systemctl", "proc_folder": "/proc",
                "apps": (), "reasons": {}, "gpu": None}
    return Settings(**{**defaults, **values})


def load_settings(path):
    try:
        data, status = read_small(path, 256 * 1024)
        table = tomllib.loads(data.decode("utf-8"))
    except OSError:
        raise SettingsError("the settings file can't be read") from None
    except ValueError as error:
        raise SettingsError(f"the settings file is not valid TOML: {error}") from None
    # The root-run checker obeys this file, so only its owner may change it.
    if status.st_mode & 0o022:
        raise SettingsError("the settings file can be changed by others")
    # Only root or the service's user may own it; root runs the checker with its own rights.
    if status.st_uid not in (0, os.geteuid()):
        raise SettingsError("the settings file must belong to root or the service's user")
    return read_settings(table)


def load_token(path):
    """The token, from a file only this service's user can read."""
    try:
        data, status = read_small(path, 1024, follow=False)
    except OSError:
        raise SettingsError("the token file can't be read, or is a link") from None
    if status.st_uid != os.geteuid() or status.st_mode & 0o077:
        raise SettingsError("the token file must belong to the service's user and give nobody else access")
    token = data.removesuffix(b"\n")
    if not re.fullmatch(rb"[!-~]{32,512}", token) or len(set(token)) < 10:
        raise SettingsError("the token is too weak: use at least 32 random characters, without spaces")
    return token
