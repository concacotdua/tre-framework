import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const [app, mcp, routes] = process.argv.slice(2);
const token = process.env.TRE_MCP_TOKEN;
assert.ok(app && mcp && routes && token, "Usage: TRE_MCP_TOKEN=… node scripts/verify-dev-trace.mjs <app-url> <mcp-url> <routes-dir>");
const origin = new URL(app).origin;
const endpoint = new URL("/mcp", mcp);
const tool = "tre_dev_request_trace";
const notes = new URL("/notes", origin);
const capture = new URL("/_tre/dev-trace", origin);
const status = new URL("/_tre/dev-status", origin);
const expected = async (file, handler) => {
  const source = await readFile(resolve(routes, file), "utf8");
  const lines = source.split(/\r?\n/);
  const line = lines.findIndex((text) => text.startsWith(`export async function ${handler}(`));
  assert.ok(line >= 0, `Missing fixture handler ${file}:${handler}`);
  return { file, line: line + 1, column: lines[line].indexOf(` ${handler}(`) + 2 };
};

let id = 0;
function rpc(method, params = {}, accessToken = token) {
  const headers = { "content-type": "application/json" };
  if (accessToken) headers.authorization = `Bearer ${accessToken}`;
  return fetch(endpoint, {
    method: "POST",
    headers,
    body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params }),
    signal: AbortSignal.timeout(3000),
  });
}

async function call(method, params) {
  const response = await rpc(method, params);
  assert.equal(response.status, 200);
  const envelope = await response.json();
  assert.ok(!envelope.error, JSON.stringify(envelope.error));
  return envelope.result;
}

async function startCapture() {
  const response = await fetch(capture, { method: "POST", headers: { origin } });
  assert.equal(response.status, 202);
}

async function completedCapture() {
  const end = performance.now() + 8000;
  while (performance.now() < end) {
    const queried = performance.now();
    const result = await call("tools/call", { name: tool });
    assert.equal(result.isError, false);
    const trace = result.structuredContent;
    if (trace.state === "ready") return { trace, mcpReadMs: performance.now() - queried };
    assert.equal(trace.state, "recording");
    await pause(50);
  }
  assert.fail("The request capture did not finish within eight seconds");
}

const listed = await call("tools/list");
assert.ok(listed.tools.some(({ name }) => name === tool));
assert.equal((await rpc("tools/list", {}, "")).status, 401);
assert.equal((await fetch(capture, { method: "POST" })).status, 403);
const build = await (await fetch(status)).json();
const postSource = await expected("notes/index.tsx", "post");
const detailSource = await expected("notes/[id].tsx", "get");
const proofs = [];
const persisted = [];
const label = `Trace proof ${Date.now()}`;

for (let index = 0; index < 30; index++) {
  const write = index < 20;
  const slow = index === 0 && process.env.TRE_TRACE_EXPECT_SLOW === "1";
  const title = write ? (slow ? "Trace fixture: slow write" : `${label} #${index + 1}`) : persisted[index - 20].title;
  const body = write ? `Note body for trace sample ${index + 1}` : persisted[index - 20].body;
  const url = write ? notes : new URL(persisted[index - 20].path, origin);
  const expectedSource = write ? postSource : detailSource;
  const route = write ? "POST /notes" : "GET /notes/{id}";
  const expectedStatus = write ? 303 : 200;
  await startCapture();
  const response = await fetch(url, write ? {
    method: "POST",
    redirect: "manual",
    headers: { origin },
    body: new URLSearchParams({ title, body }),
  } : {});
  assert.equal(response.status, expectedStatus);
  const responseBody = await response.text();
  if (!write) {
    assert.ok(responseBody.includes(title), "Dynamic route did not render the saved note title");
    assert.ok(responseBody.includes(body), "Dynamic route did not render the saved note body");
  }

  const { trace, mcpReadMs } = await completedCapture();
  assert.equal(trace.abandoned, 0);
  assert.equal(trace.completed, 1);
  assert.equal(trace.requests.length, 1);
  const [request] = trace.requests;
  assert.equal(request.route, route);
  assert.equal(request.status, expectedStatus);
  const { file, line, column } = request.source;
  assert.deepEqual({ file, line, column }, expectedSource);
  if (slow) assert.ok(request.query_us >= 100_000, "The injected delay was not attributed to the database phase");
  const indicator = await (await fetch(status)).json();
  assert.deepEqual(indicator.trace, trace);

  if (write) {
    // Look the inserted note up after the capture so each window has exactly one request.
    const html = await (await fetch(notes)).text();
    const link = Array.from(html.matchAll(/<a href="(\/notes\/\d+)"[^>]*>(.*?)<\/a>/gs))
      .find(([, , text]) => text.includes(`>${title}</span>`));
    assert.ok(link, `Note absent after write: ${title}`);
    persisted.push({ title, body, path: link[1] });
  }
  proofs.push({ index: index + 1, route, status: request.status, file, line, column,
    queryUs: request.query_us, totalUs: request.total_us, mcpReadMs, slowFixture: slow });
  console.error(`[${index + 1}/30] ${route} → ${file}:${line}:${column}`);
}

const times = proofs.map(({ mcpReadMs }) => mcpReadMs).sort((a, b) => a - b);
const percentile = (p) => Number(times[Math.ceil(p * times.length) - 1].toFixed(2));
console.log(JSON.stringify({
  pass: true,
  matched: proofs.length,
  expected: 30,
  driver: build.driver,
  mcpReadMs: { p50: percentile(.50), p95: percentile(.95) },
  proofs,
}, null, 2));
