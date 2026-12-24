import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";

const [address, mode, repeat, pid] = process.argv.slice(2);
const base = new URL(address);
const operations = Number(process.env.TRE_CATALOG_READS ?? 3600);
const rate = Number(process.env.TRE_CATALOG_RATE ?? 1200);
assert.ok(Number.isSafeInteger(operations) && operations >= 100 && Number.isSafeInteger(rate) && rate > 0);
assert.ok(["cache", "direct"].includes(mode));
const paths = ["/catalog", ...Array.from({ length: 12 }, (_, id) => `/products/${id + 1}`)];
const headers = { "accept-encoding": "identity" };

async function read(path) {
  const response = await fetch(new URL(path, base), { headers, signal: AbortSignal.timeout(5000) });
  assert.equal(response.status, 200);
  return response.text();
}

function processStats() {
  const proc = `/proc/${pid}`;
  const tasks = readdirSync(`${proc}/task`).sort();
  const nanos = tasks.reduce((sum, id) => sum + Number(readFileSync(`${proc}/task/${id}/schedstat`, "utf8").split(" ")[0]), 0);
  const hwm = Number(readFileSync(`${proc}/status`, "utf8").match(/^VmHWM:\s+(\d+) kB/m)?.[1]);
  assert.ok(nanos > 0 && hwm > 0);
  return { tasks, nanos, hwm };
}

let expected;
for (let lap = 0; lap < 3; lap++) {
  expected = await Promise.all(paths.map(read));
}
const bodySha256 = createHash("sha256").update(JSON.stringify(expected)).digest("hex");
const countsBefore = JSON.parse(await read("/_bench/catalog"));
const before = processStats();
const started = performance.now() + 10;
const latencies = [];
const requestTimes = [];
let bytes = 0;
const lanes = paths.length * 3;
await Promise.all(Array.from({ length: lanes }, async (_, lane) => {
  for (let index = lane; index < operations; index += lanes) {
    const due = started + index * 1000 / rate;
    let delay = due - performance.now();
    while (delay > 0) {
      await Bun.sleep(Math.ceil(delay));
      delay = due - performance.now();
    }
    const route = index % paths.length;
    const sent = performance.now();
    const body = await read(paths[route]);
    const done = performance.now();
    assert.equal(body, expected[route]);
    bytes += Buffer.byteLength(body);
    latencies.push(done - due);
    requestTimes.push(done - sent);
  }
}));
const elapsed = performance.now() - started;
const after = processStats();
const countsAfter = JSON.parse(await read("/_bench/catalog"));
const reads = countsAfter.reads - countsBefore.reads;
const renders = countsAfter.renders - countsBefore.renders;
assert.deepEqual(before.tasks, after.tasks);
assert.equal(latencies.length, operations);
assert.ok(elapsed <= operations * 1000 / rate * 1.1, "Load generator missed the target rate");
assert.equal(countsAfter.writes, countsBefore.writes);
assert.equal(reads, mode === "cache" ? 0 : operations);
assert.equal(renders, reads);

const round = (value) => +value.toFixed(3);
const p95 = (values) => round(values.sort((a, b) => a - b)[Math.ceil(values.length * .95) - 1]);
console.log(JSON.stringify({ type: "load", driver: process.env.GIONG_DRIVER, mode, repeat: +repeat, operations,
  targetRate: rate, actualRate: round(operations * 1000 / elapsed), reads, renders, bodySha256,
  bodyBytesPerRead: round(bytes / operations), appCpuUsPerRead: round((after.nanos - before.nanos) / operations / 1000),
  peakRssKiB: after.hwm, scheduledP95Ms: p95(latencies), requestP95Ms: p95(requestTimes) }));
