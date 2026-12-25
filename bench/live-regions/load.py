#!/usr/bin/env python3
"""Open concurrent SSE clients on a loopback Tre live board and verify fan-out."""

import argparse
import asyncio
from contextlib import closing
import http.client
import json
import math
from pathlib import Path
import time
from urllib.parse import urlencode

# HTTP/1.1 can need two 25-second writes to observe a graceful peer close.
DRAIN_TIMEOUT_SECONDS = 55


class Stream(asyncio.Protocol):
    def __init__(self, loop, port):
        self.ready = loop.create_future()
        self.port = port
        self.transport = None
        self.tail = b""
        self.heartbeat = False
        self.delivered_at = None
        self.closed = False

    def connection_made(self, transport):
        self.transport = transport
        transport.write((
            f"GET /_tre/live-region?topic=board%3Amain&id=task-list HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{self.port}\r\nAccept: text/event-stream\r\n\r\n"
        ).encode())

    def data_received(self, data):
        data = self.tail + data
        if not self.ready.done():
            if b"retry: 2000" in data and b"HTTP/1.1 200" in data:
                self.ready.set_result(None)
            elif b"\r\n" in data and not data.startswith(b"HTTP/1.1 200"):
                self.ready.set_exception(RuntimeError(repr(data.split(b"\r\n", 1)[0])))
        if b": keepalive" in data:
            self.heartbeat = True
        if self.marker in data and self.delivered_at is None:
            self.delivered_at = time.monotonic()
        self.tail = data[-256:]

    def connection_lost(self, exc):
        self.closed = True
        if not self.ready.done():
            self.ready.set_exception(ConnectionError(str(exc or "closed before the SSE greeting")))


def process_sample(pid):
    fields = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in {"VmRSS", "VmHWM", "Threads"}:
            fields[key] = value.strip()
    fields["openFds"] = len(list(Path(f"/proc/{pid}/fd").iterdir()))
    return fields


def publish(port, marker):
    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as connection:
        connection.request("POST", "/", urlencode({"title": marker}), {
            "Content-Type": "application/x-www-form-urlencoded",
            "Origin": f"http://127.0.0.1:{port}",
        })
        result = connection.getresponse()
        result.read()
        if (result.status, result.getheader("location")) != (303, "/"):
            raise RuntimeError(f"expected the task action to redirect, got {result.status}")


async def verify(args):
    loop = asyncio.get_running_loop()
    streams = []
    marker = f"Live proof {time.time_ns()}"
    Stream.marker = marker.encode()
    initial = process_sample(args.server_pid)
    started = time.monotonic()

    async def connect(index):
        stream = Stream(loop, args.port)
        source = f"127.0.{index // 225000}.{2 + index // 15000 % 15}"
        await asyncio.wait_for(
            loop.create_connection(lambda: stream, "127.0.0.1", args.port, local_addr=(source, 0)), 12
        )
        streams.append(stream)
        await asyncio.wait_for(stream.ready, 12)

    try:
        for begin in range(0, args.connections, 500):
            await asyncio.gather(*(connect(i) for i in range(begin, min(begin + 500, args.connections))))
            if len(streams) % 5000 == 0 or len(streams) == args.connections:
                print(f"Connected {len(streams)}/{args.connections}", flush=True)
        connected_seconds = time.monotonic() - started
        await asyncio.sleep(args.idle_seconds)
        peak = process_sample(args.server_pid)
        alive = sum(not stream.closed for stream in streams)
        heartbeats = sum(stream.heartbeat for stream in streams)
        if alive != args.connections or heartbeats != args.connections:
            raise RuntimeError(f"after idle: {alive} open, {heartbeats} received keepalive")
        published = time.monotonic()
        await asyncio.to_thread(publish, args.port, marker)
        until = published + 15
        while time.monotonic() < until and any(stream.delivered_at is None for stream in streams):
            await asyncio.sleep(.02)
        samples = sorted((stream.delivered_at - published) * 1000 for stream in streams if stream.delivered_at)
        for stream in streams:
            stream.transport.close()
        disconnect = time.monotonic()
        while True:
            drained = process_sample(args.server_pid)
            if drained["openFds"] <= initial["openFds"] + 64 or time.monotonic() - disconnect > DRAIN_TIMEOUT_SECONDS:
                break
            await asyncio.sleep(.25)
        cleaned = drained["openFds"] <= initial["openFds"] + 64
        report = {
            "pass": len(samples) == args.connections and cleaned,
            "connections": args.connections,
            "aliveAfterIdle": alive,
            "receivedKeepalive": heartbeats,
            "receivedUpdate": len(samples),
            "connectedSeconds": round(connected_seconds, 3),
            "idleSeconds": args.idle_seconds,
            "p99FanoutMs": round(samples[math.ceil(len(samples) * .99) - 1], 3) if samples else None,
            "maxFanoutMs": round(samples[-1], 3) if samples else None,
            "processBefore": initial,
            "processAfterIdle": peak,
            "processAfterDisconnect": drained,
            "drainSeconds": round(time.monotonic() - disconnect, 3),
            "drainBudgetSeconds": DRAIN_TIMEOUT_SECONDS,
            "latencyMs": [round(value, 3) for value in samples],
        }
        args.output.write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({key: value for key, value in report.items() if key != "latencyMs"}, indent=2))
        if not report["pass"]:
            raise RuntimeError("fan-out or descriptor cleanup did not pass")
    finally:
        for stream in streams:
            stream.transport.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server-pid", type=int, required=True)
    parser.add_argument("--port", type=int, default=8080)
    parser.add_argument("--connections", type=int, default=50000, choices=range(1, 100001), metavar="COUNT")
    parser.add_argument("--idle-seconds", type=int, default=30)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.idle_seconds < 26:
        parser.error("idle phase must include at least one 25-second keepalive")
    asyncio.run(verify(args))
