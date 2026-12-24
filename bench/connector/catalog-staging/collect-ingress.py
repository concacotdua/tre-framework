#!/usr/bin/env python3
"""Write octet-counted HAProxy messages to a local file."""

from pathlib import Path
from socketserver import StreamRequestHandler, ThreadingTCPServer
import sys


class Handler(StreamRequestHandler):
    def handle(self):
        with output.open("ab", buffering=0) as log:
            while first := self.rfile.read(1):
                length = first
                while (byte := self.rfile.read(1)) != b" ":
                    if not byte.isdigit() or len(length) == 5:
                        raise ValueError("Invalid syslog frame length")
                    length += byte
                size = int(length)
                message = self.rfile.read(size)
                if len(message) != size:
                    raise ValueError("Incomplete syslog frame")
                log.write(message.rstrip(b"\n") + b"\n")


if __name__ == "__main__":
    output = Path(sys.argv[1])
    with ThreadingTCPServer(("0.0.0.0", 5514), Handler) as server:
        server.serve_forever()
