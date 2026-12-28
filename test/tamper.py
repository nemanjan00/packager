#!/usr/bin/env python3
"""Proxy that changes repository metadata on the way, as an attacker on the network could.
usage: tamper.py PORT UPSTREAM"""
import sys
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

EDITS = {
    "InRelease": lambda b: b.replace(b"Label: packager", b"Label: evil"),
    "Release": lambda b: b.replace(b"Label: packager", b"Label: evil"),
    "repomd.xml": lambda b: b + b"<!-- evil -->\n",
    "packager.db": lambda b: b + b"\0" * 512,
}


class Proxy(BaseHTTPRequestHandler):
    def do_GET(self):
        try:
            with urllib.request.urlopen(sys.argv[2] + self.path) as r:
                status, body = r.status, r.read()
        except urllib.error.HTTPError as e:
            status, body = e.code, b""
        body = EDITS.get(self.path.rsplit("/", 1)[-1], lambda b: b)(body)
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Proxy).serve_forever()
