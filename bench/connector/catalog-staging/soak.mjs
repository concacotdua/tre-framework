import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { appendFileSync, mkdtempSync, readFileSync } from "node:fs";

import { clockMs, inFlightLimit, maxScheduleLagMs, traceLimit, traceSlowMs, waitUntil } from "./arrival-lane.mjs";
export { waitForCapacity } from "./arrival-lane.mjs";

const windowSeconds = 30;
const laneCount = 2;

const peakRssLimitMiB = 16;

const round = (value) => +value.toFixed(3);

function millisecondHistogram() {
  const counts = new Uint32Array(10001);
  let observations = 0;
  return {
    record(ms) {
      counts[Math.min(Math.ceil(ms), counts.length - 1)]++;
      observations++;
    },
    p99() {
      if (!observations) return null;
      const target = Math.ceil(observations * .99);
      let cumulative = 0;
      return counts.findIndex((count) => (cumulative += count) >= target);
    },
  };
}

// The first ten fields are the original acceptance counters. Additional
// counters are diagnostic only; missing/unsupported counters remain null.
export function decodeProcessMetrics(line) {
  const [pid, startTicks, rss, peak, fd, cpuNs, uptime, userTicks, kernelTicks, clockTicks,
    runQueueWaitNs, throttledUs, groupPressureUs, vmPressureUs] = line.trim().split(/\s+/).map(Number);
  if (!(pid > 0 && startTicks > 0 && rss > 0 && peak >= rss && fd > 0 && cpuNs > 0 && uptime > 0 &&
    userTicks >= 0 && kernelTicks >= 0 && clockTicks > 0)) return null;
  const optional = value => Number.isFinite(value) && value >= 0 ? value : null;
  return { pid, startTicks, rssMiB: round(rss / 1024), peakMiB: round(peak / 1024), fd, cpuNs, uptime,
    cpuUserNs: userTicks * 1e9 / clockTicks, cpuKernelNs: kernelTicks * 1e9 / clockTicks,
    runQueueWaitNs: optional(runQueueWaitNs), throttledUs: optional(throttledUs),
    groupPressureUs: optional(groupPressureUs), vmPressureUs: optional(vmPressureUs) };
}

function snapshot(replicas) {
  return Object.fromEntries(replicas.map(name => {
    try { return [name, decodeProcessMetrics(readFileSync(`/control/metrics-${name}`, "utf8"))]; }
    catch (error) { if (error.code !== "ENOENT") throw error; }
    return [name, null];
  }));
}

function optionalCounter(path, pattern) {
  try {
    const value = Number(readFileSync(path, "utf8").match(pattern)?.[1]);
    return Number.isFinite(value) && value >= 0 ? value : null;
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "EACCES" || error.code === "EPERM") return null;
    throw error;
  }
}

function generatorSchedule() {
  return {
    runQueueWaitNs: optionalCounter("/proc/self/schedstat", /^\d+ (\d+) /),
    throttledUs: optionalCounter("/sys/fs/cgroup/cpu.stat", /^throttled_usec (\d+)$/m),
    groupPressureUs: optionalCounter("/sys/fs/cgroup/cpu.pressure", /^some .* total=(\d+)$/m),
    vmPressureUs: optionalCounter("/proc/pressure/cpu", /^some .* total=(\d+)$/m),
  };
}

export function deltaDiagnostics(before, after) {
  return Object.fromEntries(["runQueueWaitNs", "throttledUs", "groupPressureUs", "vmPressureUs"].map(field => {
    const a = before?.[field], b = after?.[field];
    return [field, Number.isFinite(a) && Number.isFinite(b) && b >= a ? b - a : null];
  }));
}

function startLane() {
  const worker = new Worker(new URL("./arrival-worker.mjs", import.meta.url));
  const queue = [];
  let receive;
  let failure;
  const fail = error => {
    failure = error;
    receive?.(null, error);
  };
  worker.addEventListener("error", event => fail(event.error ?? Error(event.message)));
  worker.addEventListener("message", ({ data }) => {
    if (data.error) fail(Error(data.error));
    else if (receive) receive(data);
    else queue.push(data);
  });
  function next() {
    if (failure) return Promise.reject(failure);
    if (queue.length) return Promise.resolve(queue.shift());
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => fail(Error("arrival lane did not produce a window")), 6500);
      receive = (value, error) => {
        clearTimeout(timer);
        receive = undefined;
        if (error) reject(error);
        else resolve(value);
      };
    });
  }
  return { next, start: work => worker.postMessage(work), close: () => worker.terminate() };
}

export async function runSoak(args) {
  const before = clockMs();
  const measuring = Array.from({ length: laneCount }, startLane);
  try {
    const ready = await Promise.all(measuring.map(lane => lane.next()));
    assert.ok(ready.every(({ ready }) => ready >= before - 10 && ready <= clockMs() + 10),
      "arrival workers must share the same monotonic clock");
    await measureSoak(args, measuring);
  } finally {
    measuring.forEach(lane => lane.close());
  }
}

async function measureSoak({ artifacts, durationSeconds, replicas, slo, profile }, measuring) {
  const rate = slo.arrivalsPerSecond;
  assert.ok(Number.isInteger(durationSeconds) && durationSeconds >= windowSeconds && durationSeconds <= 86400 &&
    durationSeconds % windowSeconds === 0, "Soak duration must be 30 to 86400 seconds, divisible by 30");
  const output = mkdtempSync("/results/soak.");
  const record = (type, fields) => {
    const line = JSON.stringify({ type, utc: new Date().toISOString(), ...fields });
    appendFileSync(`${output}/verification.jsonl`, `${line}\n`);
    console.log(line);
  };
  const initial = snapshot(replicas);
  assert.ok(replicas.every((name) => initial[name]), "Missing replica process counters at startup");
  const start = clockMs() + 100;
  const startWall = Date.now() + 100;
  const traceRun = randomBytes(6).toString("hex");
  const windows = durationSeconds / windowSeconds;
  const attempts = rate * windowSeconds;
  const total = { requests: 0, sent: 0, dropped: 0, errors: 0, badWindows: 0,
    worstP99Ms: 0, worstCpuUsPerGet: 0, peakRssMiB: 0 };
  const replicaTotals = Object.fromEntries(replicas.map((name) => [name, 0]));
  const sourceDigest = (url) => createHash("sha256").update(readFileSync(url)).digest("hex");
  const generator = {
    soakSha256: sourceDigest(new URL(import.meta.url)),
    verifySha256: sourceDigest(new URL("./verify.mjs", import.meta.url)),
    arrivalSha256: sourceDigest(new URL("./arrival-lane.mjs", import.meta.url)),
    workerSha256: sourceDigest(new URL("./arrival-worker.mjs", import.meta.url)),
    requestSha256: sourceDigest(new URL("./request.mjs", import.meta.url)),
    lanes: laneCount,
    laneInFlightLimit: inFlightLimit / laneCount,
    inFlightLimit,
    maxScheduleLagMs,
    traceLimit, traceSlowMs, traceClockMode: "window-wall-offset",
  };
  record("soak-start", { output, artifacts, durationSeconds, rate, expectedWindows: windows, profile,
    trace: { run: traceRun, startMs: round(start), clockOffsetMs: round(startWall - start) },
    expectedEnd: new Date(startWall + durationSeconds * 1000).toISOString(), initial, generator,
    ingressConfigSha256: sourceDigest(profile ? new URL("file:///stage/tls/haproxy-preview.cfg") :
      new URL("./haproxy.cfg", import.meta.url)),
    topology: { ingress: "HAProxy TLS", arch: process.arch, driver: "epoll", replicas: replicas.length, databaseConnectionsPerWorker: 1 } });
  measuring.forEach((lane, ordinal) => lane.start({
    lane: ordinal, lanes: laneCount, windows, scheduledPerWindow: attempts,
    windowMs: windowSeconds * 1000, rate, start, traceRun,
  }));
  let before = initial;
  let generatorBefore = generatorSchedule();
  for (let index = 0; index < windows; index++) {
    const offset = index * windowSeconds;
    const end = start + (offset + windowSeconds) * 1000;
    await waitUntil(end);
    const after = snapshot(replicas);
    const generatorAfter = generatorSchedule();
    const laneRows = await Promise.all(measuring.map(lane => lane.next()));
    const latency = [];
    const launchLag = millisecondHistogram();
    const responseTime = millisecondHistogram();
    const byReplica = Object.fromEntries(replicas.map(name => [name, 0]));
    const statuses = {};
    const drops = { inFlight: 0, deadline: 0 };
    const laneMetrics = [];
    let errors = 0;
    let longestScheduleLagMs = 0;
    let peakInFlight = 0;
    let capacityWaits = 0;
    let capacityWaitMs = 0;
    for (const [ordinal, row] of laneRows.entries()) {
      const sent = row.latency.length;
      const laneDropped = row.drops.inFlight + row.drops.deadline;
      assert.equal(row.index, index);
      assert.equal(row.lane, ordinal);
      assert.equal(row.requests, attempts / laneCount);
      assert.equal(sent + laneDropped, row.requests);
      assert.equal(row.launch.length, sent);
      assert.equal(row.response.length, sent);
      assert.ok(row.peakInFlight <= inFlightLimit / laneCount);
      latency.push(...row.latency);
      row.launch.forEach(ms => launchLag.record(ms));
      row.response.forEach(ms => responseTime.record(ms));
      for (const name of replicas) byReplica[name] += row.byReplica[name];
      for (const [status, count] of Object.entries(row.statuses)) {
        statuses[status] = (statuses[status] ?? 0) + count;
      }
      drops.inFlight += row.drops.inFlight;
      drops.deadline += row.drops.deadline;
      errors += row.errors;
      longestScheduleLagMs = Math.max(longestScheduleLagMs, row.longestScheduleLagMs);
      peakInFlight += row.peakInFlight;
      capacityWaits += row.capacityWaits;
      capacityWaitMs += row.capacityWaitMs;
      laneMetrics.push({ lane: ordinal, requests: row.requests, sent, dropped: laneDropped, errors: row.errors,
        peakInFlight: row.peakInFlight });
    }
    const dropped = drops.inFlight + drops.deadline;
    latency.sort((a, b) => a - b);
    const percentile = (fraction) => latency.length ? round(latency[Math.ceil(latency.length * fraction) - 1]) : null;
    const sent = attempts - dropped;
    const p95Ms = percentile(.95);
    const p99Ms = percentile(.99);
    const continuous = Math.abs(Date.now() - startWall - (clockMs() - start)) < maxScheduleLagMs &&
      longestScheduleLagMs < maxScheduleLagMs;
    const sameProcesses = replicas.every((name) => after[name]?.startTicks === initial[name].startTicks && before[name]);
    const cpuPerGet = (field) => sameProcesses && sent > 0 && replicas.every((name) =>
      after[name].uptime > before[name].uptime && after[name][field] >= before[name][field])
      ? round(replicas.reduce((totalCpu, name) => totalCpu + (after[name][field] - before[name][field]) /
        (after[name].uptime - before[name].uptime), 0) / (sent / windowSeconds) / 1000) : null;
    // schedstat keeps the original gate. Linux process ticks split that work
    // between user-space and kernel execution, at the host's CLK_TCK resolution.
    const cpuUsPerGet = cpuPerGet("cpuNs");
    const cpuUserUsPerGet = cpuPerGet("cpuUserNs");
    const cpuKernelUsPerGet = cpuPerGet("cpuKernelNs");
    const checks = {
      continuous,
      offeredLoad: sent / attempts >= slo.minAchievedRateFraction,
      errors: (dropped + errors) / attempts <= slo.maxErrorFraction,
      latency: p95Ms !== null && p95Ms <= slo.maxP95Ms && p99Ms <= slo.maxP99Ms,
      bothReplicas: replicas.every((name) => byReplica[name] > 0),
      sameProcesses,
      memory: replicas.every((name) => after[name]?.peakMiB <= Math.min(peakRssLimitMiB, slo.maxAppPeakRssMiB)),
      cpu: cpuUsPerGet !== null && cpuUsPerGet <= slo.maxAppCpuUsPerRequest,
    };
    const pass = Object.values(checks).every(Boolean);
    total.requests += attempts;
    total.sent += sent;
    total.dropped += dropped;
    total.errors += errors;
    total.badWindows += Number(!pass);
    total.worstP99Ms = Math.max(total.worstP99Ms, p99Ms ?? 0);
    total.worstCpuUsPerGet = Math.max(total.worstCpuUsPerGet, cpuUsPerGet ?? 0);
    for (const name of replicas) {
      total.peakRssMiB = Math.max(total.peakRssMiB, after[name]?.peakMiB ?? 0);
      replicaTotals[name] += byReplica[name];
    }
    record("soak-window", { window: index + 1, offset, requests: attempts, sent, dropped, errors, p95Ms, p99Ms,
      launchLagP99Ms: launchLag.p99(), responseP99Ms: responseTime.p99(), drops, laneMetrics,
      trace: laneRows.map(row => row.trace), traceClockOffsetMs: round(Date.now() - clockMs()),
      peakInFlight, capacityWaits, capacityWaitMs: round(capacityWaitMs),
      longestScheduleLagMs: round(longestScheduleLagMs), cpuUsPerGet, cpuUserUsPerGet, cpuKernelUsPerGet,
      byReplica, statuses, ram: after,
      cpuDiagnostics: { generator: deltaDiagnostics(generatorBefore, generatorAfter),
        replicas: Object.fromEntries(replicas.map(name => [name,
          sameProcesses ? deltaDiagnostics(before[name], after[name]) : deltaDiagnostics(null, null)])) },
      checks, pass });
    before = after;
    generatorBefore = generatorAfter;
  }
  const finalDrift = Object.fromEntries(replicas.map((name) => [name, before[name] ? {
    rssMiB: round(before[name].rssMiB - initial[name].rssMiB), fd: before[name].fd - initial[name].fd,
  } : null]));
  const driftPass = replicas.every((name) => finalDrift[name] && finalDrift[name].rssMiB <= 2 && finalDrift[name].fd <= 4);
  const pass = total.badWindows === 0 && driftPass && total.requests === rate * durationSeconds;
  record("soak-complete", { pass, durationSeconds, elapsedSeconds: round((clockMs() - start) / 1000),
    windows, ...total, replicaTotals, finalDrift, driftPass });
  assert.ok(pass, "Soak SLO or final resource drift gate failed");
}
