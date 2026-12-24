import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const windowSeconds = 30;
const maxInFlight = 32;
const round = (value) => +value.toFixed(3);

export function stats(pid) {
  const proc = `/proc/${pid}`;
  const status = readFileSync(`${proc}/status`, "utf8");
  const stat = readFileSync(`${proc}/stat`, "utf8");
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  const tasks = readdirSync(`${proc}/task`).sort();
  const nanos = tasks.reduce((total, task) => {
    return total + Number(readFileSync(`${proc}/task/${task}/schedstat`, "utf8").split(" ")[0]);
  }, 0);
  const rss = Number(status.match(/^VmRSS:\s+(\d+) kB/m)?.[1]) / 1024;
  const peakRss = Number(status.match(/^VmHWM:\s+(\d+) kB/m)?.[1]) / 1024;
  const fds = readdirSync(`${proc}/fd`).length;
  const start = fields[19];
  assert.ok(Number.isFinite(nanos) && rss > 0 && peakRss > 0 && start, "Incomplete process counters");
  return { nanos, rss, peakRss, fds, start, tasks, generatorRss: process.memoryUsage().rss / 1048576 };
}

function quantile(values, q) {
  if (values.length === 0) return null;
  values.sort((a, b) => a - b);
  return round(values[Math.ceil(values.length * q) - 1]);
}

async function waitUntil(due) {
  for (let remaining = due - performance.now(); remaining > 0; remaining = due - performance.now()) {
    await Bun.sleep(Math.ceil(remaining));
  }
}

export async function soak({ config, driver, durationSeconds, pid, read }) {
  assert.ok(Number.isInteger(config.arrivalsPerSecond) && config.arrivalsPerSecond > 0);
  const write = (type, metrics) => console.log(JSON.stringify({ type, driver, utc: new Date().toISOString(), ...metrics }));
  const initial = stats(pid);
  const rate = config.arrivalsPerSecond;
  const started = performance.now() + 50;
  const expectedWindows = Math.ceil(durationSeconds / windowSeconds);
  const total = { attempts: 0, sent: 0, failures: 0, badWindows: 0, maxP99Ms: 0, maxCpuUs: 0,
    maxRssMiB: initial.peakRss, minFds: initial.fds, maxFds: initial.fds, finalFds: initial.fds };
  write("soak-start", { pid: Number(pid), durationSeconds, rate, expectedWindows, initial });
  let before = initial;
  for (let offset = 0; offset < durationSeconds; offset += windowSeconds) {
    const seconds = Math.min(windowSeconds, durationSeconds - offset);
    const attempts = seconds * rate;
    const windowStart = started + offset * 1000;
    const windowEnd = windowStart + seconds * 1000;
    const scheduled = [], service = [], delay = [], pending = new Set();
    let sent = 0, dropped = 0, errors = 0;
    const examples = new Set();
    for (let index = 0; index < attempts; index++) {
      const due = windowStart + index * 1000 / rate;
      await waitUntil(due);
      const launch = performance.now();
      if (launch >= windowEnd || pending.size >= maxInFlight) {
        dropped++;
        continue;
      }
      sent++;
      delay.push(launch - due);
      const request = (async () => {
        try { await read(offset * rate + index); }
        catch (error) {
          errors++;
          if (examples.size < 3) examples.add(String(error));
        }
        const completed = performance.now();
        scheduled.push(completed - due);
        service.push(completed - launch);
      })();
      pending.add(request);
      void request.then(() => pending.delete(request));
    }
    await Promise.all(pending);
    await waitUntil(windowEnd);

    const after = stats(pid);
    const p95Ms = quantile(scheduled, .95);
    const p99Ms = quantile(scheduled, .99);
    const cpuUs = sent > 0 ? round((after.nanos - before.nanos) / sent / 1000) : null;
    const checks = {
      offeredLoad: sent / seconds >= rate * config.minAchievedRateFraction,
      errors: (errors + dropped) / attempts <= config.maxErrorFraction,
      latency: p95Ms !== null && p95Ms <= config.maxP95Ms && p99Ms <= config.maxP99Ms,
      appCpu: cpuUs !== null && cpuUs >= 0 && cpuUs <= config.maxAppCpuUsPerRequest,
      appRss: after.peakRss <= config.maxAppPeakRssMiB && after.rss <= config.maxAppPeakRssMiB,
      sameProcess: after.start === initial.start && after.tasks.join(",") === initial.tasks.join(","),
    };
    const pass = Object.values(checks).every(Boolean);
    const failures = errors + dropped;
    write("soak-window", { offsetSeconds: offset, seconds, attempts, sent, dropped, errors, pass, checks,
      p95Ms, p99Ms, serverP99Ms: quantile(service, .99), sendDelayP99Ms: quantile(delay, .99), cpuUs,
      rssMiB: round(after.rss), peakRssMiB: round(after.peakRss), fds: after.fds,
      generatorRssMiB: round(after.generatorRss), errorExamples: [...examples] });
    total.attempts += attempts;
    total.sent += sent;
    total.failures += failures;
    total.badWindows += Number(!pass);
    total.maxP99Ms = Math.max(total.maxP99Ms, p99Ms ?? 0);
    total.maxCpuUs = Math.max(total.maxCpuUs, cpuUs ?? 0);
    total.maxRssMiB = Math.max(total.maxRssMiB, after.peakRss, after.rss);
    total.minFds = Math.min(total.minFds, after.fds);
    total.maxFds = Math.max(total.maxFds, after.fds);
    total.finalFds = after.fds;
    before = after;
    if ((offset + seconds) % 3600 === 0) {
      write("soak-checkpoint", { elapsedSeconds: offset + seconds, windows: (offset + seconds) / windowSeconds, ...total });
    }
  }
  const pass = total.badWindows === 0 && total.attempts === rate * durationSeconds;
  write("soak-complete", { pass, durationSeconds, elapsedSeconds: round((performance.now() - started) / 1000),
    expectedWindows, initialRssMiB: round(initial.rss), finalRssMiB: round(before.rss), ...total });
  assert.ok(pass, `Soak failed in ${total.badWindows} SLO windows`);
}
