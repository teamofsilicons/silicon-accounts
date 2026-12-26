"""Everybody Accounts calls in the tests of this folder, in one small program.

- An app's webhook address: takes every delivery, lists them at GET /. PUT /slow {"seconds"} makes
  it think that long about each one.
- Other services (Ting, Organizations, ...): PUT /answers {"path", "status", "body"} says what a path
  answers from then on. GET /asked lists every request to such a path, with its headers and body.
"""

import json
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

seen, asked, answers, slow = [], [], {}, [0]


class Receiver(BaseHTTPRequestHandler):
    def do_any(self):
        raw = self.rfile.read(int(self.headers["Content-Length"] or 0))
        path = self.path.split("?")[0]
        if self.command == "PUT" and path == "/answers":
            answer = json.loads(raw)
            answers[answer["path"]] = (answer["status"], json.dumps(answer["body"]).encode())
            self.answer(b"{}")
        elif self.command == "PUT" and path == "/slow":
            slow[0] = json.loads(raw)["seconds"]
            self.answer(b"{}")
        elif self.command == "GET" and path in ("/", "/asked"):
            self.answer(json.dumps(seen if path == "/" else asked).encode())
        elif path in answers:
            headers = {k.lower(): v for k, v in self.headers.items()}
            asked.append({"method": self.command, "path": self.path, "headers": headers, "body": raw.decode()})
            status, body = answers[path]
            self.answer(body, status)
        elif delivery := self.headers["X-Accounts-Delivery-Id"]:
            body = json.loads(raw)
            seen.append({"delivery": delivery, "event": body["event_id"], "type": body["type"]})
            time.sleep(slow[0])
            self.answer(b"{}")
        else:
            self.answer(b"{}", 404)

    do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_any

    def answer(self, body, status=200):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    import sys

    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8080
    ThreadingHTTPServer(("", port), Receiver).serve_forever()
