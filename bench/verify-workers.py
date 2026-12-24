#!/usr/bin/env python3
"""Verify real Tre processes share one listener and all workers answer HTTP."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
from threading import Thread
import time
from urllib.parse import urlencode
from uuid import uuid4


ROOT = Path(__file__).resolve().parent.parent


def unused_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def request(port, path, form=None):
    connection = HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        if form is None:
            connection.request("GET", path)
        else:
            connection.request("POST", path, urlencode(form), {
                "Content-Type": "application/x-www-form-urlencoded",
                "Origin": f"http://127.0.0.1:{port}",
            })
        response = connection.getresponse()
        return response.status, dict(response.getheaders()), response.read()
    finally:
        connection.close()


@contextmanager
def release_proxy(upstream):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            status, headers, body = request(self.server.upstream, self.path)
            self.send_response(status)
            for key, value in headers.items():
                if key.lower() not in {"connection", "content-length", "date", "server", "transfer-encoding"}:
                    self.send_header(key, value)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as proxy:
        proxy.upstream = upstream
        thread = Thread(target=proxy.serve_forever, daemon=True)
        thread.start()
        try:
            yield proxy
        finally:
            proxy.shutdown()
            thread.join()


@contextmanager
def server(command, environment, logfile, port, *, require_clean_stop=False):
    with logfile.open("wb") as stream:
        process = subprocess.Popen(command, cwd=ROOT, env=environment, stdout=stream, stderr=stream)
        verified = False
        try:
            for _ in range(100):
                if process.poll() is not None:
                    break
                try:
                    if request(port, "/")[0] == 200:
                        break
                except OSError:
                    pass
                time.sleep(0.1)
            else:
                raise AssertionError(f"Server readiness timed out: {command}")
            assert process.poll() is None, f"Server stopped: {command}"
            yield
            assert process.poll() is None, f"Server stopped during checks: {command}"
            verified = True
        except BaseException:
            print(logfile.read_text(errors="replace"), flush=True)
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            if verified and require_clean_stop and process.returncode != 0:
                print(logfile.read_text(errors="replace"), flush=True)
                raise AssertionError(f"Server did not stop cleanly after SIGTERM: {process.returncode}")


def check_distribution(executor, port, route, worker_count, match):
    seen = set()
    for status, headers, body in executor.map(
        lambda _: request(port, route), range(max(96, worker_count * 64))
    ):
        assert status == 200 and match in body, (route, status)
        request_id = next(value for key, value in headers.items() if key.lower() == "x-request-id")
        # Giong RequestId uses 16 process hex digits, 4 worker digits and 12 counter digits.
        assert re.fullmatch(r"[0-9a-f]{32}", request_id), request_id
        seen.add(int(request_id[16:20], 16))
    assert seen == set(range(worker_count)), (route, sorted(seen))
    return sorted(seen)


def check_driver(logfile, driver, workers, port):
    bound = re.findall(
        rf"worker=(\d+) driver={re.escape(driver)} listening on http://127\.0\.0\.1:{port}\b",
        logfile.read_text(),
    )
    assert sorted(map(int, bound)) == list(range(workers)), logfile.read_text()


def release_kernel(port):
    status, _, html = request(port, "/")
    kernel = re.search(rb'(/_tre/releases/[a-f0-9]{64}/kernel\.js)', html)
    assert status == 200 and kernel is not None, (status, html)
    return kernel[1].decode()


def page_qrl_registry(port, route):
    status, _, html = request(port, route)
    registry = re.search(rb'<script type="application/json" id="tre-qrl-registry">(.*?)</script>', html)
    assert status == 200 and registry is not None, (route, status, html)
    return json.loads(registry[1])


def immutable_asset(port, path):
    status, headers, body = request(port, path)
    assert status == 200 and body, (status, path)
    cache_control = next((value for key, value in headers.items() if key.lower() == "cache-control"), "")
    assert "immutable" in cache_control.lower(), headers
    return body


def release_handlers(dist):
    manifest = json.loads((dist / "tre-manifest.json").read_text())
    return {chunk["path"] for chunk in manifest["chunks"].values() if chunk["is_interactive"]}


def main():
    if os.uname().sysname != "Linux":
        raise SystemExit("verify-workers.py requires Linux with Giong")
    workers = int(os.getenv("TRE_TEST_WORKERS", "2"))
    if workers < 2:
        raise SystemExit("TRE_TEST_WORKERS must be at least 2")
    drivers = os.getenv("TRE_TEST_DRIVERS", "epoll io_uring").split()
    if not drivers or any(driver not in {"epoll", "io_uring"} for driver in drivers):
        raise SystemExit("TRE_TEST_DRIVERS must contain epoll and/or io_uring")

    target = Path(os.getenv("CARGO_TARGET_DIR", "target"))
    if not target.is_absolute():
        target = ROOT / target
    env = {**os.environ, "CARGO_TARGET_DIR": str(target), "TRE_WORKERS": str(workers)}
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "tre-cli", "-p", "tre-demo",
         "--bin", "tre-cli", "--bin", "tre-task-board"], cwd=ROOT, env=env, check=True,
    )
    cli = target / "release" / "tre-cli"
    board = target / "release" / "tre-task-board"

    with tempfile.TemporaryDirectory(prefix="tre-workers-") as scratch, ThreadPoolExecutor(max_workers=16) as executor:
        directory = Path(scratch)
        source = directory / "routes"
        source.mkdir()
        fixture = (ROOT / "bench/fixtures/tre/index.tsx").read_text()
        (source / "another.tsx").write_text(fixture)
        updated = fixture.replace("count.value++;", "count.value += 2;")
        assert updated != fixture
        database_url = os.getenv("TRE_TEST_DATABASE_URL")
        board_dist = directory / "task-board-dist"
        if database_url:
            subprocess.run([cli, "build", "examples/tre-demo/dogfood/routes", board_dist], cwd=ROOT, check=True)
        for driver in drivers:
            dist = directory / driver
            (source / "index.tsx").write_text(fixture)
            subprocess.run([cli, "build", source, dist], cwd=ROOT, check=True)
            driver_env = {**env, "GIONG_DRIVER": driver}
            port = unused_port()
            address = f"127.0.0.1:{port}"
            log = directory / "serve.log"
            with server([cli, "serve", dist, address], driver_env, log, port):
                seen = check_distribution(executor, port, "/", workers, b"Resumable Counter")
                check_driver(log, driver, workers, port)
                first_path = release_kernel(port)
                first_bytes = immutable_asset(port, first_path)
                first_handlers = {path: immutable_asset(port, path) for path in release_handlers(dist)}
                assert first_handlers
                root_registry = page_qrl_registry(port, "/")
                other_registry = page_qrl_registry(port, "/another")
                assert root_registry and other_registry and set(root_registry).isdisjoint(other_registry)
                registry_paths = {path for path, _ in [*root_registry.values(), *other_registry.values()]}
                assert registry_paths == set(first_handlers)
                assert all(path.encode() not in first_bytes for path in registry_paths)
                missing_path = first_path.removesuffix("kernel.js") + "missing-QRL.js"
                status, headers, body = request(port, missing_path)
                assert status == 404 and json.loads(body)["code"] == "TRE-Q0301", (status, body)
                assert any(key.lower() == "content-type" and "application/problem+json" in value
                           for key, value in headers.items()), headers
                (source / "index.tsx").write_text(updated)
                subprocess.run([cli, "build", source, dist], cwd=ROOT, check=True)
                next_port = unused_port()
                next_address = f"127.0.0.1:{next_port}"
                next_log = directory / "serve-next.log"
                with server([cli, "serve", dist, next_address], driver_env, next_log, next_port):
                    check_distribution(executor, next_port, "/", workers, b"Resumable Counter")
                    check_driver(next_log, driver, workers, next_port)
                    next_path = release_kernel(next_port)
                    next_bytes = immutable_asset(next_port, next_path)
                    assert first_path != next_path and release_kernel(port) == first_path
                    assert immutable_asset(next_port, first_path) == first_bytes
                    assert immutable_asset(port, next_path) == next_bytes
                    for path, original in first_handlers.items():
                        assert immutable_asset(next_port, path) == original
                    next_handlers = {path: immutable_asset(next_port, path) for path in release_handlers(dist)}
                    for path, content in next_handlers.items():
                        assert immutable_asset(port, path) == content
                    with release_proxy(port) as proxy:
                        proxy_port = proxy.server_address[1]
                        assert release_kernel(proxy_port) == first_path
                        proxy.upstream = next_port
                        assert release_kernel(proxy_port) == next_path
                        assert immutable_asset(proxy_port, first_path) == first_bytes
                        for path, content in first_handlers.items():
                            assert immutable_asset(proxy_port, path) == content
                        proxy.upstream = port
                        assert release_kernel(proxy_port) == first_path
                        assert immutable_asset(proxy_port, next_path) == next_bytes
                        for path, content in next_handlers.items():
                            assert immutable_asset(proxy_port, path) == content
                print(json.dumps({"driver": driver, "app": "tre serve", "workers": seen,
                                  "missing_asset": status, "rollover": True, "proxy_rollback": True}))

            port = unused_port()
            address = f"127.0.0.1:{port}"
            log = directory / "board.log"
            with server([board], {**driver_env, "TRE_BOARD_ADDR": address}, log, port):
                seen = check_distribution(executor, port, "/tasks/1", workers, b"Publish release notes")
                check_driver(log, driver, workers, port)
                titles = [f"Concurrent task {index:02d}" for index in range(24)]
                responses = list(executor.map(lambda title: request(port, "/", {"title": title}), titles))
                assert all(status == 303 for status, _, _ in responses), responses
                status, _, html = request(port, "/")
                assert status == 200
                for title in titles:
                    assert html.count(title.encode()) == 1, title
                print(json.dumps({"driver": driver, "app": "tre-task-board", "workers": seen, "writes": len(titles)}))

            if database_url:
                board_env = {**driver_env, "TRE_DATABASE_URL": database_url}
                subprocess.run([cli, "migrate", "task-board"], cwd=ROOT, env=board_env, check=True)
                port = unused_port()
                address = f"127.0.0.1:{port}"
                log = directory / "board-postgres.log"
                command = [cli, "serve", board_dist, address, "task-board"]
                title = f"Persisted before restart {uuid4().hex}"
                with server(command, board_env, log, port, require_clean_stop=True):
                    seen = check_distribution(executor, port, "/tasks/1", workers, b"Publish release notes")
                    check_driver(log, driver, workers, port)
                    status, _, _ = request(port, "/", {"title": title})
                    assert status == 303, status
                restart_log = directory / "board-postgres-restart.log"
                with server(command, board_env, restart_log, port, require_clean_stop=True):
                    status, _, body = request(port, "/")
                    assert status == 200 and body.count(title.encode()) == 1, status
                    check_driver(restart_log, driver, workers, port)
                print(json.dumps({"driver": driver, "app": "tre serve task-board", "workers": seen,
                                  "postgres_write_survives_restart": True, "clean_shutdown": True}))


if __name__ == "__main__":
    main()
