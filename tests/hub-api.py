"""The checks of server/hub-api. Run them through tests/hub-api, which walls them in.
Everything here is made up and lives in a temporary folder."""
import contextlib
import dataclasses
import http.client
import http.server
import io
import json
import os
import pwd
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.append(str(Path(__file__).resolve().parent))
# The made-up server. It also puts the service's source on the path, so it comes first.
from hub_api_world import (  # noqa: E402
    API_DIR, APPS, DRIVES_PATH, NOW, PRIVATE_FILE, REQUEST_UNIT, SERIAL, SOURCE, TOKEN, WATCH_UNIT, World,
    at, backup_timer, backup_unit, error, iso, schedule)

import api  # noqa: E402
import check_request  # noqa: E402
import handover  # noqa: E402
import serve  # noqa: E402
import settings  # noqa: E402
import values  # noqa: E402
import web  # noqa: E402

FIXTURES = {path.stem: json.loads(path.read_text()) for path in sorted((SOURCE / "fixtures").glob("*.json"))}

class WorldTest(unittest.TestCase):
    """A fresh made-up server for each check, with the log kept and searched."""

    def setUp(self):
        self.log = io.StringIO()
        redirect = contextlib.redirect_stderr(self.log)
        redirect.__enter__()
        self.addCleanup(redirect.__exit__, None, None, None)
        self.world = World()
        self.addCleanup(self.world.close)
        self.addCleanup(lambda: self.world.assert_nothing_private(self.log.getvalue().encode()))


# --- Every sample of the contract gets its answer from the service

def copying(world):
    world.running("a")


def copying_without_a_time(world):
    world.unit(backup_unit("a"), ActiveState="activating")


def requested(world):
    handover.hand_over(str(world.root / "spool"), "backup-a", world.clock.now)


def not_connected(world):
    world.mounted.discard("a")
    world.save()


def not_set_up(world):
    (world.mounts["a"] / ".marker").unlink()


def failing(world):
    world.smart("example_a", passed=False)


def health_unknown(world):
    world.status["example_a"]["smart"] = {}
    world.save()


def last_run_unknown(world):
    world.records["a"]["result"] = "skipped"
    world.save()


def overdue(world):
    world.records["a"] = world.record("ok", "2026-05-29T02:00:00Z", "2026-05-29T02:30:00Z")
    world.status["example_a"].update(copies=29, newest="2026-05-29_0200")
    world.units["units"][backup_timer("a")]["LastTriggerUSec"] = "Fri 2026-05-29 02:00:00 UTC"
    world.save()


def failed(world):
    world.records["a"] = world.record("failed", "2026-05-30T02:00:00Z", "2026-05-30T02:10:00Z",
                                      "2026-05-29T02:30:00Z", f"{PRIVATE_FILE}: No space left on device")
    world.status["example_a"].update(used=2 * 10**12, copies=29, newest="2026-05-29_0200")
    world.save()


def incomplete(world):
    world.records["a"].update(result="warning", message=f"/made-up/{PRIVATE_FILE}: Permission denied")
    world.save()


def read_errors(world):
    world.checks["a"].update(ok=False, t=at("2026-05-30T06:00:00Z"))
    world.save()


def unavailable(world):
    world.units["mode"] = "fail"
    world.save()


def apps_as_drawn(world):
    world.unit("example-mail.service", ActiveState="activating")
    world.unit("example-books.service", ActiveState="inactive")


def apps_unreadable(world):
    del world.units["units"]["example-mail.service"]
    world.save()


def server_as_drawn(world):
    def stat(times):
        world.put("proc/stat", f"cpu  {times} 0 0 0 0\ncpu0 1 2 3 4\n")

    world.put("proc/uptime", "1569600.52 100.00\n")
    world.put("proc/meminfo", "MemTotal: 31250000 kB\nMemFree: 1 kB\nMemAvailable: 19531250 kB\n")
    stat("100 0 100 800")
    world.clock.on_sleep = lambda: stat("190 0 190 1620")
    for name, value in (("gpu_busy_percent", 24), ("mem_info_vram_used", 3 * 10**9),
                        ("mem_info_vram_total", 8 * 10**9)):
        world.put(f"gpu/{name}", f"{value}\n")
    world.gpu = {"name": "Slate G8", "source": "amd", "device": str(world.root / "gpu")}
    world.save()


def server_unreadable(world):
    (world.root / "state/status.json").unlink()


# What makes each sample's answer. Samples of requests for a backup have checks of their own.
SAMPLE_WORLDS = {
    "drives-healthy": None, "drives-copying": copying, "drives-copying-no-progress": copying_without_a_time,
    "drives-requested": requested, "drives-not-connected": not_connected, "drives-not-set-up": not_set_up,
    "drives-failing": failing, "drives-health-unknown": health_unknown,
    "drives-last-run-unknown": last_run_unknown, "drives-overdue": overdue, "drives-failed": failed,
    "drives-incomplete": incomplete, "drives-read-errors": read_errors, "unavailable": unavailable,
    "apps": apps_as_drawn, "apps-unreadable": apps_unreadable, "server": server_as_drawn,
    "server-unreadable": server_unreadable, "not-found": None, "method-not-allowed": None,
    "bad-request": None, "unauthorized": None,
}
BACKUP_SAMPLES = {"backup-ask", "backup-confirm", "backup-ask-blocked", "backup-confirm-blocked",
                  "backup-confirm-invalid"}


class Samples(WorldTest):
    def test_every_sample_has_a_check(self):
        self.assertEqual(set(FIXTURES), set(SAMPLE_WORLDS) | BACKUP_SAMPLES)

    def test_each_read_and_refusal_matches_its_sample(self):
        for name, arrange in SAMPLE_WORLDS.items():
            with self.subTest(name):
                world = World()
                self.addCleanup(world.close)
                if arrange:
                    arrange(world)
                sample = FIXTURES[name]
                request = sample["request"]
                token = None if name == "unauthorized" else TOKEN
                status, body = world.call(request["method"], request["path"], request["body"], token)
                expected = json.loads(json.dumps(sample["body"]))
                if name == "drives-copying":  # this server never knows how far a copy is
                    expected["backups"][0]["copy"]["progress_percent"] = None
                self.assertEqual((status, body), (sample["status"], expected))

    def test_the_two_steps_match_their_samples(self):
        status, body = self.world.ask()
        sample = FIXTURES["backup-ask"]["body"]
        self.assertEqual((status, {**body, "confirmation": None}), (200, {**sample, "confirmation": None}))
        self.world.clock.advance(30)
        status, started = self.world.confirm(body["confirmation"])
        self.assertEqual((status, started), (202, FIXTURES["backup-confirm"]["body"]))

    def test_the_refusals_match_their_samples(self):
        made_up = FIXTURES["backup-confirm-invalid"]["request"]["body"]["confirmation"]
        self.assertEqual(self.world.confirm(made_up), (409, FIXTURES["backup-confirm-invalid"]["body"]))
        self.world.running("b")
        self.assertEqual(self.world.ask(), (409, FIXTURES["backup-ask-blocked"]["body"]))
        # The sample is of a server that can tell a read check from a copy. This one can't.
        self.world.stopped("b")
        code = self.world.confirmation()
        self.world.running("b")
        self.assertEqual(self.world.confirm(code), (409, error("backup_blocked", "copy_running")))


# --- The door: token, method, path and body

class SignIn(WorldTest):
    def test_no_or_wrong_token_is_refused_before_anything_else(self):
        for method, path in (("GET", DRIVES_PATH), ("GET", "/nowhere"), ("DELETE", DRIVES_PATH),
                             ("POST", f"{DRIVES_PATH}/backup-a/backup"), ("HEAD", "/api/v1/server"),
                             ("MADEUP", "/api/v1/apps")):
            for token in (None, "", "x" * 40, TOKEN[:-1], TOKEN + "x"):
                with self.subTest(method=method, path=path, token=token):
                    status, body = self.world.call(method, path, token=token)
                    self.assertEqual(status, 401)
                    self.assertIn(body, (None, error("unauthorized")))
        self.assertEqual(self.world.calls(), [], "nothing may be read for a stranger")

    def test_only_the_exact_header_signs_in(self):
        for headers in ({"Authorization": f"bearer {TOKEN}"}, {"Authorization": TOKEN},
                        {"Authorization": f"Basic {TOKEN}"}, {"X-Authorization": f"Bearer {TOKEN}"}):
            with self.subTest(headers=headers):
                self.assertEqual(self.world.call("GET", DRIVES_PATH, token=None, headers=headers)[0], 401)
        twice = f"GET {DRIVES_PATH} HTTP/1.1\r\n" + f"Authorization: Bearer {TOKEN}\r\n" * 2 + "\r\n"
        self.assertTrue(self.world.raw(twice.encode()).startswith(b"HTTP/1.1 401 "))

    def test_a_request_too_garbled_to_check_is_unauthorized(self):
        many = "".join(f"X-{n}: 1\r\n" for n in range(200))
        for data in (b"nonsense\r\n\r\n", b"GET / HTTP/9.9\r\n\r\n", b"GET /" + b"a" * 8000 + b"\r\n\r\n",
                     f"GET / HTTP/1.1\r\n{many}\r\n".encode(), b"GET /api/v1/drives\r\n\r\n"):
            with self.subTest(data=data[:30]):
                answer = self.world.raw(data)
                self.assertTrue(answer.startswith(b"HTTP/1.1 401 "), answer[:40])
                self.assertEqual(json.loads(answer.split(b"\r\n\r\n", 1)[1]), error("unauthorized"))


class Routes(WorldTest):
    METHODS = ("GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT", "MADEUP")

    def test_every_other_method_is_refused(self):
        paths = {"/api/v1/server": "GET", "/api/v1/apps": "GET", DRIVES_PATH: "GET",
                 f"{DRIVES_PATH}/backup-a/backup": "POST"}
        for path, allowed in paths.items():
            for method in self.METHODS:
                if method == allowed:
                    continue
                with self.subTest(method=method, path=path):
                    status, body = self.world.call(method, path)
                    self.assertEqual(status, 405)
                    self.assertIn(body, (None, error("method_not_allowed")))

    def test_every_other_path_is_not_found(self):
        for path in ("/", "/api/v1", "/api/v1/", "/api/v1/server/", "/api/v1/server?x=1", "/api/v2/server",
                     f"{DRIVES_PATH}/", f"{DRIVES_PATH}/backup-a", f"{DRIVES_PATH}/backup-c/backup",
                     f"{DRIVES_PATH}/example_a/backup", f"{DRIVES_PATH}/../backup", "/api/v1/drives/backup-a/delete"):
            for method in ("GET", "POST", "DELETE"):
                with self.subTest(method=method, path=path):
                    self.assertEqual(self.world.call(method, path), (404, error("not_found")))

    def test_no_header_lets_a_website_read_an_answer(self):
        for request in (f"OPTIONS {DRIVES_PATH}", f"GET {DRIVES_PATH}"):
            answer = self.world.raw(f"{request} HTTP/1.1\r\nOrigin: https://example.org\r\n"
                                    f"Authorization: Bearer {TOKEN}\r\n\r\n".encode())
            names = [line.split(b":")[0].lower() for line in answer.split(b"\r\n\r\n")[0].split(b"\r\n")[1:]]
            self.assertEqual(names, [b"content-type", b"content-length", b"cache-control", b"connection"])

    def test_an_unexpected_exception_in_a_read_is_unavailable_without_its_text(self):
        secret = "made-up exception text"

        def explode(api_module):
            raise RuntimeError(secret)

        with mock.patch.dict(web.READS, {"/api/v1/server": explode}):
            status, body = self.world.call("GET", "/api/v1/server")
        self.assertEqual((status, body), (503, error("unavailable")))
        self.assertNotIn(secret, json.dumps(body))
        self.assertNotIn(secret, self.log.getvalue())


class Bodies(WorldTest):
    PATH = f"{DRIVES_PATH}/backup-a/backup"

    def test_anything_but_the_two_bodies_is_a_bad_request(self):
        bodies = (b"", b"{", b"[]", b'"x"', b"null", b'{"drive":"all"}', b'{"confirmation":5}',
                  b'{"confirmation":null}', b'{"confirmation":"a","extra":1}', b'{"confirmation":"a","confirmation":"b"}',
                  b"\xff{}", b"[" * 1024, b" " * 1023 + b"{}", b"x" * 50_000)
        for body in bodies:
            with self.subTest(body=body[:40], length=len(body)):
                self.assertEqual(self.world.call("POST", self.PATH, body), (400, error("bad_request")))
        self.assertFalse((self.world.root / "spool/request.json").exists())

    def test_a_body_of_exactly_the_limit_is_read(self):
        self.assertEqual(self.world.call("POST", self.PATH, b" " * 1022 + b"{}")[0], 200)

    def test_a_body_of_unclear_length_is_a_bad_request(self):
        head = f"POST {self.PATH} HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n"
        for extra in ("", "Content-Length: 2\r\nContent-Length: 2\r\n", "Content-Length: -2\r\n",
                      "Content-Length: two\r\n", "Content-Length: 2\r\nTransfer-Encoding: chunked\r\n",
                      "Content-Length: 99999999\r\n"):
            with self.subTest(extra=extra):
                answer = self.world.raw(f"{head}{extra}\r\n{{}}".encode())
                self.assertTrue(answer.startswith(b"HTTP/1.1 400 "), answer[:40])

    def test_a_body_shorter_than_its_content_length_is_a_bad_request(self):
        self.world.serve()
        request = (f"POST {self.PATH} HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n"
                   f"Content-Length: 3\r\n\r\n{{}}").encode()
        with socket.create_connection(("127.0.0.1", self.world.port), timeout=10) as connection:
            connection.sendall(request)
            connection.shutdown(socket.SHUT_WR)
            answer = b""
            while part := connection.recv(4096):
                answer += part
        self.world.assert_nothing_private(answer)
        head, _, body = answer.partition(b"\r\n\r\n")
        self.assertTrue(head.startswith(b"HTTP/1.1 400 "), answer[:40])
        self.assertEqual(json.loads(body), error("bad_request"))


# --- Back up now

class Confirmation(WorldTest):
    def test_a_confirmation_hands_over_one_request_and_starts_nothing(self):
        status, _ = self.world.confirm(self.world.confirmation())
        self.assertEqual(status, 202)
        request = self.world.root / "spool/request.json"
        self.assertEqual(json.loads(request.read_text()), {"drive": "backup-a", "requested_at": NOW})
        self.assertEqual(request.stat().st_mode & 0o777, 0o600)
        self.assertEqual({call["arguments"][0] for call in self.world.calls()}, {"show"})
        self.assertIn("handed over a backup request for backup-a", self.log.getvalue())

    def test_a_confirmation_works_once(self):
        code = self.world.confirmation()
        self.assertEqual(self.world.confirm(code)[0], 202)
        # At once, while it has not expired, so that only single use can refuse it.
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))

    def test_it_expires_after_sixty_seconds(self):
        code = self.world.confirmation()
        self.world.clock.advance(59)
        self.assertEqual(self.world.confirm(code)[0], 202)
        (self.world.root / "spool/request.json").unlink()
        self.world.clock.advance(handover.REPEAT_SECONDS)
        code = self.world.confirmation()
        self.world.clock.advance(60)
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))

    def test_the_wall_clock_going_back_does_not_extend_it(self):
        code = self.world.confirmation()
        self.world.clock.ticks += 61
        self.world.clock.now -= 3600
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))

    def test_asking_again_cancels_the_one_before(self):
        old, new = self.world.confirmation(), self.world.confirmation()
        self.assertEqual(self.world.confirm(old), (409, error("confirmation_invalid")))
        self.assertEqual(self.world.confirm(new)[0], 202)

    def test_asking_again_cancels_it_even_when_refused(self):
        code = self.world.confirmation()
        self.world.running("a")
        self.assertEqual(self.world.ask()[0], 409)
        self.world.stopped("a")
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))

    def test_it_is_for_one_drive_and_is_spent_on_another(self):
        code = self.world.confirmation("a")
        self.assertEqual(self.world.confirm(code, "b"), (409, error("confirmation_invalid")))
        self.assertEqual(self.world.confirm(code, "a"), (409, error("confirmation_invalid")))

    def test_it_is_spent_when_the_backup_is_refused(self):
        code = self.world.confirmation()
        self.world.running("a")
        self.assertEqual(self.world.confirm(code), (409, error("backup_blocked", "copy_running")))
        self.world.stopped("a")
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))

    def test_a_made_up_one_counts_for_nothing_and_spends_nothing(self):
        code = self.world.confirmation()
        for made_up in ("", "yes", "x" * 43, "é" * 40, "\ud800" * 40, "x" * 900):
            with self.subTest(made_up=made_up[:8]):
                self.assertEqual(self.world.confirm(made_up), (409, error("confirmation_invalid")))
        self.assertEqual(self.world.confirm(code)[0], 202)

    def test_a_restart_forgets_them_all(self):
        code = self.world.confirmation()
        self.world.serve()
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))

    def test_nothing_is_handed_over_while_no_one_watches_for_it(self):
        for state in ("inactive", "failed", "activating"):
            with self.subTest(state=state):
                self.world.unit(WATCH_UNIT, ActiveState="active")
                code = self.world.confirmation()
                self.world.unit(WATCH_UNIT, ActiveState=state)
                self.assertEqual(self.world.confirm(code), (503, error("unavailable")))
                self.assertEqual(self.world.ask(), (503, error("unavailable")))
                self.assertFalse((self.world.root / "spool/request.json").exists())
                self.assertEqual(self.world.drive()["state"], "healthy")  # the reads still work

    def test_an_unreadable_server_spends_it_and_hands_over_nothing(self):
        code = self.world.confirmation()
        unavailable(self.world)
        self.assertEqual(self.world.confirm(code), (503, error("unavailable")))
        self.world.units["mode"] = ""
        self.world.save()
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))
        self.assertFalse((self.world.root / "spool/request.json").exists())

    def test_a_spool_that_cannot_be_written_answers_unavailable_and_leaves_no_request(self):
        code = self.world.confirmation()
        with mock.patch.object(handover, "write_atomically", side_effect=PermissionError):
            self.assertEqual(self.world.confirm(code), (503, error("unavailable")))
        self.assertFalse((self.world.root / "spool/request.json").exists())


class Blocks(WorldTest):
    def refused(self, reason):
        self.assertEqual(self.world.ask(), (409, error("backup_blocked", reason)))
        self.assertEqual(self.world.drive()["backup_blocked"], reason)

    def test_the_first_reason_that_applies_is_given(self):
        world = self.world
        (world.mounts["a"] / ".marker").unlink()
        world.smart("example_a", passed=False)
        world.status["example_a"]["used"] = world.status["example_a"]["total"]
        handover.write_stamp(str(world.root / "spool"), "backup-a", world.clock.now)
        world.running("b")
        self.refused("not_set_up")
        not_connected(world)
        self.refused("not_connected")
        world.mounted.add("a")
        world.mark("a", "example_a")
        world.save()
        self.refused("failing")
        world.smart("example_a", passed=True)
        self.refused("copy_running")
        world.stopped("b")
        self.refused("no_space")
        world.status["example_a"]["used"] = 0
        world.save()
        self.refused("too_soon")
        world.clock.advance(handover.REPEAT_SECONDS)
        self.assertEqual(world.ask()[0], 200)

    def test_anything_that_makes_a_copy_run_blocks_every_drive(self):
        arrangements = {
            "its own unit": lambda world: world.running("a"),
            "another drive's unit": lambda world: world.running("b"),
            "a queued start": lambda world: world.unit(backup_unit("b"), Job="12"),
            "a waiting request": requested,
            "the checker at work": lambda world: world.unit(REQUEST_UNIT, ActiveState="activating"),
        }
        for name, arrange in arrangements.items():
            with self.subTest(name):
                world = World()
                self.addCleanup(world.close)
                arrange(world)
                self.assertEqual(world.ask(), (409, error("backup_blocked", "copy_running")))
                for letter in "ab":
                    self.assertEqual(world.drive(letter)["backup_blocked"], "copy_running")

    def test_the_request_file_is_read_before_systemd_is_asked(self):
        self.world.request()
        self.world.serve()
        real_take_survey = api.take_survey

        def take_survey(settings, clock):
            (self.world.root / "spool/request.json").unlink()
            return real_take_survey(settings, clock)

        with mock.patch.object(api, "take_survey", take_survey):
            self.assertEqual(self.world.drive()["backup_blocked"], "copy_running")

    def test_less_than_one_percent_free_is_no_space(self):
        entry = self.world.status["example_a"]
        entry["used"] = entry["total"] - entry["total"] // 100
        self.world.save()
        self.assertEqual(self.world.ask()[0], 200)
        entry["used"] += 1
        self.world.save()
        self.refused("no_space")

    def test_too_soon_lasts_five_minutes_and_survives_a_restart(self):
        self.assertEqual(self.world.confirm(self.world.confirmation())[0], 202)
        (self.world.root / "spool/request.json").unlink()
        self.world.clock.advance(handover.REPEAT_SECONDS - 1)
        self.world.serve()
        self.refused("too_soon")
        self.assertIsNone(self.world.drive("b")["backup_blocked"])
        self.world.clock.advance(1)
        self.assertEqual(self.world.ask()[0], 200)

    def test_a_request_stops_counting_when_it_would_be_thrown_away(self):
        self.world.request(requested_at=NOW - handover.REQUEST_SECONDS)
        self.assertEqual(self.world.drive()["backup_blocked"], "copy_running")
        self.world.request(requested_at=NOW - handover.REQUEST_SECONDS - 1)
        self.assertIsNone(self.world.drive()["backup_blocked"])


class OneStep(WorldTest):
    def together(self, *confirms):
        """Sends the confirmations at the same moment, with systemd slow to answer."""
        self.world.units["mode"] = "slow"
        self.world.save()
        start, results = threading.Barrier(len(confirms)), []

        def send(code, letter):
            start.wait()
            results.append(self.world.confirm(code, letter))

        threads = [threading.Thread(target=send, args=confirm) for confirm in confirms]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        return sorted(results, key=lambda result: result[0])

    def test_two_confirms_of_two_drives_start_one(self):
        first, second = self.world.confirmation("a"), self.world.confirmation("b")
        results = self.together((first, "a"), (second, "b"))
        self.assertEqual([status for status, _ in results], [202, 409])
        self.assertEqual(results[1][1], error("backup_blocked", "copy_running"))

    def test_one_confirmation_sent_twice_at_once_counts_once(self):
        code = self.world.confirmation()
        results = self.together((code, "a"), (code, "a"))
        self.assertEqual([status for status, _ in results], [202, 409])
        self.assertEqual(results[1][1], error("confirmation_invalid"))

    def test_a_lock_timeout_spends_the_confirmation_and_hands_over_nothing(self):
        self.world.serve()
        code = self.world.confirmation()
        lock = self.world.server.api.lock
        lock.acquire()
        try:
            self.assertEqual(self.world.confirm(code), (503, error("unavailable")))
        finally:
            lock.release()
        self.assertFalse((self.world.root / "spool/request.json").exists())
        self.assertEqual(self.world.confirm(code), (409, error("confirmation_invalid")))


# --- The root-run checker

class Checker(WorldTest):
    def assert_nothing_started(self, said):
        self.assertTrue(said.startswith("no backup started"), said)
        self.assertEqual(self.world.calls("start"), [])
        self.assertFalse(os.path.lexists(self.world.root / "spool/request.json"))

    def test_one_request_starts_one_backup_which_then_shows(self):
        world = self.world
        self.assertEqual(world.confirm(world.confirmation())[0], 202)
        self.assertEqual(world.check(), "started the backup for backup-a")
        [start] = world.calls("start")
        self.assertEqual(start["arguments"], ["start", "--no-block", "--", backup_unit("a")])
        self.assertFalse(start["request_there"], "the request must be gone before the start")
        self.assertEqual(world.check(), "no backup started: there is no request")
        self.assertEqual(len(world.calls("start")), 1)
        self.assertIsNotNone(world.drive()["copy"])
        self.assertEqual(world.ask(), (409, error("backup_blocked", "copy_running")))

    def test_a_file_that_is_not_a_request_starts_nothing(self):
        good = {"drive": "backup-a", "requested_at": NOW}
        texts = ("", "{", "[]", "null", "x" * 300, "[" * 256, json.dumps({**good, "unit": "other.service"}),
                 json.dumps({"drive": "backup-a"}), json.dumps({**good, "drive": 1}),
                 json.dumps({**good, "requested_at": float(NOW)}), json.dumps({**good, "requested_at": True}),
                 json.dumps({**good, "requested_at": str(NOW)}),
                 '{"drive":"backup-a","drive":"backup-b","requested_at":%d}' % NOW)
        for text in texts:
            with self.subTest(text=text[:60]):
                self.world.request(text=text)
                self.assert_nothing_started(self.world.check())

    def test_only_a_configured_drive_is_started(self):
        for name in ("backup-c", "example_a", backup_unit("a"), "../backup-a", "backup-a\n", ""):
            with self.subTest(name=name):
                self.world.request(drive=name)
                self.assert_nothing_started(self.world.check())

    def test_a_link_is_not_followed(self):
        target = self.world.put("elsewhere", json.dumps({"drive": "backup-a", "requested_at": NOW}))
        (self.world.root / "spool/request.json").symlink_to(target)
        self.assert_nothing_started(self.world.check())
        self.assertTrue(target.exists())

    def test_a_pipe_a_folder_or_a_second_name_starts_nothing(self):
        path = self.world.root / "spool/request.json"
        os.mkfifo(path)
        self.assert_nothing_started(self.world.check())
        path.mkdir()
        (path / "inside").touch()
        self.assert_nothing_started(self.world.check())
        self.world.request()
        os.link(path, self.world.root / "second-name")
        self.assert_nothing_started(self.world.check())

    def test_another_users_file_starts_nothing(self):
        self.world.request()
        config = self.world.load()
        other = dataclasses.replace(config, service_uid=config.service_uid + 1)
        said = check_request.check(other, self.world.clock)
        self.assertEqual(said, "no backup started: another user owns the request")
        self.assert_nothing_started(said)

    def test_an_old_or_future_request_starts_nothing(self):
        for at_time in (NOW - handover.REQUEST_SECONDS - 1, NOW + handover.AHEAD_SECONDS + 1, 0, 10**30):
            with self.subTest(at=at_time):
                self.world.request(requested_at=at_time)
                self.assert_nothing_started(self.world.check())

    def test_a_request_of_exactly_two_minutes_still_counts(self):
        self.world.request(requested_at=NOW - handover.REQUEST_SECONDS)
        self.assertEqual(self.world.check(), "started the backup for backup-a")

    def test_every_block_is_checked_again(self):
        arrangements = {"not_set_up": not_set_up, "not_connected": not_connected, "failing": failing,
                        "copy_running": lambda world: world.running("b"),
                        "no_space": lambda world: (world.status["example_a"].update(used=2 * 10**12), world.save())}
        for reason, arrange in arrangements.items():
            with self.subTest(reason):
                world = World()
                self.addCleanup(world.close)
                world.request()
                arrange(world)
                self.assertEqual(world.check(), f"no backup started for backup-a: {reason}")
                self.assertEqual(world.calls("start"), [])

    def test_its_own_record_stops_a_second_start_within_five_minutes(self):
        self.world.request()
        self.world.check()
        self.world.stopped("a")
        # The service's stamp is gone, as if it had been tampered with.
        self.world.clock.advance(handover.REPEAT_SECONDS - 1)
        self.world.request()
        self.assertEqual(self.world.check(), "no backup started for backup-a: too_soon")
        self.world.clock.advance(1)
        self.world.request()
        self.assertEqual(self.world.check(), "started the backup for backup-a")

    def test_it_starts_nothing_when_it_cannot_tell_or_cannot_remember(self):
        config = str(self.world.root / "config.toml")
        for mode in ("fail", "fail-start"):
            with self.subTest(mode=mode):
                self.world.units["mode"] = mode
                self.world.save()
                self.world.request(requested_at=int(time.time()))
                self.assertEqual(check_request.main([config]), 1)
                self.assertFalse((self.world.root / "spool/request.json").exists())
                (self.world.root / "checker/last-backup-a").unlink(missing_ok=True)
        self.world.units["mode"] = ""
        self.world.save()
        (self.world.root / "checker").chmod(0o500)
        self.world.request(requested_at=int(time.time()))
        before = len(self.world.calls("start"))
        self.assertEqual(check_request.main([config]), 1)
        self.assertEqual(len(self.world.calls("start")), before)
        (self.world.root / "checker").chmod(0o700)


# --- What the drives say, and when they can't be trusted

class DriveFacts(WorldTest):
    def shown(self, letter="a"):
        drive = self.world.drive(letter)
        return drive["state"], drive

    def set_record(self, **changes):
        self.world.records["a"].update(changes)
        self.world.save()

    def set_trigger(self, text):
        self.world.unit(backup_timer("a"), LastTriggerUSec=text)

    def test_a_skipped_run_hides_nothing_good(self):
        self.set_record(result="skipped")
        state, drive = self.shown()
        self.assertEqual((state, drive["last_run"]["result"]), ("unknown", "unknown"))
        self.assertEqual(drive["last_good_at"], "2026-05-30T02:30:00Z")
        self.set_record(last_good=at("2026-05-28T02:30:00Z"))
        self.assertEqual(self.shown()[0], "overdue")

    def test_a_drive_never_backed_up_is_overdue(self):
        self.world.records["a"] = None
        self.set_trigger("n/a")
        state, drive = self.shown()
        self.assertEqual((state, drive["last_run"], drive["last_good_at"]), ("overdue", None, None))

    def test_a_record_that_cannot_be_read_is_unknown(self):
        ok = dict(self.world.records["a"])
        records = ("", "{", "[]", '"ok"', "x" * (1024 * 1024 + 1), json.dumps({**ok, "result": "fine"}),
                   json.dumps({**ok, "result": ["ok"]}), json.dumps({**ok, "finished": "yesterday"}),
                   json.dumps({**ok, "finished": float("nan")}), json.dumps({**ok, "finished": 10**30}),
                   json.dumps({**ok, "finished": "2026-05-30T02:30:00"}))  # no zone
        for record in records:
            with self.subTest(record=record[:60]):
                self.world.records["a"] = record
                self.world.save()
                state, drive = self.shown()
                self.assertNotEqual(state, "healthy")
                self.assertEqual(drive["last_run"]["result"], "unknown")

    def test_times_may_be_written_as_text_with_a_zone(self):
        self.set_record(started="2026-05-30T04:00:00+02:00", finished="2026-05-30T02:30:00Z")
        state, drive = self.shown()
        self.assertEqual((state, drive["last_run"]["started_at"]), ("healthy", "2026-05-30T02:00:00Z"))

    def test_a_failed_run_stays_failed_without_its_times(self):
        self.set_record(result="failed", finished=None, started=None)
        self.assertEqual(self.shown()[0], "failed")

    def test_a_timer_fired_after_the_record_is_unknown(self):
        self.set_trigger("Sat 2026-05-30 14:00:00 UTC")
        state, drive = self.shown()
        self.assertEqual(drive["last_run"]["result"], "unknown")
        self.assertEqual(drive["last_good_at"], "2026-05-30T02:30:00Z")
        self.assertEqual(state, "unknown")

    def test_a_fired_timer_while_the_unit_runs_keeps_the_record(self):
        self.set_trigger("Sat 2026-05-30 14:00:00 UTC")
        self.world.running("a")
        state, drive = self.shown()
        self.assertEqual(drive["last_run"]["result"], "completed")
        self.assertEqual(drive["last_run"]["started_at"], "2026-05-30T02:00:00Z")
        self.assertEqual(drive["last_run"]["finished_at"], "2026-05-30T02:30:00Z")
        self.assertEqual(state, "copying")

    def test_a_timer_one_second_after_the_record_still_counts_as_recorded(self):
        for triggered, result in (("Sat 2026-05-30 02:30:01 UTC", "completed"),
                                  ("Sat 2026-05-30 02:30:02 UTC", "unknown")):
            with self.subTest(triggered=triggered):
                self.set_trigger(triggered)
                self.assertEqual(self.shown()[1]["last_run"]["result"], result)

    def test_a_timer_that_never_fired_keeps_the_record(self):
        self.set_trigger("n/a")
        state, drive = self.shown()
        self.assertEqual((state, drive["last_run"]["result"]), ("healthy", "completed"))

    def test_no_record_but_a_fired_timer_is_unknown(self):
        self.world.records["a"] = None
        self.world.save()
        self.set_trigger("Sat 2026-05-30 14:00:00 UTC")
        state, drive = self.shown()
        self.assertEqual(drive["last_run"] and drive["last_run"]["result"], "unknown")

    def test_a_run_that_failed_without_a_record_is_not_healthy(self):
        unit = backup_unit("a")
        self.world.unit(unit, ActiveState="failed", InactiveExitTimestamp="Sat 2026-05-30 14:00:00 UTC")
        self.assertEqual(self.shown()[0], "unknown")
        self.world.unit(unit, InactiveExitTimestamp="Sat 2026-05-30 02:00:00 UTC")
        self.assertEqual(self.shown()[0], "healthy")  # the record is that run's
        self.world.unit(unit, InactiveExitTimestamp="")
        self.assertEqual(self.shown()[0], "unknown")
        self.world.records["a"] = None
        self.world.save()
        self.assertEqual(self.shown()[1]["last_run"]["result"], "unknown")

    def test_overdue_starts_after_thirty_six_hours_and_covers_the_future(self):
        self.set_trigger("Fri 2026-05-29 04:29:00 UTC")
        for finished, state in ((NOW - 36 * 3600, "healthy"), (NOW - 36 * 3600 - 1, "overdue"),
                                (NOW, "healthy"), (NOW + 1, "overdue")):
            with self.subTest(age=NOW - finished):
                self.set_record(finished=iso(finished), started=iso(finished - 60))
                self.assertEqual(self.shown()[0], state)

    def test_reasons_come_from_the_settings_and_the_message_stays_behind(self):
        for message, reason in (("The drive is TOO SMALL: no space left", "drive_too_small"),
                                ("No space left on device", "no_space"), ("not mounted", "drive_unavailable"),
                                ("something else", "other")):
            with self.subTest(message=message):
                self.set_record(result="failed", message=f"{PRIVATE_FILE}: {message}")
                self.assertEqual(self.shown()[1]["last_run"]["reason"], reason)
        self.set_record(message=None)
        self.assertEqual(self.shown()[1]["last_run"]["reason"], "other")

    def assert_figures_unread(self):
        state, drive = self.shown()
        self.assertEqual((state, drive["hardware"]["health"]), ("unknown", "unknown"))
        self.assertEqual((drive["hardware"]["model"], drive["space"], drive["kept_copies"]), (None, None, None))
        main = self.world.call("GET", DRIVES_PATH)[1]["main"]
        self.assertEqual((main["space"], main["hardware"]["health"]), (None, "unknown"))

    def test_old_future_or_broken_figures_are_not_passed_off_as_current(self):
        # The file's own time counts, not when the file was last touched.
        for updated in (NOW - 7201, NOW + 61, None, "2026-05-30T16:20:00", "yesterday"):
            with self.subTest(updated=updated):
                self.world.updated = updated
                self.world.save()
                self.assert_figures_unread()
        with self.subTest("a broken file"):
            self.world.put("state/status.json", "{")
            self.assert_figures_unread()

    def test_figures_two_hours_old_still_count(self):
        self.world.updated = NOW - 7200
        self.world.save()
        self.assertEqual(self.shown()[0], "healthy")

    def test_kept_copies_are_read_from_snapshot_names(self):
        cases = (("2026-05-01_0200", "2026-05-01T02:00:00Z"), ("2026-05-01T04:00:00+02:00", "2026-05-01T02:00:00Z"),
                 ("2026-05-30_1630", "2026-05-30T16:30:00Z"), ("2026-05-30_1631", None), ("2026-13-01_0200", None),
                 ("2026-05-01_2460", None), ("2026-05-01_02:00", None), ("2026-05-01_020000", None),
                 ("2026-05-01", None), ("made-up-name", None), ("", None), (None, None))
        for written, oldest_at in cases:
            with self.subTest(written=written):
                self.world.status["example_a"]["oldest"] = written
                self.world.save()
                self.assertEqual(self.shown()[1]["kept_copies"]["oldest_at"], oldest_at)

    def test_after_the_tools_notice_a_drive_is_gone(self):
        not_connected(self.world)
        self.world.forget_unplugged("a")
        state, drive = self.shown()
        self.assertEqual((state, drive["hardware"]["health"], drive["space"], drive["kept_copies"]),
                         ("not_connected", "unknown", None, None))
        self.assertEqual((drive["last_good_at"], drive["backup_blocked"]), ("2026-05-30T02:30:00Z", "not_connected"))

    def test_a_drive_with_no_health_figures(self):
        for case in ("null", "missing"):
            with self.subTest(case):
                for source in ("example_main", "example_a"):
                    self.world.status[source]["smart"] = None
                    if case == "missing":
                        del self.world.status[source]["smart"]
                self.world.save()
                state, drive = self.shown()
                self.assertEqual((state, drive["hardware"]["health"]), ("unknown", "unknown"))
                main = self.world.call("GET", DRIVES_PATH)[1]["main"]
                self.assertEqual(main["hardware"]["health"], "unknown")
                self.assertIsNotNone(main["space"])

    def test_a_drive_only_counts_under_its_own_marker(self):
        for text in ("example_a", "example_a made-up-filesystem-uuid", "  example_a\n\nmore\n"):
            with self.subTest(marker=text):
                self.world.mark("a", "example_a", text)
                self.assertEqual(self.shown()[1]["connection"], "connected")
        for text in ("", "example_b made-up", "example_a_2 made-up", "made-up-filesystem-uuid", "EXAMPLE_A"):
            with self.subTest(marker=text):
                self.world.mark("a", "example_a", text)
                self.assertEqual(self.shown()[1]["connection"], "not_connected")

    def test_swapped_drives_do_not_pass_for_each_other(self):
        self.world.mark("a", "example_b")
        self.world.mark("b", "example_a")
        for letter in "ab":
            drive = self.world.drive(letter)
            self.assertEqual((drive["connection"], drive["backup_blocked"], drive["kept_copies"], drive["space"]),
                             ("not_connected", "not_connected", None, None))
        self.assertEqual(self.world.ask(), (409, error("backup_blocked", "not_connected")))
        self.world.request()
        self.assertEqual(self.world.check(), "no backup started for backup-a: not_connected")
        self.assertEqual(self.world.calls("start"), [])

    def test_a_damaged_stamp_answers_unavailable_until_it_is_removed(self):
        # What docs/hub-server.md tells the owner to do.
        stamp = self.world.put("spool/last-backup-a", "nonsense")
        self.assertEqual(self.world.call("GET", DRIVES_PATH), (503, error("unavailable")))
        self.assertEqual(self.world.ask(), (503, error("unavailable")))
        stamp.unlink()
        self.assertEqual(self.world.ask()[0], 200)
        own = self.world.put("checker/last-backup-a", "nonsense")
        self.world.request()
        with self.assertRaises(values.Unavailable):
            self.world.check()
        self.assertEqual(self.world.calls("start"), [])
        own.unlink()
        self.world.request()
        self.assertEqual(self.world.check(), "started the backup for backup-a")

    def test_health(self):
        cases = (({"bad_sectors": 3}, "failing"), ({"passed": False}, "failing"),
                 ({"passed": None}, "unknown"), ({"passed": "yes"}, "unknown"),
                 ({"bad_sectors": "none"}, "unknown"), ({"bad_sectors": None}, "passed"),
                 ({"passed": None, "bad_sectors": 1}, "failing"))
        for changes, health in cases:
            with self.subTest(changes=changes):
                world = World()
                self.addCleanup(world.close)
                world.smart("example_a", **changes)
                self.assertEqual(world.drive()["hardware"]["health"], health)

    def test_figures_out_of_range_are_unread_and_whole(self):
        self.world.smart("example_a", temp=34.0, hours=-1, wear=300, model="a\nb")
        self.world.status["example_a"].update(used=3 * 10**12, copies="30", oldest="made-up-name")
        self.world.save()
        drive = self.shown()[1]
        self.assertEqual(drive["hardware"], {"model": None, "health": "passed", "temperature_c": 34,
                                             "hours_on": None, "wear_percent": None})
        self.assertEqual((drive["space"], drive["kept_copies"]), (None, None))

    def test_a_model_holding_the_serial_number_is_not_sent(self):
        self.world.smart("example_a", model=f"Slate {SERIAL}")
        self.assertIsNone(self.shown()[1]["hardware"]["model"])

    def test_read_checks(self):
        cases = ((None, None), ("{", "unknown"), ({"t": NOW + 1, "ok": True}, "unknown"),
                 ({"ok": True}, "unknown"), ({"t": NOW, "ok": 1}, "unknown"),
                 ({"t": "?", "ok": False}, "errors_found"), ({"t": NOW - 0.5, "ok": False}, "errors_found"))
        for record, result in cases:
            with self.subTest(record=record):
                self.world.checks["a"] = record
                self.world.save()
                state, drive = self.shown()
                self.assertEqual(drive["read_check"] and drive["read_check"]["result"], result)
                self.assertEqual(state, {None: "healthy", "unknown": "unknown"}.get(result, "read_errors"))

    def test_an_unplugged_drive_keeps_its_copies_however_old(self):
        not_connected(self.world)
        self.world.updated = NOW - 10**6
        self.world.save()
        drive = self.shown()[1]
        self.assertEqual((drive["kept_copies"]["count"], drive["space"]), (30, None))

    def test_whether_an_absent_drive_was_set_up(self):
        not_connected(self.world)
        entry = self.world.status["example_a"]
        for setup, record, connection in ((False, True, "not_connected"), (False, False, "not_set_up"),
                                          (True, False, "not_connected"), (None, True, "not_connected")):
            with self.subTest(setup=setup, record=record):
                entry["setup"] = setup
                self.world.records["a"] = self.world.record(
                    "ok", "2026-05-30T02:00:00Z", "2026-05-30T02:30:00Z") if record else None
                self.world.save()
                self.assertEqual(self.shown()[1]["connection"], connection)
        del entry["setup"]
        self.world.records["a"] = None
        self.world.save()
        self.assertEqual(self.world.call("GET", DRIVES_PATH), (503, error("unavailable")))

    def test_when_it_cannot_tell_it_says_unavailable(self):
        def no_mount_list(world):
            (world.root / "proc/self/mountinfo").unlink()

        def closed_drive(world):
            world.mounts["a"].chmod(0)
            self.addCleanup(world.mounts["a"].chmod, 0o700)

        def closed_marker(world):
            (world.mounts["a"] / ".marker").chmod(0)

        def marker_folder(world):
            (world.mounts["a"] / ".marker").unlink()
            (world.mounts["a"] / ".marker").mkdir()

        def state(value):
            return lambda world: world.unit(backup_unit("b"), ActiveState=value)

        arrangements = {
            "no list of mounts": no_mount_list, "a drive that can't be entered": closed_drive,
            "a marker that can't be read": closed_marker, "a marker that isn't a file": marker_folder,
            "systemd fails": unavailable, "no state": state(""), "an unknown state": state("sleeping"),
            "a backup unit not installed": lambda world: world.unit(backup_unit("b"), LoadState="not-found"),
            "a backup timer not installed": lambda world: world.unit(backup_timer("b"), LoadState="not-found"),
            "the checker not installed": lambda world: world.unit(REQUEST_UNIT, LoadState="not-found"),
        }
        for name, arrange in arrangements.items():
            with self.subTest(name):
                world = World()
                self.addCleanup(world.close)
                arrange(world)
                self.assertEqual(world.call("GET", DRIVES_PATH), (503, error("unavailable")))
                self.assertEqual(world.ask(), (503, error("unavailable")))

    def test_systemd_is_asked_for_the_checker_then_the_timers_then_the_backups(self):
        self.world.drive()
        asked = self.world.calls("show")[-1]["arguments"]
        self.assertEqual(asked[asked.index("--") + 1:], [
            REQUEST_UNIT, backup_timer("a"), backup_timer("b"), backup_unit("a"), backup_unit("b"), WATCH_UNIT])

    def test_a_hung_systemd_is_answered_within_two_seconds(self):
        self.world.units["mode"] = "hang"
        self.world.save()
        before = time.monotonic()
        self.assertEqual(self.world.call("GET", DRIVES_PATH), (503, error("unavailable")))
        self.assertLess(time.monotonic() - before, 2)

    def test_a_copy_shows_over_a_failing_drive_without_changing_its_state(self):
        failing(self.world)
        self.world.running("a")
        state, drive = self.shown()
        self.assertEqual((state, drive["copy"]["started_at"]), ("failing", "2026-05-30T16:10:00Z"))

    def test_a_queued_start_has_no_time_yet(self):
        self.world.unit(backup_unit("a"), Job="3", InactiveExitTimestamp="Sat 2026-05-30 02:00:00 UTC")
        self.assertEqual(self.shown()[1]["copy"], {"started_at": None, "progress_percent": None})

    def test_daily_times_come_from_the_timer_in_utc(self):
        timer = backup_timer("a")
        cases = ((schedule("02:00", " Etc/GMT-2"), "active", "00:00"), (schedule("23:45"), "active", "23:45"),
                 (schedule("02:00"), "inactive", None), (schedule("02:00", " Made/Up"), "active", None),
                 ("{ OnCalendar=Mon *-*-* 02:00:00 UTC ; next_elapse=? }", "active", None),
                 ([schedule("02:00"), schedule("14:00")], "active", None))
        for calendar, state, daily_at in cases:
            with self.subTest(calendar=calendar, state=state):
                self.world.unit(timer, TimersCalendar=calendar, ActiveState=state)
                self.assertEqual(self.shown()[1]["daily_at"], daily_at)

    def test_a_timer_without_a_zone_runs_on_the_servers_own(self):
        before = os.environ.get("TZ")

        def restore():
            os.environ.pop("TZ", None)
            if before is not None:
                os.environ["TZ"] = before
            time.tzset()

        self.addCleanup(restore)
        os.environ["TZ"] = "XXX-3"  # three hours ahead of UTC
        time.tzset()
        self.world.unit(backup_timer("a"), TimersCalendar=schedule("02:00", ""))
        self.assertEqual(self.shown()[1]["daily_at"], "23:00")


class Numbers(unittest.TestCase):
    def test_whole_numbers_above_the_exact_json_limit_are_unread(self):
        self.assertEqual(values.number(2**53, 0), 2**53)
        self.assertIsNone(values.number(2**53 + 1, 0))
        self.assertIsNone(values.number(float(2**53 + 2), 0))
        self.assertIsNone(values.number(-(2**53 + 1), -(2**53 + 1)))


# --- Apps and the server's figures

class Health(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response({"/ok": 200, "/moved": 302, "/broken": 500}[self.path])
        self.end_headers()

    def log_message(self, *arguments):
        pass


class Apps(WorldTest):
    def states(self):
        status, body = self.world.call("GET", "/api/v1/apps")
        self.assertEqual(status, 200)
        return {app["id"]: app["state"] for app in body["apps"]}

    def test_units(self):
        cases = {"active": "healthy", "activating": "restarting", "reloading": "restarting",
                 "inactive": "stopped", "failed": "stopped", "maintenance": "unknown"}
        for active, state in cases.items():
            with self.subTest(active=active):
                self.world.unit("example-git.service", ActiveState=active)
                self.assertEqual(self.states()["git"], state)

    def test_systemd_failing_leaves_apps_unknown(self):
        unavailable(self.world)
        self.assertEqual(set(self.states().values()), {"unknown"})

    def test_health_addresses(self):
        health = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Health)
        threading.Thread(target=health.serve_forever, args=(0.05,), daemon=True).start()
        self.addCleanup(health.server_close)
        self.addCleanup(health.shutdown)
        silent = socket.create_server(("127.0.0.1", 0))  # takes the connection, never answers
        self.addCleanup(silent.close)
        with socket.create_server(("127.0.0.1", 0)) as closed:
            unused = closed.getsockname()[1]
        port = health.server_address[1]
        addresses = {"up": f"{port}/ok", "moved": f"{port}/moved", "broken": f"{port}/broken",
                     "silent": f"{silent.getsockname()[1]}/", "gone": f"{unused}/"}
        self.world.apps = [{"id": name, "name": name, "address": f"http://127.0.0.1:{where}"}
                           for name, where in addresses.items()]
        self.world.save()
        before = time.monotonic()
        self.assertEqual(self.states(), {"up": "healthy", "moved": "unknown", "broken": "unknown",
                                         "silent": "unknown", "gone": "stopped"})
        self.assertLess(time.monotonic() - before, 2)

    def test_many_hanging_apps_do_not_make_a_healthy_one_unknown(self):
        health = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Health)
        threading.Thread(target=health.serve_forever, args=(0.05,), daemon=True).start()
        self.addCleanup(health.server_close)
        self.addCleanup(health.shutdown)
        silent = [socket.create_server(("127.0.0.1", 0)) for _ in range(settings.MAX_APPS - 1)]
        for server in silent:
            self.addCleanup(server.close)
        self.world.apps = [{"id": f"hung-{n}", "name": "Hung",
                            "address": f"http://127.0.0.1:{server.getsockname()[1]}/"}
                           for n, server in enumerate(silent)]
        self.world.apps.append({"id": "up", "name": "Up",
                                "address": f"http://127.0.0.1:{health.server_address[1]}/ok"})
        self.world.save()
        self.assertEqual(self.states()["up"], "healthy")


class Figures(WorldTest):
    def card(self, script):
        server_as_drawn(self.world)
        command = self.world.put("gpu/tool", f"#!/bin/sh\n{script}\n", 0o700)
        self.world.gpu = {"name": "Slate G8", "source": "nvidia", "command": str(command)}
        self.world.save()
        self.world.serve()
        return self.world.call("GET", "/api/v1/server")[1]["gpu"]

    def test_a_card_read_by_its_tool(self):
        self.assertEqual(self.card("echo '24, 100, 1000'"),
                         {"name": "Slate G8", "used_percent": 24,
                          "memory": {"used_bytes": 100 * 1024**2, "total_bytes": 1000 * 1024**2}})
        self.assertEqual(self.card("echo '[N/A], 100, 1000'")["used_percent"], None)
        for script in ("echo '[N/A], [N/A], [N/A]'", "echo nonsense", "exit 1", "true"):
            with self.subTest(script=script):
                self.assertIsNone(self.card(script))

    def test_no_card_is_null(self):
        self.assertIsNone(self.world.call("GET", "/api/v1/server")[1]["gpu"])


# --- Caps

class Limits(WorldTest):
    def connect(self):
        connection = socket.create_connection(("127.0.0.1", self.world.port), timeout=10)
        self.addCleanup(connection.close)
        return connection

    def test_idle_clients_do_not_hold_up_others_and_are_cut(self):
        self.world.serve(connection_seconds=1.5)
        idle = [self.connect() for _ in range(web.MAX_CONNECTIONS - 2)]
        before = time.monotonic()
        self.assertEqual(self.world.call("GET", DRIVES_PATH)[0], 200)
        self.assertLess(time.monotonic() - before, 1.4)
        for connection in idle:
            self.assertEqual(connection.recv(1), b"")

    def test_a_connection_whose_thread_cannot_start_gives_its_slot_back(self):
        self.world.serve()
        server = self.world.server
        with mock.patch.object(threading.Thread, "start", side_effect=RuntimeError("no more threads")):
            for _ in range(web.MAX_CONNECTIONS + 1):
                request, client = socket.socketpair()
                self.addCleanup(request.close)
                self.addCleanup(client.close)
                with self.assertRaises(RuntimeError):
                    server.process_request(request, ("127.0.0.1", 0))
        self.assertEqual(self.world.call("GET", DRIVES_PATH)[0], 200)

    def test_connections_and_threads_are_capped(self):
        self.world.serve(connection_seconds=2)
        threads = threading.active_count()
        idle = [self.connect() for _ in range(web.MAX_CONNECTIONS)]
        extra = [self.connect() for _ in range(8)]
        before = time.monotonic()
        for connection in extra:
            self.assertEqual(connection.recv(1), b"")
        self.assertLess(time.monotonic() - before, 1.5, "the extra ones must be closed at once")
        self.assertLessEqual(threading.active_count() - threads, 2 * web.MAX_CONNECTIONS)
        for connection in idle:
            self.assertEqual(connection.recv(1), b"")
        time.sleep(0.2)
        self.assertEqual(self.world.call("GET", DRIVES_PATH)[0], 200)

    def test_a_client_that_drips_is_cut(self):
        self.world.serve(connection_seconds=1)
        connection = self.connect()
        connection.sendall(b"GET /api/v1/drives HTTP/1.1\r\nX-Slow: ")
        connection.settimeout(0.2)
        before = time.monotonic()
        while time.monotonic() - before < 5:
            try:
                connection.sendall(b"x")
                if connection.recv(1) == b"":
                    break
            except TimeoutError:
                continue
            except OSError:
                break
        self.assertLess(time.monotonic() - before, 3)

    def test_the_largest_answers_stay_under_the_cap(self):
        long = "é" * 200
        first, self.world.drives = self.world.drives[0], []
        for n in range(settings.MAX_BACKUP_DRIVES):
            self.world.add_mount(f"n{n}", f"example_{n}")
            self.world.drives.append({**first, "id": f"backup-{n}", "source_id": f"example_{n}", "name": long,
                                      "mount": str(self.world.mounts[f"n{n}"])})
            self.world.status[f"example_{n}"] = self.world.status["example_a"]
        self.world.apps = [{"id": f"app-{n}", "name": long, "unit": "example-git.service"}
                           for n in range(settings.MAX_APPS)]
        self.world.save()
        self.world.serve()
        for path in (DRIVES_PATH, "/api/v1/apps"):
            answer = self.world.raw(f"GET {path} HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\r\n".encode())
            self.assertTrue(answer.startswith(b"HTTP/1.1 200 "), answer[:40])
            self.assertLess(len(answer.split(b"\r\n\r\n", 1)[1]), 256 * 1024)


# --- Start-up: settings, the token and the real programs

class StartUp(WorldTest):
    def assert_refused(self, **changes):
        self.world.settings_changes = changes
        self.world.save()
        with self.assertRaises(settings.SettingsError):
            serve.prepare(str(self.world.root / "config.toml"))

    def test_only_loopback_and_private_addresses_are_listened_on(self):
        for address in ("0.0.0.0", "::", "8.8.8.8", "1.1.1.1", "2600::1", "::ffff:8.8.8.8", "fe80::1",
                        "224.0.0.1", "255.255.255.255", "localhost", "", "*"):
            with self.subTest(address=address), self.assertRaises(ValueError):
                settings.listen_address(address)
        for address in ("127.0.0.1", "::1", "fd00::1"):
            with self.subTest(address=address):
                self.assertEqual(settings.listen_address(address), address)
        self.assert_refused(listen_address="0.0.0.0")  # and the service as a whole won't start

    def test_a_weak_or_open_token_is_refused(self):
        tokens = {"short": ("abcdefghij" * 3 + "a", 0o400), "too plain": ("a" * 64, 0o400),
                  "a space": ("abcdefghij klmnopqrstuvwxyz0123456789", 0o400),
                  "two lines": (TOKEN + "\n" + TOKEN, 0o400), "empty": ("", 0o400),
                  "a group may read it": (TOKEN, 0o440), "others may read it": (TOKEN, 0o404)}
        for name, (token, mode) in tokens.items():
            with self.subTest(name):
                self.world.put("token", token, mode)
                with self.assertRaises(settings.SettingsError):
                    settings.load_token(str(self.world.root / "token"))
        good = self.world.put("token", TOKEN + "\n", 0o400)
        self.assertEqual(settings.load_token(str(good)), TOKEN.encode())
        link = self.world.root / "token-link"
        link.symlink_to(good)
        for path in (link, self.world.root / "no-token"):
            with self.assertRaises(settings.SettingsError):
                settings.load_token(str(path))

    def test_a_spool_others_can_use_is_refused(self):
        (self.world.root / "spool").chmod(0o770)
        self.assert_refused()

    def test_a_missing_linked_or_foreign_spool_is_refused(self):
        spool = self.world.root / "spool"
        serve.check_spool(str(spool))
        link = self.world.root / "spool-link"
        link.symlink_to(spool)
        with mock.patch.object(serve.os, "geteuid", return_value=os.geteuid() + 1):
            with self.assertRaises(settings.SettingsError):
                serve.check_spool(str(spool))
        for path in (self.world.root / "missing-spool", link):
            with self.subTest(path=path.name), self.assertRaises(settings.SettingsError):
                serve.check_spool(str(path))

    def test_bad_settings_are_refused(self):
        changes = {"an unknown setting": {"extra": 1}, "a user who isn't there": {"service_user": "no-such-user"},
                   "a relative path": {"status_file": "status.json"}, "a port as text": {"port": "8470"},
                   "an option as a unit": {"request_unit": "--all.service"}}
        for name, change in changes.items():
            with self.subTest(name):
                self.assert_refused(**change)
        self.world.settings_changes = {}
        unit_app = {"id": "git", "name": "Git", "unit": "example-git.service"}
        for name, apps in {
            "two apps with one id": [unit_app, unit_app],
            "both ways to check": [{**unit_app, "address": "http://127.0.0.1:1/"}],
            "neither": [{"id": "git", "name": "Git"}],
            **{address: [{"id": "git", "name": "Git", "address": address}] for address in (
                "http://example.org:80/", "http://8.8.8.8:80/", "https://127.0.0.1:443/", "http://127.0.0.1/",
                "http://localhost:80/", "http://user:pw@127.0.0.1:80/")},
        }.items():
            with self.subTest(name):
                self.world.apps = apps
                self.assert_refused()
        self.world.apps = []
        self.world.drives = [self.world.drives[0], self.world.drives[0]]
        self.assert_refused()

    def test_settings_caps_and_drive_identity_are_enforced(self):
        def same_source(world):
            world.drives[1]["source_id"] = world.drives[0]["source_id"]

        def main_source(world):
            world.drives[0]["source_id"] = "example_main"

        def marker_parent(world):
            world.drives[1]["marker"] = "../.marker"

        def seventeen_drives(world):
            first = world.drives[0]
            world.drives = [{**first, "id": f"backup-{n}", "source_id": f"example_{n}",
                             "unit": backup_unit(f"n{n}"), "timer": backup_timer(f"n{n}")}
                            for n in range(settings.MAX_BACKUP_DRIVES + 1)]

        def sixty_five_apps(world):
            world.apps = [{"id": f"app-{n}", "name": "App", "unit": "example-git.service"}
                          for n in range(settings.MAX_APPS + 1)]

        cases = {
            "two drives with one source_id": same_source,
            "a backup drive with the main drive's source_id": main_source,
            "a marker with ..": marker_parent,
            "too many backup drives": seventeen_drives,
            "too many apps": sixty_five_apps,
        }
        for name, arrange in cases.items():
            with self.subTest(name):
                world = World()
                self.addCleanup(world.close)
                arrange(world)
                world.save()
                with self.assertRaises(settings.SettingsError):
                    serve.prepare(str(world.root / "config.toml"))

    def test_a_settings_file_others_can_change_is_refused(self):
        (self.world.root / "config.toml").chmod(0o620)
        with self.assertRaises(settings.SettingsError):
            self.world.load()

    def test_a_settings_file_from_another_owner_is_refused(self):
        path = str(self.world.root / "config.toml")
        data, status = settings.read_small(path, 256 * 1024)
        stranger = 1 if os.geteuid() != 1 else 2
        for name, owner, refused in (("another user", stranger, True), ("root", 0, False),
                                     ("this user", os.geteuid(), False)):
            with self.subTest(name):
                fake = mock.Mock(st_mode=status.st_mode, st_uid=owner)
                with mock.patch.object(settings, "read_small", return_value=(data, fake)):
                    if refused:
                        with self.assertRaises(settings.SettingsError):
                            settings.load_settings(path)
                    else:
                        settings.load_settings(path)

    def test_the_example_settings_and_units_agree(self):
        example = (SOURCE / "config.example.toml").read_text()
        user = pwd.getpwuid(os.getuid()).pw_name
        self.world.put("example.toml", example.replace('service_user = "hub-api"', f'service_user = "{user}"'))
        config = settings.load_settings(str(self.world.root / "example.toml"))
        service = (SOURCE / "systemd/hub-api.service").read_text()
        checker = (SOURCE / "systemd/hub-api-request.service").read_text()
        watcher = (SOURCE / "systemd/hub-api-request.path").read_text()
        self.assertIn(f"PathExists={config.spool_folder}/{handover.REQUEST_NAME}\n", watcher)
        self.assertIn(f"ReadWritePaths={config.spool_folder}\n", service)
        self.assertIn(f"ReadWritePaths={os.path.dirname(config.checker_folder)}\n", checker)
        self.assertEqual((config.request_unit, config.watch_unit), (REQUEST_UNIT, WATCH_UNIT))
        self.assertIn("Type=oneshot\n", checker)

    def program(self, name):
        return [sys.executable, "-B", "-E", "-s", str(API_DIR / name), str(self.world.root / "config.toml")]

    def test_the_real_programs_serve_and_start(self):
        with socket.create_server(("127.0.0.1", 0)) as free:
            port = free.getsockname()[1]
        self.world.settings_changes = {"port": port}
        self.world.save()
        service = subprocess.Popen(self.program("serve.py"), stderr=subprocess.PIPE)
        try:
            answer = self.fetch_when_up(port)
        finally:
            service.terminate()
            said = service.communicate(timeout=10)[1]
        self.assertEqual(answer, 200, said)
        self.world.assert_nothing_private(said)
        self.world.request(requested_at=int(time.time()))
        checker = subprocess.run(self.program("check_request.py"), capture_output=True, timeout=30)
        self.assertEqual((checker.returncode, checker.stderr), (0, b"started the backup for backup-a\n"))

    def fetch_when_up(self, port):
        for _ in range(100):
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            try:
                connection.request("GET", DRIVES_PATH, headers={"Authorization": f"Bearer {TOKEN}"})
                return connection.getresponse().status
            except ConnectionRefusedError:
                time.sleep(0.1)
            finally:
                connection.close()
        return None


# --- Proof that the checks above fail when the rule they guard is broken

# (rule broken, module, its line, what replaces it, the checks that must then fail, and the
# failure that shows they failed because of that rule)
BROKEN = (
    ("no sign-in", "web.py", "if not self.signed_in():", "if False:", "SignIn", "200 != 401"),
    ("confirmations not needed", "api.py",
     "if confirmation is not None and not self.confirmations.use_up(confirmation, drive.id):",
     "if False:", "Confirmation.test_a_made_up_one_counts_for_nothing_and_spends_nothing",
     "(202, {'schema_version': 1, 'drive_id'"),
    ("confirmations reusable", "handover.py", "del self.held[holder]", "pass",
     "Confirmation.test_a_confirmation_works_once", "'blocked': 'copy_running'"),
    ("confirmations never expire", "handover.py", "return holder == drive_id and self.clock.monotonic() < until",
     "return holder == drive_id", "Confirmation.test_it_expires_after_sixty_seconds",
     "(202, {'schema_version': 1, 'drive_id'"),
    ("confirmations for any drive", "handover.py", "return holder == drive_id and self.clock.monotonic() < until",
     "return self.clock.monotonic() < until", "Confirmation.test_it_is_for_one_drive_and_is_spent_on_another",
     "(202, {'schema_version': 1, 'drive_id'"),
    ("asking cancels nothing", "api.py", "self.confirmations.cancel(drive.id)  # asking again cancels the one before",
     "pass", "Confirmation.test_asking_again_cancels_it_even_when_refused", "(202, {'schema_version': 1, 'drive_id'"),
    ("no one-step lock", "api.py", "with self.one_step():", "if True:", "OneStep", "[202, 202] != [202, 409]"),
    ("no one watching", "api.py", "if not survey.watched:", "if False:",
     "Confirmation.test_nothing_is_handed_over_while_no_one_watches_for_it", "!= (503, "),
    ("a running copy ignored", "drives.py", "if copy_running:", "if False:", "Blocks", "None != 'copy_running'"),
    ("failing drives shown as fine", "drives.py", '("failing", health == "failing"),', "", "Samples",
     "state is healthy, the rules give failing"),
    ("future copies count", "drives.py", "0 <= now - last_good <= OVERDUE_SECONDS", "now - last_good <= OVERDUE_SECONDS",
     "DriveFacts.test_overdue_starts_after_thirty_six_hours_and_covers_the_future",
     "state is healthy, the rules give overdue"),
    ("old figures count", "drives.py",
     "if self.updated is None or not -AHEAD_SECONDS <= now - self.updated <= STALE_SECONDS:",
     "if self.updated is None:", "DriveFacts.test_old_future_or_broken_figures_are_not_passed_off_as_current",
     "('healthy', 'passed') != ('unknown', 'unknown')"),
    ("any marker counts", "drives.py", "if named == drive.source_id.encode():", "if True:",
     "DriveFacts.test_swapped_drives_do_not_pass_for_each_other", "('connected', None, "),
    ("snapshot names unread", "values.py",
     "if not isinstance(value, str) or not re.fullmatch(SNAPSHOT_NAME, value):", "if True:",
     "DriveFacts.test_kept_copies_are_read_from_snapshot_names", "None != '2026-05-01T02:00:00Z'"),
    ("unrecorded failures missed", "drives.py", "if result is None or missed_by_record(unit, timer, finished):",
     "if result is None:", "DriveFacts.test_a_run_that_failed_without_a_record_is_not_healthy",
     "'healthy' != 'unknown'"),
    ("a timer after the record missed", "drives.py",
     "timer_fired = not unit.running and timer.triggered is not None", "timer_fired = False",
     "DriveFacts.test_a_timer_fired_after_the_record_is_unknown", "'completed' != 'unknown'"),
    ("a serial number sent", "drives.py", "if model and isinstance(serial, str)", "if False and serial",
     "DriveFacts.test_a_model_holding_the_serial_number_is_not_sent", f"'{SERIAL}' was let out"),
    ("the request kept", "handover.py", "discard(path)  # gone before", "pass  # gone before",
     "Checker.test_one_request_starts_one_backup_which_then_shows", "the request must be gone before the start"),
    ("systemd asked before the request is read", "api.py",
     "        waiting = handover.request_waiting(self.settings.spool_folder, int(self.clock.time()))\n"
     "        survey = take_survey(self.settings, self.clock)",
     "        survey = take_survey(self.settings, self.clock)\n"
     "        waiting = handover.request_waiting(self.settings.spool_folder, int(self.clock.time()))",
     "Blocks.test_the_request_file_is_read_before_systemd_is_asked", "None != 'copy_running'"),
    ("a link followed", "handover.py", "data, status = read_small(path, REQUEST_LIMIT, follow=False)",
     "data, status = read_small(path, REQUEST_LIMIT)", "Checker.test_a_link_is_not_followed",
     "started the backup for backup-a"),
    ("any owner", "handover.py", "if status.st_uid != owner:", "if False:",
     "Checker.test_another_users_file_starts_nothing", "!= 'no backup started: another user owns the request'"),
    ("old requests obeyed", "handover.py", "if not is_fresh(request[1], now):", "if False:",
     "Checker.test_an_old_or_future_request_starts_nothing", "started the backup for backup-a"),
    ("blocks not rechecked", "check_request.py", "if blocked:", "if False:",
     "Checker.test_every_block_is_checked_again", "!= 'no backup started for backup-a: not_set_up'"),
    ("no memory of starts", "check_request.py",
     "handover.stamped_recently(settings.checker_folder, drive.id, survey.now)", "False",
     "Checker.test_its_own_record_stops_a_second_start_within_five_minutes",
     "!= 'no backup started for backup-a: too_soon'"),
    ("any address", "settings.py", "if address.is_loopback:", "if True:",
     "StartUp.test_only_loopback_and_private_addresses_are_listened_on", "ValueError not raised"),
    ("an open token", "settings.py", "if status.st_uid != os.geteuid() or status.st_mode & 0o077:", "if False:",
     "StartUp.test_a_weak_or_open_token_is_refused", "SettingsError not raised"),
    ("slow clients never cut", "web.py", "cutoff.start()", "pass", "Limits.test_a_client_that_drips_is_cut",
     "not less than 3"),
)


@unittest.skipIf("HUB_API_SOURCE" in os.environ, "already running against a broken copy")
class BrokenRules(unittest.TestCase):
    def test_each_broken_rule_is_caught(self):
        for rule, module, line, replacement, checks, shows in BROKEN:
            with self.subTest(rule), tempfile.TemporaryDirectory() as copy:
                for source in SOURCE.glob("*.py"):
                    shutil.copy(source, copy)
                target = Path(copy) / module
                text = target.read_text()
                self.assertEqual(text.count(line), 1, f"{module} no longer has exactly one: {line}")
                target.write_text(text.replace(line, replacement))
                run = subprocess.run([sys.executable, "-I", "-B", __file__, checks], capture_output=True,
                                     text=True, timeout=120, env={**os.environ, "HUB_API_SOURCE": copy})
                self.assertNotEqual(run.returncode, 0, f"{checks} passed with {rule}")
                # Caught for this rule's own reason: assertions only, no crash, and this one among them.
                self.assertRegex(run.stderr, r"(?m)^FAILED \(failures=[0-9]+\)$", run.stderr[-3000:])
                self.assertIn(shows, run.stderr, run.stderr[-3000:])


if __name__ == "__main__":
    unittest.main()
