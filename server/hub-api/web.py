"""The HTTP server: the token before anything else, then the route. Caps keep slow or
stuck clients from holding anyone else up."""
import contextlib
import hashlib
import hmac
import json
import os
import re
import socket
import socketserver
import sys
import threading
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from api import Api, Refusal, error_body
from files import json_object, log
from values import Unavailable

MAX_CONNECTIONS = 16  # further ones are closed at once
CONNECTION_SECONDS = 4  # a connection is cut after this, however little it has sent
MAX_REQUEST_LINE, MAX_BODY, DRAIN_LIMIT = 4096, 1024, 64 * 1024
READS = {"/api/v1/server": Api.server, "/api/v1/apps": Api.apps, "/api/v1/drives": Api.drives}
BACKUP_PATH = re.compile(r"/api/v1/drives/([^/]+)/backup")


def digest(header):
    return hashlib.sha256(header).digest()


def cut(connection):
    with contextlib.suppress(OSError):
        connection.shutdown(socket.SHUT_RDWR)  # wakes a thread stuck reading it


def where(error):
    """The file and line that failed. The error's own words could hold a path, so no more."""
    frame = traceback.extract_tb(error.__traceback__)[-1]
    return f"{os.path.basename(frame.filename)}:{frame.lineno}"


class Server(ThreadingHTTPServer):
    request_queue_size = 32

    def __init__(self, api, token, connection_seconds=CONNECTION_SECONDS):
        self.api = api
        self.expected = digest(b"Bearer " + token)
        self.connection_seconds = connection_seconds
        self.slots = threading.BoundedSemaphore(MAX_CONNECTIONS)
        host = api.settings.listen_address
        self.address_family = socket.AF_INET6 if ":" in host else socket.AF_INET
        super().__init__((host, api.settings.port), Handler)

    def server_bind(self):
        socketserver.TCPServer.server_bind(self)  # HTTPServer's own would look the name up

    def process_request(self, request, client_address):
        if not self.slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except Exception:
            self.slots.release()  # no thread started that would give it back
            raise

    def process_request_thread(self, request, client_address):
        cutoff = threading.Timer(self.connection_seconds, cut, [request])
        cutoff.daemon = True
        try:
            cutoff.start()
            super().process_request_thread(request, client_address)
        finally:
            cutoff.cancel()
            self.slots.release()

    def handle_error(self, request, client_address):
        log(f"a connection failed: {sys.exc_info()[0].__name__}")


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    # One request on each connection. The library's own version answers a method it
    # doesn't know before any token is checked, so it isn't used.
    def handle(self):
        self.command = None
        self.close_connection = True
        with contextlib.suppress(OSError):  # the client went away or was cut off
            self.raw_requestline = self.rfile.readline(MAX_REQUEST_LINE + 1)
            if len(self.raw_requestline) > MAX_REQUEST_LINE:
                self.send_error(414)
            elif self.raw_requestline and self.parse_request():
                self.reply(*self.answer())

    def send_error(self, code, message=None, explain=None):
        # Only for a request too garbled to check its token.
        self.reply(401, error_body("unauthorized"))

    def handle_expect_100(self):
        return True  # nothing is said before the token has been checked

    def signed_in(self):
        # An HTTP/0.9 request has no headers, so no token. (The library doesn't even give
        # it a header object.)
        if self.request_version == "HTTP/0.9":
            return False
        given = self.headers.get_all("Authorization", [])
        header = given[0] if len(given) == 1 else ""
        return hmac.compare_digest(digest(header.encode("utf-8", "surrogateescape")), self.server.expected)

    def answer(self):
        """(status, body). The order of the checks is the contract's."""
        if not self.signed_in():
            return 401, error_body("unauthorized")
        try:
            return self.route()
        except Refusal as refusal:
            return refusal.status, error_body(refusal.code, refusal.blocked)
        except Unavailable as why:
            log(f"unavailable: {why}")
        except Exception as error:
            log(f"unavailable: {type(error).__name__} at {where(error)}")
        return 503, error_body("unavailable")

    def route(self):
        api = self.server.api
        read = READS.get(self.path)
        found = BACKUP_PATH.fullmatch(self.path)
        drive = api.settings.backup_drive(found[1]) if found else None
        if read is None and drive is None:
            raise Refusal(404, "not_found")
        if self.command != ("GET" if read else "POST"):
            raise Refusal(405, "method_not_allowed")
        if read:
            return 200, read(api)
        return api.backup(drive, self.read_confirmation())

    def read_confirmation(self):
        """None for {}, or the confirmation it carries. Anything else is a bad request."""
        bad = Refusal(400, "bad_request")
        lengths = self.headers.get_all("Content-Length", [])
        if "Transfer-Encoding" in self.headers or len(lengths) != 1 or not re.fullmatch(r"[0-9]{1,4}", lengths[0]):
            raise bad
        length = int(lengths[0])
        if length > MAX_BODY:
            raise bad
        data = self.rfile.read(length)
        body = json_object(data) if len(data) == length else None
        if body == {}:
            return None
        if body is None or set(body) != {"confirmation"} or not isinstance(body["confirmation"], str):
            raise bad
        return body["confirmation"]

    def reply(self, status, body):
        data = json.dumps(body, separators=(",", ":")).encode()
        self.request_version = "HTTP/1.1"  # a status line even if the request named no version
        self.send_response_only(status)  # no Server or Date header, and no logging
        for name, value in (("Content-Type", "application/json"), ("Content-Length", str(len(data))),
                            ("Cache-Control", "no-store"), ("Connection", "close")):
            self.send_header(name, value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def finish(self):
        super().finish()
        # Closing with bytes unread resets the connection, which can lose the answer.
        with contextlib.suppress(OSError):
            self.connection.shutdown(socket.SHUT_WR)
            self.connection.settimeout(0.5)
            unread = 0
            while unread < DRAIN_LIMIT and (part := self.connection.recv(4096)):
                unread += len(part)
