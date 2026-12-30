"""Measure the full start of two pre-created Linux app containers."""

import argparse
from contextlib import contextmanager
from datetime import datetime
import http.client
import json
from pathlib import Path
from statistics import median
import socket
import subprocess
import time
from uuid import uuid4


def docker(*arguments, data=None):
    return subprocess.check_output(["docker", *arguments], input=data, text=True)


def request(port, path):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=0.35)
    try:
        connection.request("GET", path)
        response = connection.getresponse()
        return response.status, response.read()
    finally:
        connection.close()


def epoch_ns(timestamp):
    return round(datetime.fromisoformat(timestamp.replace("Z", "+00:00")).timestamp() * 1e9)


@contextmanager
def database(prefix):
    network = docker("network", "create", prefix).strip()
    name = f"{prefix}-pg"
    try:
        docker("run", "-d", "--name", name, "--network", network, "--network-alias", "pg",
               "-e", "POSTGRES_USER=tre_bench", "-e", "POSTGRES_HOST_AUTH_METHOD=trust",
               "postgres:17-alpine")
        for _ in range(100):
            ready = subprocess.run(["docker", "exec", name, "pg_isready", "-h", "127.0.0.1", "-U", "tre_bench"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if ready.returncode == 0:
                break
            time.sleep(0.2)
        else:
            raise RuntimeError("PostgreSQL did not accept TCP connections")
        schema = Path("starters/saas/migrations/001_saas.sql").read_text()
        seed = """
          INSERT INTO saas_projects (name, region)
          SELECT 'bench-app-' || lpad(n::text, 4, '0'), 'sgp1'
          FROM generate_series(1, 240) AS n;
        """
        for arm in ("tre", "next"):
            docker("exec", name, "createdb", "-U", "tre_bench", f"saas_{arm}")
            docker("exec", "-i", name, "psql", "-qX", "-v", "ON_ERROR_STOP=1",
                   "-U", "tre_bench", "-d", f"saas_{arm}", data=schema + seed)
        yield network
    finally:
        subprocess.run(["docker", "rm", "-f", "-v", name], check=False)
        docker("network", "rm", network)


def measure(network, arm, image, label, output, profile=False):
    name = f"{network}-{arm}-{label}"
    dsn = f"postgresql://tre_bench@pg:5432/saas_{arm}?sslmode=disable"
    env = ["-e", f"DATABASE_URL={dsn}"]
    if arm == "tre":
        env = ["-e", f"TRE_DATABASE_URL={dsn}", "-e", "TRE_REQUIRE_DATABASE=1",
               "-e", "TRE_WORKERS=1", "-e", "TRE_DB_POOL_PER_WORKER=2"]
        if profile:
            env.extend(("-e", "TRE_PROFILE_ROUTES=1"))
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    docker("create", "--name", name, "--network", network, "--read-only", "--tmpfs", "/tmp",
           "--cpus", "2", "-p", f"127.0.0.1:{port}:8080", *env, image)
    try:
        started_wall = time.time_ns()
        started_mono = time.monotonic_ns()
        deadline = started_mono + 12_000_000_000
        tries = 0
        start_returned = None
        with subprocess.Popen(["docker", "start", name], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE) as boot:
            while time.monotonic_ns() < deadline:
                if boot.poll() not in (None, 0):
                    raise RuntimeError(boot.stderr.read().decode())
                if start_returned is None and boot.returncode == 0:
                    start_returned = time.monotonic_ns()
                tries += 1
                try:
                    status, body = request(port, "/")
                    if status == 200 and b"bench-app-0240" in body:
                        ended_mono = time.monotonic_ns()
                        break
                except (OSError, http.client.HTTPException):
                    pass
                time.sleep(0.003)
            else:
                boot.kill()
                raise RuntimeError(f"{name} did not render the seeded dashboard")
            if boot.wait(timeout=4) != 0:
                raise RuntimeError(boot.stderr.read().decode())
            if start_returned is None:
                start_returned = time.monotonic_ns()
        for _ in range(20):
            status, filtered = request(port, "/?q=bench-app&status=active&sort=name&page=2")
            if status != 200 or b"bench-app-0021" not in filtered:
                raise RuntimeError(f"{name} returned an unexpected filtered response")
        rss = docker("run", "--rm", "--network", "none", "--pid", f"container:{name}",
                     "--entrypoint", "sh", "postgres:17-alpine", "-c", 'grep "^VmRSS:" /proc/1/status')
        state_started = docker("inspect", "--format", "{{.State.StartedAt}}", name).strip()
        return {"arm": arm, "round": label, "profiled": profile, "tries": tries,
                "cold_ms": (ended_mono - started_mono) / 1e6,
                "docker_start_return_ms": (start_returned - started_mono) / 1e6,
                "initiated_epoch_ns": started_wall, "container_started_at": state_started,
                "container_started_ms_from_call": (epoch_ns(state_started) - started_wall) / 1e6,
                "rss_kib": int(rss.split()[1])}
    finally:
        logs = subprocess.run(["docker", "logs", "--timestamps", name], capture_output=True, text=True)
        (output / f"{arm}-{label}.server.log").write_text(logs.stdout + logs.stderr)
        docker("rm", "-f", name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("tre_image")
    parser.add_argument("next_image")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    images = {"tre": args.tre_image, "next": args.next_image}
    rows = []
    with database(f"tre-cold-{uuid4().hex[:10]}") as network, (args.output / "samples.jsonl").open("w") as evidence:
        for index in range(7):
            for arm in (("tre", "next") if index % 2 == 0 else ("next", "tre")):
                row = measure(network, arm, images[arm], str(index + 1), args.output)
                evidence.write(json.dumps(row) + "\n")
                evidence.flush()
                rows.append(row)
        for index in range(3):
            row = measure(network, "tre", images["tre"], f"profile-{index + 1}", args.output, profile=True)
            evidence.write(json.dumps(row) + "\n")
            evidence.flush()
    summary = {}
    for arm, image in images.items():
        info = json.loads(docker("image", "inspect", image))[0]
        group = [row for row in rows if row["arm"] == arm]
        summary[arm] = {"id": info["Id"], "architecture": info["Architecture"],
                        "user": info["Config"]["User"], "size_bytes": info["Size"],
                        "cold_ms": median(row["cold_ms"] for row in group),
                        "rss_kib": median(row["rss_kib"] for row in group),
                        "max_rss_kib": max(row["rss_kib"] for row in group)}
    tre = summary["tre"]
    summary["gate"] = {"size": tre["size_bytes"] < 25_000_000, "cold": tre["cold_ms"] < 50,
                       "rss": tre["max_rss_kib"] * 1024 < 40_000_000}
    result = json.dumps(summary, indent=2) + "\n"
    (args.output / "summary.json").write_text(result)
    print(result, end="")
    return 0 if all(summary["gate"].values()) else 2


if __name__ == "__main__":
    raise SystemExit(main())
