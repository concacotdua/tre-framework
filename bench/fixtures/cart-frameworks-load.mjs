import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { Agent, request } from "node:http";
import { performance } from "node:perf_hooks";

const [target, address, protocolPath, serverPid, repeatText, rateText, durationText] = process.argv.slice(2);
const base = new URL(address);
const spec = JSON.parse(readFileSync(protocolPath, "utf8"));
const rate = Number(rateText);
const duration = Number(durationText);
const operations = rate * duration;
const lanes = 30;
const statsUrl = new URL(target === "tre" ? "/_bench/queries" : "/bench-queries", base);
const agent = new Agent({ keepAlive: true, maxSockets: 40 });
assert.ok(Number.isSafeInteger(operations) && operations >= lanes);

function processStats() {
  const root = `/proc/${serverPid}`;
  const tasks = readdirSync(`${root}/task`).sort();
  const nanos = tasks.reduce((sum, task) => {
    try { return sum + Number(readFileSync(`${root}/task/${task}/schedstat`, "utf8").split(" ")[0]); }
    catch (error) { if (error.code === "ENOENT") return sum; throw error; }
  }, 0);
  const stat = readFileSync(`${root}/stat`, "utf8");
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(/\s+/);
  const ticks = Number(fields[11]) + Number(fields[12]);
  const status = readFileSync(`${root}/status`, "utf8");
  const rss = Number(status.match(/^VmRSS:\s+(\d+) kB/m)?.[1]);
  const peak = Number(status.match(/^VmHWM:\s+(\d+) kB/m)?.[1]);
  assert.ok(nanos > 0 && rss > 0 && peak > 0);
  return { nanos, tasks, ticks, rss, peak };
}

const transforms = [
  (value) => value,
  (value) => encodeURIComponent(value),
  (value) => value.replaceAll("&", "\\u0026"),
];
const serialize = target === "tre" ? null : transforms.find((encode) => spec.body.includes(encode(spec.fields)));
assert.ok(target === "tre" || serialize, `Captured ${target} protocol did not carry the cart form string`);

const destinations = Array.from({ length: lanes }, (_, lane) => {
  const id = String(lane + 1);
  const path = spec.path.replace(`/carts/${spec.cart}`, `/carts/${id}`);
  const headers = { ...spec.headers, origin: base.origin, "sec-fetch-site": "same-origin", "accept-encoding": "gzip" };
  if (headers["next-router-state-tree"]) {
    headers["next-router-state-tree"] = encodeURIComponent(decodeURIComponent(headers["next-router-state-tree"])
      .replaceAll(JSON.stringify(spec.cart), JSON.stringify(id)));
  }
  return { id, url: new URL(path, base), headers };
});

function post(row, quantity) {
  const item = { item: "1", revision: String(row.revision), quantity: String(quantity) };
  const body = target === "tre"
    ? String(new URLSearchParams(item))
    : spec.body.replace(serialize(spec.fields), serialize(String(new URLSearchParams({ cart: row.id, ...item }))));
  return new Promise((resolve, reject) => {
    const req = request(row.url, { method: "POST", agent, headers: { ...row.headers, "content-length": Buffer.byteLength(body) } }, (res) => {
      let bytes = 0;
      res.on("data", (chunk) => { bytes += chunk.length; });
      res.on("error", reject);
      res.on("end", () => resolve({ status: res.statusCode, bytes, encoding: res.headers["content-encoding"] ?? "identity" }));
    });
    req.setTimeout(5000, () => req.destroy(new Error("save timeout")));
    req.on("error", reject);
    req.end(body);
  });
}

async function readCart(row) {
  const response = await fetch(new URL(`/carts/${row.id}`, base));
  assert.equal(response.status, 200);
  const html = await response.text();
  const [, lineRevision, price] = html.match(/data-tre-region="cart-line" data-tre-key="1" data-tre-revision="(\d+)"[^>]*>.*?<output>\$([\d.]+)<\/output>/s);
  const [, cartRevision, total] = html.match(/data-tre-region="cart-summary" data-tre-key="\d+" data-tre-revision="(\d+)"[^>]*>.*?<output>\$([\d.]+)<\/output>/s);
  return { lineRevision: BigInt(lineRevision), cartRevision: BigInt(cartRevision), lineCents: Math.round(Number(price) * 100), totalCents: Math.round(Number(total) * 100) };
}

async function readQueries() {
  const response = await fetch(statsUrl);
  assert.equal(response.status, 200);
  return response.json();
}

async function save(row, quantity) {
  const result = await post(row, quantity);
  assert.equal(result.status, 200);
  assert.ok(result.bytes > 0);
  row.revision = ++row.cartRevision;
  row.quantity = quantity;
  return result;
}

try {
  const rows = await Promise.all(destinations.map(async (row) => {
    const cart = await readCart(row);
    return { ...row, revision: cart.lineRevision, cartRevision: cart.cartRevision, otherCents: cart.totalCents - cart.lineCents };
  }));
  for (let i = 1; i <= 4; i++) await Promise.all(rows.map((row) => save(row, i)));

  const queriesBefore = await readQueries();
  const before = processStats();
  const begins = performance.now() + 10;
  const observed = [];
  const errors = [];
  const encodings = new Set();
  let bytes = 0;
  let maxStartLag = 0;

  await Promise.all(rows.map(async (row, lane) => {
    for (let index = lane; index < operations; index += lanes) {
      const due = begins + index * 1000 / rate;
      let remaining = due - performance.now();
      while (remaining > 0) {
        await Bun.sleep(Math.ceil(remaining));
        remaining = due - performance.now();
      }
      const started = performance.now();
      maxStartLag = Math.max(maxStartLag, started - due);
      try {
        const saved = await save(row, index % 9 + 1);
        observed.push(performance.now() - due);
        bytes += saved.bytes;
        encodings.add(saved.encoding);
      } catch (error) { errors.push(error.message); }
    }
  }));

  const elapsed = performance.now() - begins;
  const after = processStats();
  const queriesAfter = await readQueries();
  const updated = queriesAfter.updates - queriesBefore.updates;
  const selects = queriesAfter.selects - queriesBefore.selects;
  let mismatches = 0;
  for (const row of rows) {
    const actual = await readCart(row);
    if (actual.cartRevision !== row.cartRevision || actual.lineRevision !== row.revision ||
        actual.lineCents !== row.quantity * 1050 || actual.totalCents !== row.otherCents + actual.lineCents) mismatches++;
  }
  const taskSetStable = before.tasks.join() === after.tasks.join();
  const cpuNanos = taskSetStable && after.nanos >= before.nanos
    ? after.nanos - before.nanos : (after.ticks - before.ticks) / Number(process.env.TRE_BENCH_CLK_TCK) * 1e9;
  const round = (value) => Number.isFinite(value) ? Number(value.toFixed(3)) : null;
  observed.sort((a, b) => a - b);
  const percentile = (q) => round(observed[Math.ceil(observed.length * q) - 1]);
  console.log(JSON.stringify({
    target, repeat: Number(repeatText), rate, duration, operations, successes: observed.length, errors: errors.length,
    errorSample: errors[0], mismatches, updates: updated, selects, observedRate: round(observed.length * 1000 / elapsed),
    bodyBytes: round(bytes / observed.length), encodings: [...encodings], cpuUs: round(cpuNanos / observed.length / 1000),
    cpuSource: taskSetStable ? "thread-schedstat" : "process-stat", idleRssKiB: before.rss, peakRssKiB: after.peak,
    scheduledP50Ms: percentile(.5), scheduledP95Ms: percentile(.95), scheduledP99Ms: percentile(.99), maxStartLagMs: round(maxStartLag),
  }));
} finally { agent.destroy(); }
