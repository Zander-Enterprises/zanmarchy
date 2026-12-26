"""The made-up server that tests/hub-api.py checks server/hub-api against: the tools' files,
the drives' folders, a stand-in for systemd's tool and the running service."""
import dataclasses
import http.client
import importlib.util
import json
import os
import pwd
import socket
import sys
import tempfile
import threading
from datetime import datetime, timezone
from importlib.machinery import SourceFileLoader
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SOURCE = REPO / "server/hub-api"
# Some checks run the others again against deliberately broken copies of the service.
API_DIR = Path(os.environ.get("HUB_API_SOURCE", SOURCE))
sys.path.insert(0, str(API_DIR))

import api  # noqa: E402
import check_request  # noqa: E402
import settings  # noqa: E402
import web  # noqa: E402


def load_contract():
    """The contract's own checker, for its schema validator and rules between fields."""
    loader = SourceFileLoader("hub_api_contract", str(REPO / "tests/hub-api-contract"))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    loader.exec_module(module)
    return module


CONTRACT = load_contract()

TOKEN = "made-up-test-token-abcdefghij-0123456789"
SERIAL = "MADEUPSERIAL0042"
DRIVE_UUID = "made-up-filesystem-uuid"
PRIVATE_FILE = "secret-diary.txt"
DRIVES_PATH = "/api/v1/drives"
REQUEST_UNIT = "hub-api-request.service"
WATCH_UNIT = "hub-api-request.path"
APPS = ("notes", "mail", "git", "photos", "books", "passwords")


def at(text):
    """Unix seconds of a time written the API's way."""
    return int(datetime.fromisoformat(text).timestamp())


def iso(seconds):
    """A time the way the server's tools write it."""
    return datetime.fromtimestamp(seconds, timezone.utc).isoformat()


NOW = at("2026-05-30T16:30:00Z")


def backup_unit(letter):
    return f"example-backup@example_{letter}.service"


def backup_timer(letter):
    return f"example-backup@example_{letter}.timer"


def schedule(time_of_day, zone=" UTC"):
    return f"{{ OnCalendar=*-*-* {time_of_day}:00{zone} ; next_elapse=(made up) }}"


def error(code, blocked=None):
    return {"schema_version": 1, "error": {"code": code, "blocked": blocked}}


# A stand-in for systemd's tool: it answers from units.json and notes what it was asked.
STAND_IN = """#!/usr/bin/python3 -I
import json, sys, time
from pathlib import Path
here = Path(__file__).parent
state = json.loads((here / "units.json").read_text())
arguments = sys.argv[1:]
with (here / "calls.log").open("a") as calls:
    calls.write(json.dumps({"arguments": arguments,
                            "request_there": (here / "spool/request.json").exists()}) + "\\n")
mode = state["mode"]
if mode == "fail" or (mode == "fail-start" and arguments[0] == "start"):
    sys.exit(1)
if mode == "hang":
    time.sleep(5)
if mode == "slow":
    time.sleep(0.3)
names = arguments[arguments.index("--") + 1:]
if arguments[0] == "start":
    state["units"][names[0]]["Job"] = "7"
    (here / "units.json").write_text(json.dumps(state))
    sys.exit(0)
for position, name in enumerate(names):
    if position:
        print()
    for key, value in state["units"].get(name, {"LoadState": "not-found", "ActiveState": "inactive"}).items():
        for line in value if isinstance(value, list) else [value]:
            print(f"{key}={line}")
"""


class Clock:
    """The server's time, moved by hand."""

    def __init__(self):
        self.now, self.ticks, self.on_sleep = NOW, 1000.0, lambda: None

    def time(self):
        return self.now

    def monotonic(self):
        return self.ticks

    def sleep(self, seconds):
        self.on_sleep()

    def advance(self, seconds):
        self.now += seconds
        self.ticks += seconds


class World:
    """A made-up server. As built, it gives exactly the contract's healthy sample."""

    def __init__(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.clock = Clock()
        self.server = None
        for folder in ("proc/self", "state", "mounts", "spool", "checker", "gpu"):
            (self.root / folder).mkdir(parents=True)
        for folder in ("spool", "checker"):
            (self.root / folder).chmod(0o700)
        self.put("token", TOKEN + "\n", 0o400)
        self.put("systemctl", STAND_IN, 0o700)
        self.mounts, self.mounted = {}, set()
        self.add_mount("a", "example_a", "a")
        self.add_mount("b", "example_b", "b drive")  # a space, as a mount's name may have
        self.build_facts()
        self.drives = [self.drive_setting("a", "Backup A"), self.drive_setting("b", "Backup B")]
        self.apps = [{"id": app, "name": app.title(), "unit": f"example-{app}.service"} for app in APPS]
        self.gpu = None
        self.settings_changes = {}
        self.save()

    # --- The made-up facts

    def add_mount(self, key, source_id, folder_name=None):
        """A folder with a drive mounted on it, marked for `source_id`."""
        folder = self.root / "mounts" / (folder_name or key)
        folder.mkdir()
        self.mounts[key] = folder
        self.mounted.add(key)
        self.mark(key, source_id)

    def mark(self, key, source_id, text=None):
        """The marker: the drive's id, then its filesystem's UUID."""
        content = f"{source_id} {DRIVE_UUID}\n" if text is None else text
        self.put(self.mounts[key] / ".marker", content)

    def build_facts(self):
        def smart(model, temperature, hours, **more):
            return {"model": model, "serial": SERIAL, "passed": True, "bad_sectors": 0,
                    "temp": temperature, "hours": hours, **more}

        self.updated = NOW - 600
        self.status = {
            "example_main": {"role": "main", "total": 10**12, "used": 640 * 10**9,
                             "smart": smart("Slate S2", 38, 4280, wear=6)},
        }
        self.records, self.checks = {}, {}
        self.units = {"mode": "", "units": {REQUEST_UNIT: self.idle(),
                                            WATCH_UNIT: {"LoadState": "loaded", "ActiveState": "active"}}}
        for letter, hour, used in (("a", "02", 1300), ("b", "14", 1100)):
            self.status[f"example_{letter}"] = {
                "role": "backup", "total": 2 * 10**12, "used": used * 10**9, "setup": True, "mounted": True,
                "copies": 30, "oldest": f"2026-05-01_{hour}00", "newest": f"2026-05-30_{hour}00",
                "smart": smart("Slate H2", 34, 2160, wear=None)}
            self.records[letter] = self.record("ok", f"2026-05-30T{hour}:00:00Z", f"2026-05-30T{hour}:30:00Z")
            self.checks[letter] = {"t": at("2026-05-01T06:00:00Z") + 0.65, "ok": True, "detail": PRIVATE_FILE}
            self.units["units"][backup_unit(letter)] = self.idle()
            self.units["units"][backup_timer(letter)] = {
                "LoadState": "loaded", "ActiveState": "active",
                "LastTriggerUSec": f"Sat 2026-05-30 {hour}:00:00 UTC",
                "TimersCalendar": schedule(f"{hour}:00")}
        for app in APPS:
            self.units["units"][f"example-{app}.service"] = {"LoadState": "loaded", "ActiveState": "active"}

    @staticmethod
    def idle():
        return {"LoadState": "loaded", "ActiveState": "inactive"}

    @staticmethod
    def record(result, started, finished, last_good=None, message=""):
        return {"drive": "made-up", "started": iso(at(started)), "finished": iso(at(finished)), "seconds": 1800,
                "result": result, "message": message or f"copied {PRIVATE_FILE}", "snapshot": "made-up",
                "last_good": iso(at(last_good or finished))}

    def forget_unplugged(self, letter):
        """What the tools write about a drive once they see it is gone."""
        entry = self.status[f"example_{letter}"]
        for name in ("total", "used", "copies", "oldest", "newest"):
            entry.pop(name)
        entry.update(mounted=False, smart=None)
        self.save()

    # --- The files

    def drive_setting(self, letter, name):
        return {"id": f"backup-{letter}", "name": name, "source_id": f"example_{letter}",
                "unit": backup_unit(letter), "timer": backup_timer(letter),
                "mount": str(self.mounts[letter]), "marker": ".marker"}

    def put(self, name, text, mode=0o600):
        path = self.root / name
        if path.exists():
            path.chmod(0o600)
        path.write_text(text)
        path.chmod(mode)
        return path

    def settings_text(self):
        values = {
            "listen_address": "127.0.0.1", "port": 8470, "token_file": str(self.root / "token"),
            "service_user": pwd.getpwuid(os.getuid()).pw_name, "spool_folder": str(self.root / "spool"),
            "checker_folder": str(self.root / "checker"), "status_file": str(self.root / "state/status.json"),
            "records_folder": str(self.root / "state"), "request_unit": REQUEST_UNIT, "watch_unit": WATCH_UNIT,
            "systemctl": str(self.root / "systemctl"), "proc_folder": str(self.root / "proc"),
            **self.settings_changes}
        tables = [("[main_drive]", {"name": "Main SSD", "source_id": "example_main"}),
                  ("[reasons]", {"drive_too_small": ["Too Small"], "no_space": ["no space left"],
                                 "drive_unavailable": ["not mounted"],
                                 "some_files_unreadable": ["permission denied"]})]
        tables += [("[[backup_drives]]", drive) for drive in self.drives]
        tables += [("[[apps]]", app) for app in self.apps]
        tables += [("[gpu]", self.gpu)] if self.gpu else []
        lines = [f"{name} = {json.dumps(value)}" for name, value in values.items()]
        for header, table in tables:
            lines += [header] + [f"{name} = {json.dumps(value)}" for name, value in table.items()]
        return "\n".join(lines) + "\n"

    def status_text(self):
        status = {"drives": [{"id": key, **value} for key, value in self.status.items()]}
        if self.updated is not None:
            status["updated"] = self.updated if isinstance(self.updated, str) else iso(self.updated)
        return json.dumps(status)

    def save(self):
        """Writes every made-up file from what the world now holds."""
        self.put("config.toml", self.settings_text())
        self.put("state/status.json", self.status_text())
        for folder_name, records in (("last", self.records), ("scrub", self.checks)):
            for letter, record in records.items():
                path = self.root / f"state/{folder_name}-example_{letter}.json"
                if record is None:
                    path.unlink(missing_ok=True)
                else:
                    self.put(path, record if isinstance(record, str) else json.dumps(record))
        self.put("units.json", json.dumps(self.units))
        lines = [f"30 1 8:1 / {str(self.mounts[key]).replace(' ', chr(92) + '040')} rw - ext4 made-up rw"
                 for key in sorted(self.mounted)]
        self.put("proc/self/mountinfo", "\n".join(lines) + "\n")

    # --- Changes the checks make

    def unit(self, name, **properties):
        self.units["units"].setdefault(name, self.idle()).update(properties)
        self.save()

    def running(self, letter, since="Sat 2026-05-30 16:10:00 UTC"):
        self.unit(backup_unit(letter), ActiveState="activating", InactiveExitTimestamp=since)

    def stopped(self, letter):
        self.unit(backup_unit(letter), ActiveState="inactive", Job="")

    def smart(self, source, **changes):
        self.status[source]["smart"].update(changes)
        self.save()

    def calls(self, verb=None):
        path = self.root / "calls.log"
        lines = path.read_text().splitlines() if path.exists() else []
        calls = [json.loads(line) for line in lines]
        return [call for call in calls if verb in (None, call["arguments"][0])]

    def load(self):
        return settings.load_settings(str(self.root / "config.toml"))

    # --- The running service

    def serve(self, connection_seconds=web.CONNECTION_SECONDS):
        """Starts (or restarts) the service on a free port of the wall's loopback."""
        self.stop_serving()
        config = dataclasses.replace(self.load(), port=0)
        self.server = web.Server(api.Api(config, self.clock), TOKEN.encode(), connection_seconds)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, args=(0.05,), daemon=True).start()

    def stop_serving(self):
        if self.server:
            self.server.shutdown()
            self.server.server_close()
            self.server = None

    def close(self):
        self.stop_serving()
        self.temporary.cleanup()

    def assert_nothing_private(self, data):
        # PRIVATE_FILE stands for the tools' messages: the made-up ones name it.
        for private in (SERIAL, DRIVE_UUID, PRIVATE_FILE, TOKEN, str(self.root)):
            assert private.lower().encode() not in data.lower(), f"{private!r} was let out"

    def judge(self, method, path, status, data):
        """The body, once it fits the schema and the contract's rules."""
        self.assert_nothing_private(data)
        if method == "HEAD":
            assert data == b""
            return None

        def decimal(text):
            raise AssertionError(f"a number with a decimal point: {text}")

        body = json.loads(data, parse_float=decimal)
        if status >= 400:
            name = "error_answer"
        elif method == "POST":
            name = "started_answer" if status == 202 else "confirm_answer"
        else:
            name = path.rsplit("/", 1)[1] + "_answer"
        problems = CONTRACT.errors(body, {"$ref": f"#/$defs/{name}"})
        if name == "drives_answer" and not problems:
            problems = CONTRACT.drives_errors(body)
        assert not problems, f"{method} {path} {status}: {problems}"
        return body

    def call(self, method, path, body=None, token=TOKEN, headers=None):
        if self.server is None:
            self.serve()
        sent = dict(headers or {})
        if token is not None:
            sent["Authorization"] = f"Bearer {token}"
        if body is not None and not isinstance(body, bytes):
            body = json.dumps(body).encode()
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            connection.request(method, path, body=body, headers=sent)
            response = connection.getresponse()
            return response.status, self.judge(method, path, response.status, response.read())
        finally:
            connection.close()

    def raw(self, data):
        """Sends exactly these bytes and returns everything that comes back."""
        if self.server is None:
            self.serve()
        with socket.create_connection(("127.0.0.1", self.port), timeout=10) as connection:
            connection.sendall(data)
            answer = b""
            while part := connection.recv(4096):
                answer += part
        self.assert_nothing_private(answer)
        return answer

    def drive(self, letter="a"):
        status, body = self.call("GET", DRIVES_PATH)
        assert status == 200, (status, body)
        return body["backups"]["ab".index(letter)]

    def ask(self, letter="a"):
        return self.call("POST", f"{DRIVES_PATH}/backup-{letter}/backup", {})

    def confirm(self, code, letter="a"):
        return self.call("POST", f"{DRIVES_PATH}/backup-{letter}/backup", {"confirmation": code})

    def confirmation(self, letter="a"):
        status, body = self.ask(letter)
        assert status == 200, (status, body)
        return body["confirmation"]

    def request(self, drive="backup-a", requested_at=None, text=None):
        """Leaves a request in the spool, as the service or an attacker would."""
        at_time = self.clock.now if requested_at is None else requested_at
        content = text if text is not None else json.dumps({"drive": drive, "requested_at": at_time})
        return self.put("spool/request.json", content)

    def check(self):
        return check_request.check(self.load(), self.clock)
