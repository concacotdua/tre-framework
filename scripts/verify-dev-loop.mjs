import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const [app, mcp, routes] = process.argv.slice(2);
const token = process.env.TRE_MCP_TOKEN;
assert.ok(app && mcp && routes && token, "Usage: TRE_MCP_TOKEN=… node scripts/verify-dev-loop.mjs <app-url> <mcp-url> <disposable-starter-routes>");
const url = new URL("/", app);
const endpoint = new URL("/mcp", mcp);
const layout = join(routes, "layout.tsx");
const original = await readFile(layout, "utf8");
const opening = '<AppShell id="app-layout">';
const expectedLine = original.split("\n").findIndex((line) => line.includes(opening)) + 1;
assert.ok(expectedLine > 0, "Expected the scaffolded AppShell layout");
const broken = original.replace(opening, "<AppShell id={1}>");
let id = 0;

async function rpc(method, params, authenticated = true) {
  const headers = { "content-type": "application/json" };
  if (authenticated) headers.authorization = `Bearer ${token}`;
  return fetch(endpoint, {
    method: "POST",
    headers,
    body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params }),
    signal: AbortSignal.timeout(2000),
  });
}

async function buildStatus() {
  const res = await rpc("tools/call", { name: "tre_dev_build_status" });
  assert.equal(res.status, 200);
  const envelope = await res.json();
  assert.equal(envelope.result?.isError, false);
  return envelope.result.structuredContent;
}

async function nextAttempt(after) {
  const deadline = performance.now() + 4000;
  while (performance.now() < deadline) {
    const status = await buildStatus();
    if (status.attempt > after) return status;
    await pause(20);
  }
  assert.fail("MCP did not report the next compiler attempt");
}

async function home() {
  const response = await fetch(url, { signal: AbortSignal.timeout(3000) });
  assert.equal(response.status, 200);
  return response.text();
}

assert.equal((await rpc("tools/list", {}, false)).status, 401);
let active = await buildStatus();
assert.equal(active.errors, 0);
const samples = [];
try {
  for (let index = 1; index <= 10; index++) {
    const lastGood = await home();
    let started = performance.now();
    await writeFile(layout, broken);
    const failed = await nextAttempt(active.attempt);
    const editToErrorMs = performance.now() - started;
    assert.equal(failed.generation, active.generation);
    assert.ok(failed.errors > 0);
    const [diagnostic] = failed.diagnostics;
    assert.equal(diagnostic.code, "TRE-Q0104");
    assert.match(diagnostic.message, /incorrect type for prop/);
    assert.equal(diagnostic.source.file, "layout.tsx");
    assert.equal(diagnostic.source.line, expectedLine);
    assert.equal(await home(), lastGood);

    const marker = `Tre Dots build sample ${index}`;
    started = performance.now();
    await writeFile(layout, original.replace("<span>Tre Dots</span>", `<span>${marker}</span>`));
    const ready = await nextAttempt(failed.attempt);
    const editToReadyMs = performance.now() - started;
    assert.equal(ready.generation, active.generation + 1);
    assert.equal(ready.errors, 0);
    assert.ok((await home()).includes(marker));
    const indicator = await (await fetch(new URL("/_tre/dev-status", app))).json();
    assert.deepEqual(indicator.build, ready);
    samples.push({ index, editToErrorMs, editToReadyMs, compileMs: ready.duration_ms, source: `layout.tsx:${expectedLine}` });
    active = ready;
  }
} finally {
  await writeFile(layout, original);
}

function metrics(name) {
  const times = samples.map((row) => row[name]).sort((a, b) => a - b);
  const at = (p) => Number(times[Math.ceil(times.length * p) - 1].toFixed(2));
  return { p50: at(.50), p95: at(.95) };
}
console.log(JSON.stringify({ pass: true, samples, editToErrorMs: metrics("editToErrorMs"),
  editToReadyMs: metrics("editToReadyMs"), compileMs: metrics("compileMs") }, null, 2));
