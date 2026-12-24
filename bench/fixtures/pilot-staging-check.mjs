import assert from "node:assert/strict";
import http from "node:http";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { chromiumOptions, pilotFetch as fetch } from "./pilot-transport.mjs";

const [mode, target, controlSocket] = process.argv.slice(2);
const driver = process.env.GIONG_DRIVER;
const round = (value) => +value.toFixed(3);
const destination = "/modules/giong-web";
const heading = "Gióng Web";
const checklist = "Check readiness, set resource budgets and verify rollback before rollout.";
const endpoint = (path) => new URL(path, target).href;

function select(path) {
  return new Promise((resolve, reject) => {
    const request = http.request({ socketPath: controlSocket, method: "POST", path }, (response) => {
      response.resume();
      response.once("end", () => response.statusCode === 204 ? resolve() : reject(new Error(`Control returned ${response.statusCode}`)));
    });
    request.once("error", reject);
    request.setTimeout(2000, () => request.destroy(new Error("Control timed out")));
    request.end();
  });
}

function sendTraffic(rate = 200) {
  const outcomes = [];
  const pending = new Set();
  const started = performance.now();
  let running = true;
  const loop = (async () => {
    for (let index = 0; running; index++) {
      const delay = started + index * 1000 / rate - performance.now();
      if (delay > 0) await Bun.sleep(delay);
      if (!running) break;
      const sent = performance.now();
      const result = (async () => {
        try {
          const response = await fetch(endpoint(["/", "/", "/?q=postgresql", destination][index % 4]), {
            headers: { "accept-encoding": "gzip" }, signal: AbortSignal.timeout(2500),
          });
          const body = await response.text();
          const valid = response.status === 200 ? /Build on Gióng|When to use it/.test(body)
            : response.status === 503 && JSON.parse(body).code === "TRE-Q0304";
          outcomes.push({ index, sent, finished: performance.now(), valid, status: response.status,
            upstream: response.headers.get("x-pilot-upstream") });
        } catch { outcomes.push({ index, sent, finished: performance.now(), valid: false, status: 0 }); }
      })();
      pending.add(result);
      void result.then(() => pending.delete(result));
    }
  })();
  return { outcomes, async stop() { running = false; await loop; await Promise.all(pending); return outcomes; } };
}

async function rollout() {
  const previous = process.env.TRE_PILOT_PREVIOUS_KIND;
  const distinctAssets = process.env.TRE_PILOT_DISTINCT_ASSETS === "1";
  const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
  const { chromium } = require("playwright");
  const browser = await chromium.launch(chromiumOptions());
  let traffic;
  try {
    await select("/origin/current");
    traffic = sendTraffic();
    async function holdTab() {
      const context = await browser.newContext({ serviceWorkers: "block" });
      const page = await context.newPage();
      const pause = Promise.withResolvers();
      const seen = Promise.withResolvers();
      await page.route(/\/_tre\/releases\/[^/]+\/[^?]+\.js$/, async (route) => {
        seen.resolve();
        await pause.promise;
        await route.continue();
      });
      const response = await page.goto(endpoint(destination), { waitUntil: "commit" });
      assert.equal(response.status(), 200);
      await page.getByRole("heading", { name: heading, exact: true }).waitFor();
      await Promise.race([seen.promise, Bun.sleep(3000).then(() => { throw new Error("No release JS request to hold"); })]);
      const registry = JSON.parse(await page.locator("#tre-qrl-registry").textContent());
      const handlers = [...new Set(Object.values(registry).map(([path]) => path))];
      assert.ok(handlers.length > 0);
      return { page, pause, handlers, upstream: response.headers()["x-pilot-upstream"] };
    }
    async function resume(tab, hiddenOnSecondClick) {
      const handlers = tab.handlers.map((path) => tab.page.waitForResponse((response) => response.url() === endpoint(path)));
      tab.pause.resolve();
      for (const response of await Promise.all(handlers)) {
        assert.equal(response.status(), 200);
        assert.equal(response.headers()["x-pilot-upstream"], "assets");
      }
      await tab.page.waitForLoadState("load");
      const note = tab.page.getByText(checklist);
      assert.equal(await note.isVisible(), false);
      const button = tab.page.getByRole("button", { name: "Toggle rollout checklist" });
      await button.click();
      await tab.page.evaluate(() => new Promise(requestAnimationFrame));
      await note.waitFor();
      await button.click();
      if (hiddenOnSecondClick) await note.waitFor({ state: "hidden" });
      else assert.equal(await note.isVisible(), true);
    }
    const old = await holdTab();
    assert.equal(old.upstream, "current");
    await select("/origin/candidate");
    const candidate = await holdTab();
    assert.equal(candidate.upstream, "candidate");
    if (distinctAssets) assert.notDeepEqual(candidate.handlers, old.handlers);
    else assert.deepEqual(candidate.handlers, old.handlers);
    await resume(old, previous === "archive");
    await select("/origin/current");
    await resume(candidate, true);
    const restored = await fetch(endpoint(destination));
    assert.equal(restored.headers.get("x-pilot-upstream"), "current");
    const body = await restored.text();
    assert.ok(old.handlers.every((path) => body.includes(path)));
    const asset = await fetch(endpoint(candidate.handlers[0]), { headers: { "accept-encoding": "gzip" } });
    assert.equal(asset.status, 200);
    assert.equal(asset.headers.get("x-pilot-upstream"), "assets");
    assert.match(asset.headers.get("cache-control"), /immutable/);
    const etag = asset.headers.get("etag");
    assert.ok(etag);
    await asset.arrayBuffer();
    assert.equal((await fetch(endpoint(candidate.handlers[0]), {
      headers: { "accept-encoding": "gzip", "if-none-match": etag },
    })).status, 304);
    const rows = await traffic.stop();
    assert.ok(rows.every(({ valid, status }) => valid && status === 200));
    const requestsByOrigin = Object.fromEntries(["current", "candidate"].map((origin) =>
      [origin, rows.filter((row) => row.upstream === origin).length]));
    assert.ok(Object.values(requestsByOrigin).every((count) => count > 0));
    console.log(JSON.stringify({ type: "rollout", driver, pass: true, oldHandlers: old.handlers,
      candidateHandlers: candidate.handlers, previous, distinctAssets, assetStore: "independent", requestsByOrigin, errors: 0 }));
  } finally { await traffic?.stop(); await browser.close(); }
}

async function blackhole() {
  await select("/origin/fault");
  const traffic = sendTraffic();
  let cut, restored, recoveryConfirmed;
  try {
    await Bun.sleep(1300);
    await select("/postgres/blackhole");
    cut = performance.now();
    await Bun.sleep(3000);
    await select("/postgres/online");
    restored = performance.now();
    while (performance.now() - restored < 5000) {
      await Bun.sleep(100);
      const recovery = traffic.outcomes.filter((row) => row.sent >= restored).toSorted((a, b) => a.index - b.index);
      let previousIndex = -1;
      let consecutive = 0;
      for (const row of recovery) {
        if (row.index !== previousIndex + 1) consecutive = 0;
        consecutive = row.valid && row.status === 200 ? consecutive + 1 : 0;
        if (consecutive >= 200) { recoveryConfirmed = performance.now(); break; }
        previousIndex = row.index;
      }
      if (recoveryConfirmed) break;
    }
  } finally { await select("/postgres/online"); await traffic.stop(); }
  const rows = traffic.outcomes;
  assert.ok(rows.every(({ valid }) => valid));
  const before = rows.filter((row) => row.finished < cut);
  const during = rows.filter((row) => row.sent >= cut && row.finished < restored);
  const outageAttempts = rows.filter((row) => row.sent >= cut && row.sent < restored).length;
  const recovered = rows.filter((row) => row.sent >= restored && row.status === 200);
  const tally = (slice) => slice.reduce((counts, { status }) => { counts[status] = (counts[status] ?? 0) + 1; return counts; }, {});
  console.log(JSON.stringify({ type: "postgres-blackhole-diagnostic", driver,
    before: tally(before), during: tally(during), outageAttempts, after: tally(rows.filter((row) => row.sent >= restored)) }));
  assert.ok(before.length >= 196 && before.every((row) => row.status === 200));
  assert.ok(during.length >= 196 && during.every((row) => row.status === 503));
  assert.ok(outageAttempts >= (restored - cut) * .196);
  assert.ok(recoveryConfirmed && recovered.length >= 200);
  const outageMaxMs = Math.max(...during.map(({ sent, finished }) => finished - sent));
  assert.ok(outageMaxMs <= 2000);
  console.log(JSON.stringify({ type: "postgres-blackhole", driver, pass: true, attempted: rows.length,
    targetRate: 200, steadyBefore: before.length, outageAttempts, faultResponses: during.length, outageMaxMs: round(outageMaxMs),
    firstRecoveredReadMs: round(Math.min(...recovered.map((row) => row.finished)) - restored),
    sustainedRecoveryMs: round(recoveryConfirmed - restored) }));
}

async function outage() {
  async function read(path) {
    const started = performance.now();
    const response = await fetch(endpoint(path), { signal: AbortSignal.timeout(2500) });
    return { status: response.status, body: await response.text(), ms: round(performance.now() - started) };
  }
  await select("/origin/fault");
  const original = await read(destination);
  assert.equal(original.status, 200);
  await select("/postgres/offline");
  let during;
  try {
    during = await Promise.all([read("/_tre/health"), read("/_tre/ready"), ...Array.from({ length: 8 }, () => read(destination))]);
    assert.equal(during[0].status, 200);
    assert.equal(during[1].status, 503);
    for (const response of during.slice(2)) {
      assert.equal(response.status, 503);
      assert.equal(JSON.parse(response.body).code, "TRE-Q0304");
    }
  } finally { await select("/postgres/online"); }
  const start = performance.now();
  let consecutive = 0;
  while (consecutive < 3 && performance.now() - start < 5000) {
    const [ready, detail] = await Promise.all([read("/_tre/ready"), read(destination)]);
    consecutive = ready.status === 200 && detail.status === 200 && detail.body === original.body ? consecutive + 1 : 0;
    if (consecutive < 3) await Bun.sleep(100);
  }
  const recoveryMs = round(performance.now() - start);
  assert.equal(consecutive, 3);
  assert.ok(recoveryMs <= 5000);
  console.log(JSON.stringify({ type: "postgres-recovery", driver, pass: true, appRestarted: false,
    outageStatuses: during.map((row) => row.status), maxOutageReadMs: Math.max(...during.slice(2).map((row) => row.ms)), recoveryMs }));
}

function summarize(path) {
  const samples = [];
  for (const line of readFileSync(path, "utf8").split("\n")) {
    if (!line.startsWith("{")) continue;
    const row = JSON.parse(line);
    if (row.type === "route-profile" && row.status === 200) samples.push(row);
  }
  for (const [name, matches] of [
    ["list", (row) => row.route === "/" && !row.has_query],
    ["search", (row) => row.route === "/" && row.has_query],
    ["detail", (row) => row.route !== "/"],
  ]) {
    const rows = samples.filter(matches);
    assert.ok(rows.length >= 40, `${name} has too few route profiles`);
    assert.ok(rows.every((row) => row.queries === 1));
    const mean = (field, key) => {
      const costs = rows.map((row) => row[field][key]);
      assert.ok(costs.every(Number.isFinite));
      return round(costs.reduce((sum, value) => sum + value, 0) / costs.length);
    };
    console.log(JSON.stringify({ type: "route-summary", driver, route: name, samples: rows.length,
      totalCpuUs: mean("total", "cpu_us"), loaderOutsidePostgresCpuUs: mean("loader_outside_postgres", "cpu_us"),
      postgresWallMs: mean("postgres", "wall_ms"), postgresClientCpuUs: mean("postgres", "cpu_us"),
      renderCpuUs: mean("render", "cpu_us"), compressionPathCpuUs: mean("compression_path", "cpu_us"),
      quickjsCpuUs: mean("quickjs", "cpu_us"), bridgeCpuUs: mean("bridge", "cpu_us"),
      aotContextCpuUs: mean("aot_context", "cpu_us"),
      maxPoolWaitersBeforeQuery: Math.max(...rows.map((row) => row.pool_waiting_before)),
      gzipResponses: rows.filter((row) => row.gzip).length }));
  }
}

if (mode === "rollout") await rollout();
else if (mode === "outage") await outage();
else if (mode === "blackhole") await blackhole();
else if (mode === "profile") summarize(target);
else throw new Error("Expected rollout, outage or profile");
