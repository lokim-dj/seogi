"""A stand-in for the VirusTotal API v3, for scripts/ci/virustotal-scan.test.sh.

Answers with the saved sample replies in virustotal-fixtures/. What it does is
set by environment variables (see the test). Every request is written to
FAKE_LOG as "METHOD PATH key=ok|bad".
"""

import http.server
import json
import os
import pathlib
import sys

FIXTURES = pathlib.Path(__file__).resolve().parent / "virustotal-fixtures"
KNOWN = set(filter(None, os.environ.get("FAKE_KNOWN", "").split(",")))
PENDING = set(filter(None, os.environ.get("FAKE_PENDING", "").split(",")))
LOOKUP_ERROR = os.environ.get("FAKE_LOOKUP_ERROR") == "1"
NEVER_DONE = os.environ.get("FAKE_NEVER_DONE") == "1"
QUOTA_FIRST = os.environ.get("FAKE_QUOTA_FIRST") == "1"
KEY = os.environ["FAKE_KEY"]
LOG = os.environ["FAKE_LOG"]
polls: dict[str, int] = {}
uploads = 0
requests = 0


def fixture(name: str, **subst: str) -> bytes:
    text = (FIXTURES / name).read_text()
    for k, v in subst.items():
        text = text.replace(k, v)
    return text.encode()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args: object) -> None:
        pass

    def reply(self, code: int, body: bytes) -> None:
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def handle_any(self, method: str) -> None:
        global uploads, requests
        requests += 1
        ok = self.headers.get("x-apikey") == KEY
        with open(LOG, "a") as f:
            f.write(f"{method} {self.path} key={'ok' if ok else 'bad'}\n")
        length = int(self.headers.get("Content-Length") or 0)
        if length:
            self.rfile.read(length)
        if not ok:
            return self.reply(401, b'{"error":{"code":"WrongCredentialsError","message":"Wrong API key"}}')
        if QUOTA_FIRST and requests == 1:
            return self.reply(429, fixture("quota.json"))
        base = f"http://127.0.0.1:{self.server.server_port}/api/v3"
        parts = self.path.split("/")
        if method == "GET" and self.path == "/api/v3/files/upload_url":
            return self.reply(200, fixture("upload-url.json", UPLOAD_URL=f"{base}/big-upload"))
        if method == "GET" and self.path.startswith("/api/v3/files/"):
            sha = parts[-1]
            if LOOKUP_ERROR:
                return self.reply(500, fixture("server-error.json"))
            if sha in KNOWN:
                return self.reply(200, fixture("file-known.json", SHA=sha))
            if sha in PENDING:
                return self.reply(200, fixture("file-pending.json", SHA=sha))
            return self.reply(404, fixture("not-found.json", SHA=sha))
        if method == "POST" and self.path in ("/api/v3/files", "/api/v3/big-upload"):
            uploads += 1
            return self.reply(200, fixture("upload.json", ANALYSIS_ID=f"an-{uploads}"))
        if method == "GET" and self.path.startswith("/api/v3/analyses/"):
            aid = parts[-1]
            polls[aid] = polls.get(aid, 0) + 1
            name = "analysis-queued.json" if NEVER_DONE or polls[aid] == 1 else "analysis-completed.json"
            return self.reply(200, fixture(name, ANALYSIS_ID=aid, SHA="unused"))
        return self.reply(404, b'{"error":{"code":"NotFoundError","message":"no route"}}')

    def do_GET(self) -> None:
        self.handle_any("GET")

    def do_POST(self) -> None:
        self.handle_any("POST")


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
pathlib.Path(sys.argv[1]).write_text(str(server.server_port))
server.serve_forever()
