import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stats } from "./pilot-soak.mjs";
import { pilotFetch as fetch } from "./pilot-transport.mjs";

const [base, sloPath, primary, survivor] = process.argv.slice(2);
const { server: slo } = JSON.parse(readFileSync(sloPath, "utf8"));
const rate = slo.arrivalsPerSecond;
const rates = (process.env.TRE_PILOT_CAPACITY_RATES ??
  [rate, 300, 450, 650, 900, 1200, 1800, 2400, 3600, 5000].join(",")).split(",").map(Number);
const seconds = Number(process.env.TRE_PILOT_CAPACITY_SECONDS ?? 10);
assert.ok(Number.isInteger(seconds) && seconds >= 5 && seconds <= 60);
assert.ok(rates[0] === rate && rates.length > 1 && rates.every((n, i) =>
  Number.isInteger(n) && n <= 5000 && (i === 0 || n > rates[i - 1])));
assert.ok([primary, survivor].every((pid) => /^[1-9][0-9]*$/.test(pid)) && primary !== survivor);

const workload = [
  ["/", "Build on Gióng", "list"], ["/", "Explore modules", "list"],
  ["/?q=postgresql", "Gióng PostgreSQL", "search"], ["/modules/giong-web", "When to use it", "detail"],
];
const round = (value) => +value.toFixed(3);
const log = (type, fields) => console.log(JSON.stringify({ type, ...fields }));

async function read(index) {
  const [path, expected] = workload[index % workload.length];
  const response = await fetch(new URL(path, base), { headers: { "accept-encoding": "gzip" },
    signal: AbortSignal.timeout(3000) });
  const body = await response.text();
  return { status: response.status, upstream: response.headers.get("x-pilot-upstream"),
    ok: response.status === 200 && body.includes(expected) };
}

async function traffic(target, duration, killAfter = null) {
  const started = performance.now() + 50;
  const end = started + 1000 * duration;
  const pending = new Set();
  const rows = [];
  let killedAt = null;
  for (let index = 0; index < target * duration; index++) {
    const due = started + index * 1000 / target;
    while (performance.now() < due) await Bun.sleep(Math.ceil(due - performance.now()));
    const sent = performance.now();
    if (killAfter !== null && killedAt === null && sent >= started + 1000 * killAfter) {
      process.kill(Number(primary), "SIGKILL");
      killedAt = sent;
    }
    if (pending.size >= 256 || sent >= end) {
      rows.push({ index, due, dropped: true, ok: false });
      continue;
    }
    const request = (async () => {
      let result;
      try { result = await read(index); }
      catch { result = { status: 0, upstream: null, ok: false }; }
      rows.push({ index, due, sent, ms: performance.now() - due, ...result });
    })();
    pending.add(request);
    void request.then(() => pending.delete(request));
  }
  await Promise.all(pending);
  return { rows, killedAt };
}

function summarize(rows, target, duration) {
  const latencies = rows.filter((row) => !row.dropped).map((row) => row.ms).sort((a, b) => a - b);
  const pct = (q) => latencies.length ? round(latencies[Math.ceil(q * latencies.length) - 1]) : null;
  const dropped = rows.length - latencies.length;
  const failures = rows.filter((row) => !row.ok).length;
  const upstreams = {};
  const byRoute = {};
  for (const row of rows) {
    if (row.ok && row.upstream) upstreams[row.upstream] = (upstreams[row.upstream] ?? 0) + 1;
    const route = workload[row.index % workload.length][2];
    (byRoute[route] ??= []).push(row);
  }
  const sentRate = (rows.length - dropped) / duration;
  const p95Ms = pct(.95);
  const p99Ms = pct(.99);
  const pass = rows.length === target * duration && sentRate >= target * slo.minAchievedRateFraction &&
    failures / rows.length <= slo.maxErrorFraction && p95Ms !== null && p95Ms <= slo.maxP95Ms && p99Ms <= slo.maxP99Ms;
  const routeMetrics = Object.fromEntries(Object.entries(byRoute).map(([route, samples]) => {
    const timings = samples.filter((row) => !row.dropped).map((row) => row.ms).sort((a, b) => a - b);
    const routeP99Ms = timings.length ? round(timings[Math.ceil(.99 * timings.length) - 1]) : null;
    return [route, { attempts: samples.length, failures: samples.filter((row) => !row.ok).length, p99Ms: routeP99Ms }];
  }));
  return { pass, attempts: rows.length, failures, dropped, sentRate: round(sentRate), p95Ms, p99Ms, upstreams, byRoute: routeMetrics };
}

for (let index = 0; index < 40; index++) assert.ok((await read(index)).ok, "Replica warmup request failed");
let highestPassingRate = null;
let firstFailingRate = null;
for (const target of rates) {
  const pids = [primary, survivor];
  const before = pids.map(stats);
  const { rows } = await traffic(target, seconds);
  const after = pids.map(stats);
  const metrics = summarize(rows, target, seconds);
  const cpuUs = round(after.reduce((sum, sample, i) => sum + sample.nanos - before[i].nanos, 0) / 1000 /
    Math.max(1, metrics.attempts - metrics.dropped));
  const replicaPeakRssMiB = after.map((sample) => round(sample.peakRss));
  const pass = metrics.pass && Object.keys(metrics.upstreams).length === 2 &&
    cpuUs <= slo.maxAppCpuUsPerRequest && replicaPeakRssMiB.every((rss) => rss <= slo.maxAppPeakRssMiB);
  log("capacity-stage", { target, seconds, ...metrics, cpuUs, replicaPeakRssMiB, pass });
  if (!pass) { firstFailingRate = target; break; }
  highestPassingRate = target;
}
log("capacity-result", { highestPassingRate, firstFailingRate });

const steadySeconds = 5;
const transitionSeconds = 1;
const { rows, killedAt } = await traffic(rate, 2 * steadySeconds + transitionSeconds, steadySeconds);
assert.notEqual(killedAt, null, "No replica was stopped");
const before = summarize(rows.filter((row) => row.index < steadySeconds * rate), rate, steadySeconds);
const transitionEnd = (steadySeconds + transitionSeconds) * rate;
const stable = summarize(rows.filter((row) => row.index >= transitionEnd), rate, steadySeconds);
const transition = summarize(rows.filter((row) => row.index >= steadySeconds * rate && row.index < transitionEnd),
  rate, transitionSeconds);
const pass = before.pass && before.upstreams.current > 0 && before.upstreams.candidate > 0 &&
  stable.pass && Object.keys(stable.upstreams).length === 1 && stable.upstreams.candidate > 0;
log("replica-loss", { killed: "current", signal: "SIGKILL", target: rate, transitionSeconds, before, transition, stable, pass });
assert.ok(highestPassingRate >= rate, "Replicas failed the baseline capacity stage");
assert.ok(pass, "Surviving replica did not meet the baseline SLO after the transition");
