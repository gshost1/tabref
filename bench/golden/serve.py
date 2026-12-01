#!/usr/bin/env python3
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from json import dumps
from pathlib import Path
from urllib.parse import urlsplit

FIXTURES = Path(__file__).resolve().parent / "fixtures"
ALIASES = {
    "/form-error": "/change_report_form_error.html",
    "/form-fields": "/change_report_form_fields.html",
    "/native-fields": "/change_report_native_fields.html",
}


class Handler(SimpleHTTPRequestHandler):
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map, ".html": "text/html; charset=utf-8"}

    def send_head(self):
        path = urlsplit(self.path).path
        if path == "/json/version":
            url = f"ws://127.0.0.1:{self.server.server_port}/devtools/browser/golden-denied"
            body = dumps({"webSocketDebuggerUrl": url}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            return BytesIO(body)
        if path == "/devtools/browser/golden-denied":
            self.protocol_version = "HTTP/1.1"
            self.send_response(403)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return None
        if path == "/report.csv":
            report = FIXTURES / "report.csv"
            self.send_response(200)
            self.send_header("Content-Type", "text/csv")
            self.send_header("Content-Disposition", 'attachment; filename="report.csv"')
            self.send_header("Content-Length", str(report.stat().st_size))
            self.end_headers()
            return report.open("rb")
        self.path = ALIASES.get(path, self.path)
        return super().send_head()

    def send_header(self, keyword, value):
        if keyword.lower() not in ("date", "last-modified"):
            super().send_header(keyword, value)

    def log_message(self, *_args):
        pass


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=FIXTURES)) as server:
        print(server.server_port, flush=True)
        server.serve_forever()
