"""An app's webhook address for two-copies.sh: takes every delivery, lists them at GET /."""

import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

seen = []


class Receiver(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        seen.append(
            {
                "delivery": self.headers["X-Accounts-Delivery-Id"],
                "event": body["event_id"],
                "type": body["type"],
            }
        )
        self.answer(b"{}")

    def do_GET(self):
        self.answer(json.dumps(seen).encode())

    def answer(self, body):
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("", 8080), Receiver).serve_forever()
