import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";

const [address, target, screen, repeat, serverPid] = process.argv.slice(2);
const base = new URL(address);
const operations = Number(process.env.TRE_NOTES_BENCH_COUNT ?? 3000);
const rate = Number(process.env.TRE_NOTES_BENCH_RATE ?? 1500);
const document = target === "document";
const cart = screen === "cart";
const patchType = cart ? "application/vnd.tre.regions+html; charset=utf-8" : "application/vnd.tre.region+html; charset=utf-8";
const headers = { "accept-encoding": "identity", origin: base.origin };
assert.ok(["tre", "direct", "document"].includes(target));
assert.ok(["list", "detail", "cart"].includes(screen));
assert.ok(Number.isSafeInteger(operations) && operations >= 100);
assert.ok(Number.isSafeInteger(rate) && rate > 0);
if (!document) headers["x-tre-partial"] = "1";

function processStats() {
  const root = `/proc/${serverPid}`;
  const tasks = readdirSync(`${root}/task`).sort();
  const nanos = tasks.reduce((sum, id) => {
    const schedstat = readFileSync(`${root}/task/${id}/schedstat`, "utf8");
    return sum + Number(schedstat.split(" ")[0]);
  }, 0);
  const memory = readFileSync(`${root}/status`, "utf8");
  const hwm = Number(memory.match(/^VmHWM:\s+(\d+) kB/m)?.[1]);
  assert.ok(nanos > 0 && hwm > 0, "process CPU and high-water RSS must be available");
  return { tasks, nanos, hwm };
}

async function readQueries() {
  const response = await fetch(new URL("/_bench/queries", base));
  assert.equal(response.status, 200);
  return response.json();
}

async function loadRows() {
  if (cart) {
    return Promise.all(Array.from({ length: 30 }, async (_, index) => {
      const cartId = String(index + 1);
      const path = `/carts/${cartId}`;
      const response = await fetch(new URL(path, base), { headers });
      assert.equal(response.status, 200);
      const html = await response.text();
      const [, lineRevision] = html.match(/data-tre-region="cart-line" data-tre-key="1" data-tre-revision="(\d+)"/);
      const [, cartRevision] = html.match(/data-tre-region="cart-summary" data-tre-key="\d+" data-tre-revision="(\d+)"/);
      return { id: "1", cartId, path, revision: BigInt(lineRevision), cartRevision: BigInt(cartRevision) };
    }));
  }
  const initial = await fetch(new URL("/notes", base), { headers });
  assert.equal(initial.status, 200);
  return Array.from((await initial.text()).matchAll(/data-tre-region="note-row" data-tre-key="(\d+)" data-tre-revision="(\d+)"/g),
    ([, id, revision]) => ({ id, revision: BigInt(revision), path: screen === "list" ? "/notes" : `/notes/${id}` }));
}

const rows = await loadRows();
assert.equal(rows.length, 30);

async function save(row, sequence, verify = false) {
  const title = `Benchmark note ${String(sequence).padStart(7, "0")}`;
  const quantity = String(sequence % 9 + 1);
  const revision = String(row.revision);
  const body = new URLSearchParams(cart ? { item: row.id, revision, quantity } : { id: row.id, revision, title });
  const url = new URL(row.path, base);
  const response = await fetch(url, {
    method: "POST", headers, body, redirect: "manual", signal: AbortSignal.timeout(5000),
  });
  let payload = await response.arrayBuffer();
  let bytes = payload.byteLength;
  let updated = response;
  if (document) {
    assert.equal(response.status, 303);
    assert.equal(response.headers.get("location"), row.path);
    updated = await fetch(url, { headers, redirect: "manual", signal: AbortSignal.timeout(5000) });
    payload = await updated.arrayBuffer();
    bytes += payload.byteLength;
    assert.match(updated.headers.get("content-type"), /^text\/html/);
  } else {
    assert.equal(response.headers.get("content-type"), patchType);
  }
  assert.equal(updated.status, 200);
  assert.ok(bytes > 0);
  if (cart) row.revision = ++row.cartRevision;
  else row.revision++;
  if (verify) {
    const html = new TextDecoder().decode(payload);
    const region = cart ? "cart-line" : screen === "list" ? "note-row" : "note-detail";
    assert.ok(html.includes(`data-tre-region="${region}" data-tre-key="${row.id}" data-tre-revision="${row.revision}"`));
    if (cart) {
      assert.ok(html.includes(`data-tre-region="cart-summary" data-tre-key="${row.cartId}" data-tre-revision="${row.revision}"`));
      assert.ok(html.includes(`name="quantity" min="1" max="9" required value="${quantity}"`));
    } else {
      assert.ok(html.includes(`name="title" required maxlength="80" value="${title}"`));
    }
    return createHash("sha256").update(html.replaceAll(String(row.revision), "<revision>")).digest("hex");
  }
  return bytes;
}

// Use the same worker-local prepared statements and warmed row cardinality in each trial.
for (let lap = 0; lap < 3; lap++) {
  await Promise.all(rows.map((row) => save(row, lap)));
}
const probe = await save(rows.at(-1), 7777777, true);
const patchProbeSha256 = document ? null : probe;

const queriesBefore = await readQueries();
const before = processStats();
const startedAt = performance.now() + 10;
const httpLatencies = [];
const scheduledLatencies = [];
let totalBytes = 0;
let peakStartLagMs = 0;

await Promise.all(rows.map(async (row, lane) => {
  for (let index = lane; index < operations; index += rows.length) {
    const due = startedAt + index * 1000 / rate;
    let delay = due - performance.now();
    while (delay > 0) {
      await Bun.sleep(Math.ceil(delay));
      delay = due - performance.now();
    }
    const start = performance.now();
    peakStartLagMs = Math.max(peakStartLagMs, start - due);
    const bytes = await save(row, index);
    const finishedAt = performance.now();
    totalBytes += bytes;
    httpLatencies.push(finishedAt - start);
    scheduledLatencies.push(finishedAt - due);
  }
}));

const elapsedMs = performance.now() - startedAt;
const after = processStats();
const queriesAfter = await readQueries();
const selects = queriesAfter.selects - queriesBefore.selects;
const updates = queriesAfter.updates - queriesBefore.updates;
assert.deepEqual(before.tasks, after.tasks, "server task set changed in the timed window");
assert.equal(httpLatencies.length, operations);
assert.equal(updates, operations);
assert.equal(selects, document ? operations : 0);
assert.ok(elapsedMs <= operations * 1000 / rate * 1.1, "client missed the target rate");

const round = (value) => Number(value.toFixed(3));
httpLatencies.sort((a, b) => a - b);
scheduledLatencies.sort((a, b) => a - b);
const percentile = (values, q) => round(values[Math.ceil(values.length * q) - 1]);
console.log(JSON.stringify({
  driver: process.env.GIONG_DRIVER, target, screen, repeat: Number(repeat), operations, targetRate: rate,
  actualRate: round(operations * 1000 / elapsedMs), selects, updates,
  patchProbeSha256,
  bodyBytesPerSave: round(totalBytes / operations),
  serverCpuUsPerSave: round((after.nanos - before.nanos) / operations / 1000),
  peakServerRssKiB: after.hwm,
  httpP50Ms: percentile(httpLatencies, .50), httpP95Ms: percentile(httpLatencies, .95),
  httpP99Ms: percentile(httpLatencies, .99), scheduledP95Ms: percentile(scheduledLatencies, .95),
  peakStartLagMs: round(peakStartLagMs),
}));
